use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use vsd::{
    playlist::MediaPlaylist,
    tokio::{
        self,
        runtime::Runtime,
        sync::{mpsc, oneshot},
    },
    tokio_util::sync::CancellationToken,
};

use super::{
    model::{
        DownloadJobRequest, DownloadJobSnapshot, DownloadManagerEvent, DownloadStatus, JobControl,
        SchedulableJob, SharedStore, StoreInner, StreamDownloadStatus, StreamProgressSnapshot,
        load_persisted_jobs, persist_jobs,
    },
    runner::run_download_job,
};
use crate::{
    muxer::{
        MuxPlan, check_output_conflict, compute_selection_hash, evaluate_mux_plan,
        unmuxed_streams_downloaded, validate_custom_output_filename,
    },
    save::format_stream_label,
    settings::resolve_ffmpeg_path,
};

#[derive(Clone)]
pub struct DownloadManager {
    runtime: Arc<Runtime>,
    store: SharedStore,
}

impl DownloadManager {
    pub fn new(
        events_tx: mpsc::UnboundedSender<DownloadManagerEvent>,
        max_concurrent: usize,
    ) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("Failed to start Tokio runtime: {e}"))?;

        let mut persisted = load_persisted_jobs();
        for job in &mut persisted {
            for (st, media) in job
                .streams
                .iter_mut()
                .zip(job.request.selected_streams.iter())
            {
                st.label = format_stream_label(media);
            }
            if job.status.is_active() {
                job.status = DownloadStatus::Paused;
                job.speed_bps = 0.0;
                for s in &mut job.streams {
                    if s.status == StreamDownloadStatus::Downloading {
                        s.status = StreamDownloadStatus::Paused;
                        s.speed_bps = 0.0;
                    }
                }
            }
        }
        let next_id = persisted.iter().map(|j| j.id).max().unwrap_or(0) + 1;
        let (persist_tx, mut persist_rx) = mpsc::channel::<()>(1);

        let store = Arc::new(Mutex::new(StoreInner {
            next_id,
            jobs: persisted,
            active_tokens: HashMap::new(),
            max_concurrent: max_concurrent.clamp(1, 5),
            events_tx,
            persist_tx,
        }));

        let persist_store = store.clone();
        runtime.spawn(async move {
            while persist_rx.recv().await.is_some() {
                let snapshots = persist_store.lock().unwrap().jobs.clone();
                let _ = tokio::task::spawn_blocking(move || persist_jobs(&snapshots)).await;
            }
        });

        Ok(Self {
            runtime: Arc::new(runtime),
            store,
        })
    }

    pub fn set_max_concurrent(&self, limit: usize) {
        let clamped = limit.clamp(1, 5);
        let batch = {
            let mut guard = self.store.lock().unwrap();
            if guard.max_concurrent == clamped {
                return;
            }
            guard.max_concurrent = clamped;
            take_next_schedulable_jobs(&mut guard)
        };
        spawn_scheduled_jobs(self.runtime.handle(), &self.store, batch);
    }

    pub fn runtime(&self) -> &Arc<Runtime> {
        &self.runtime
    }

    pub fn snapshots(&self) -> Vec<DownloadJobSnapshot> {
        self.store.lock().unwrap().jobs.clone()
    }

    pub fn check_download_conflict(
        &self,
        selected: &[MediaPlaylist],
        mux_plan: &MuxPlan,
        download_dir: &Path,
    ) -> Option<String> {
        if selected.is_empty() {
            return None;
        }
        let job_hash = compute_selection_hash(selected);
        let temp_dir = download_dir.join(&job_hash);
        let guard = self.store.lock().unwrap();
        let active_output_paths: Vec<PathBuf> = guard
            .jobs
            .iter()
            .filter(|j| j.status.is_active())
            .filter_map(|j| j.mux_plan.output_path().cloned())
            .collect();
        let active_nomux_temp_dir = guard.jobs.iter().any(|j| {
            j.status.is_active() && matches!(j.mux_plan, MuxPlan::NoMux) && j.temp_dir == temp_dir
        });
        let any_active_temp_dir = guard
            .jobs
            .iter()
            .any(|j| j.status.is_active() && j.temp_dir == temp_dir);
        let completed_nomux_job = guard.jobs.iter().any(|j| {
            j.status == DownloadStatus::Completed
                && matches!(j.mux_plan, MuxPlan::NoMux)
                && j.temp_dir == temp_dir
                && temp_dir.is_dir()
        });
        drop(guard);

        if let MuxPlan::Mux { output_path, .. } = mux_plan
            && let Some(message) = check_output_conflict(output_path, &active_output_paths)
        {
            return Some(message);
        }

        let active_temp = if matches!(mux_plan, MuxPlan::Mux { .. }) {
            active_nomux_temp_dir
        } else {
            any_active_temp_dir
        };
        if active_temp {
            return Some(format!(
                "Folder '{}' is already being downloaded.",
                temp_dir.display()
            ));
        }
        if completed_nomux_job || unmuxed_streams_downloaded(selected, &temp_dir) {
            return Some(format!(
                "Folder '{}' is already downloaded.",
                temp_dir.display()
            ));
        }
        None
    }

    pub fn start_job(&self, req: DownloadJobRequest) -> Result<u64, String> {
        if req.selected_streams.is_empty() {
            return Err("Select at least one stream to download.".to_owned());
        }

        let ffmpeg_available = resolve_ffmpeg_path(req.ffmpeg_path.as_ref()).is_some();
        let effective_merge = req.merge && ffmpeg_available;
        let output_filename = if effective_merge {
            req.output_filename.as_str()
        } else {
            ""
        };

        let job_hash = compute_selection_hash(&req.selected_streams);
        let mux_plan = evaluate_mux_plan(
            &req.selected_streams,
            req.decrypt,
            effective_merge,
            &req.download_dir,
            output_filename,
        );

        if mux_plan.output_path().is_some() {
            validate_custom_output_filename(&req.output_filename)?;
        }
        if let Some(conflict) =
            self.check_download_conflict(&req.selected_streams, &mux_plan, &req.download_dir)
        {
            return Err(conflict);
        }

        let temp_dir = req.download_dir.join(&job_hash);
        let title = match &mux_plan {
            MuxPlan::Mux {
                output_filename, ..
            } => output_filename.clone(),
            MuxPlan::NoMux => format!("{job_hash} (unmuxed)"),
        };

        let streams: Vec<StreamProgressSnapshot> = req
            .selected_streams
            .iter()
            .map(|s| StreamProgressSnapshot {
                media_type: s.media_type.clone(),
                label: format_stream_label(s),
                downloaded_parts: 0,
                total_parts: s.segments.len(),
                downloaded_bytes: 0,
                estimated_bytes: 0,
                speed_bps: 0.0,
                eta_seconds: 0,
                percent: 0.0,
                status: StreamDownloadStatus::Pending,
            })
            .collect();

        let output_path = mux_plan.output_path().cloned();

        let (id, batch) = {
            let mut guard = self.store.lock().unwrap();
            let id = guard.next_id;
            guard.next_id += 1;

            let snapshot = DownloadJobSnapshot {
                id,
                title,
                source_url: req.source_url.clone(),
                status: DownloadStatus::Queued,
                overall_percent: 0.0,
                downloaded_bytes: 0,
                estimated_bytes: 0,
                speed_bps: 0.0,
                eta_seconds: 0,
                elapsed_secs: 0,
                mux_plan,
                temp_dir,
                output_path,
                streams,
                error: None,
                request: req,
            };
            guard.jobs.insert(0, snapshot);
            let batch = take_next_schedulable_jobs(&mut guard);
            guard.emit(true);
            (id, batch)
        };

        spawn_scheduled_jobs(self.runtime.handle(), &self.store, batch);
        Ok(id)
    }

    pub fn pause_job(&self, id: u64) {
        let mut guard = self.store.lock().unwrap();
        let Some(job_ix) = guard.jobs.iter().position(|j| j.id == id) else {
            return;
        };
        let status = guard.jobs[job_ix].status;
        if !matches!(
            status,
            DownloadStatus::Queued | DownloadStatus::Downloading | DownloadStatus::Pausing
        ) {
            return;
        }

        if let Some(ctrl) = guard.active_tokens.get(&id) {
            ctrl.token.cancel();
            if status != DownloadStatus::Pausing {
                let job = &mut guard.jobs[job_ix];
                job.status = DownloadStatus::Pausing;
                job.speed_bps = 0.0;
                job.eta_seconds = 0;
                guard.emit(true);
            }
        } else {
            let job = &mut guard.jobs[job_ix];
            job.status = DownloadStatus::Paused;
            job.speed_bps = 0.0;
            job.eta_seconds = 0;
            for s in &mut job.streams {
                if s.status == StreamDownloadStatus::Downloading {
                    s.status = StreamDownloadStatus::Paused;
                    s.speed_bps = 0.0;
                    s.eta_seconds = 0;
                }
            }
            guard.emit(true);
        }
    }

    pub fn resume_job(&self, id: u64) -> Result<(), String> {
        let batch = {
            let mut guard = self.store.lock().unwrap();
            let Some(job) = guard.jobs.iter().find(|j| j.id == id) else {
                return Err("Download job not found.".to_owned());
            };
            if !job.status.is_resumable() {
                return Err("Download is not in a resumable state.".to_owned());
            }
            if let Some(output_path) = job.mux_plan.output_path() {
                let active: Vec<PathBuf> = guard
                    .jobs
                    .iter()
                    .filter(|j| j.id != id && j.status.is_active())
                    .filter_map(|j| j.mux_plan.output_path().cloned())
                    .collect();
                if let Some(conflict) = check_output_conflict(output_path, &active) {
                    return Err(conflict);
                }
            } else if guard
                .jobs
                .iter()
                .any(|j| j.id != id && j.status.is_active() && j.temp_dir == job.temp_dir)
            {
                return Err(format!(
                    "Folder '{}' is already being downloaded.",
                    job.temp_dir.display()
                ));
            }
            if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == id) {
                job.status = DownloadStatus::Queued;
                job.error = None;
                for s in &mut job.streams {
                    if matches!(
                        s.status,
                        StreamDownloadStatus::Paused | StreamDownloadStatus::Failed
                    ) {
                        s.status = StreamDownloadStatus::Pending;
                    }
                }
            }
            let batch = take_next_schedulable_jobs(&mut guard);
            guard.emit(true);
            batch
        };

        spawn_scheduled_jobs(self.runtime.handle(), &self.store, batch);
        Ok(())
    }

    pub fn pause_all(&self) {
        let ids: Vec<u64> = {
            let guard = self.store.lock().unwrap();
            guard
                .jobs
                .iter()
                .filter(|j| {
                    matches!(
                        j.status,
                        DownloadStatus::Queued | DownloadStatus::Downloading
                    )
                })
                .map(|j| j.id)
                .collect()
        };
        for id in ids {
            self.pause_job(id);
        }
    }

    pub fn resume_all(&self) {
        let ids: Vec<u64> = {
            let guard = self.store.lock().unwrap();
            guard
                .jobs
                .iter()
                .filter(|j| j.status.is_resumable())
                .map(|j| j.id)
                .collect()
        };
        for id in ids {
            let _ = self.resume_job(id);
        }
    }

    pub fn remove_job(&self, id: u64, delete_files: bool) {
        let (ctrl, removal, batch) = {
            let mut guard = self.store.lock().unwrap();
            let ctrl = guard.active_tokens.remove(&id);
            if let Some(ctrl) = &ctrl {
                ctrl.token.cancel();
            }
            let removed = guard
                .jobs
                .iter()
                .position(|j| j.id == id)
                .map(|ix| guard.jobs.remove(ix));
            let removal = removed.map(|job| {
                let temp_dir = (!guard.jobs.iter().any(|j| j.temp_dir == job.temp_dir))
                    .then_some(job.temp_dir);
                let mux_output = job
                    .mux_plan
                    .output_path()
                    .filter(|p| {
                        !guard
                            .jobs
                            .iter()
                            .any(|j| j.mux_plan.output_path() == Some(*p))
                    })
                    .cloned();
                let final_output = job.output_path.filter(|p| {
                    Some(p) != temp_dir.as_ref()
                        && Some(p) != mux_output.as_ref()
                        && !guard.jobs.iter().any(|j| j.output_path.as_ref() == Some(p))
                });
                (temp_dir, mux_output, final_output)
            });
            let batch = if delete_files && ctrl.is_some() {
                Vec::new()
            } else {
                take_next_schedulable_jobs(&mut guard)
            };
            guard.emit(true);
            (ctrl, removal, batch)
        };

        if delete_files && let Some((temp_dir, mux_output, final_output)) = removal {
            if let Some(ctrl) = ctrl {
                let store = self.store.clone();
                self.runtime.spawn(async move {
                    let _ = ctrl.done_rx.await;
                    delete_job_disk_artifacts(temp_dir, mux_output, final_output);
                    schedule_queued_jobs(&tokio::runtime::Handle::current(), &store);
                });
                return;
            }
            delete_job_disk_artifacts(temp_dir, mux_output, final_output);
        }

        spawn_scheduled_jobs(self.runtime.handle(), &self.store, batch);
    }

    pub fn clear_finished(&self) {
        let mut guard = self.store.lock().unwrap();
        guard.jobs.retain(|j| j.status != DownloadStatus::Completed);
        guard.emit(true);
    }
}

fn delete_job_disk_artifacts(
    temp_dir: Option<PathBuf>,
    mux_output: Option<PathBuf>,
    final_output: Option<PathBuf>,
) {
    if let Some(dir) = temp_dir
        && dir.exists()
    {
        let _ = fs::remove_dir_all(dir);
    }
    for file in [mux_output, final_output].into_iter().flatten() {
        if file.is_file() {
            let _ = fs::remove_file(file);
        }
    }
}

pub(super) fn take_next_schedulable_jobs(guard: &mut StoreInner) -> Vec<SchedulableJob> {
    let limit = guard.max_concurrent.max(1);
    let mut to_spawn = Vec::new();

    while guard.active_tokens.len() < limit {
        let next_id = guard
            .jobs
            .iter()
            .rev()
            .find(|j| {
                j.status == DownloadStatus::Queued && !guard.active_tokens.contains_key(&j.id)
            })
            .map(|j| j.id);
        let Some(id) = next_id else {
            break;
        };
        let Some(snapshot) = guard.jobs.iter().find(|j| j.id == id).cloned() else {
            break;
        };
        let token = CancellationToken::new();
        let (done_tx, done_rx) = oneshot::channel::<()>();
        guard.active_tokens.insert(
            id,
            JobControl {
                token: token.clone(),
                done_rx,
            },
        );
        to_spawn.push((id, snapshot, token, done_tx));
    }

    to_spawn
}

pub(super) fn spawn_scheduled_jobs(
    handle: &tokio::runtime::Handle,
    store: &SharedStore,
    batch: Vec<SchedulableJob>,
) {
    for (id, snapshot, token, done_tx) in batch {
        let store = store.clone();
        handle.spawn(async move {
            run_download_job(id, snapshot, token, done_tx, store).await;
        });
    }
}

fn schedule_queued_jobs(handle: &tokio::runtime::Handle, store: &SharedStore) {
    let batch = {
        let mut guard = store.lock().unwrap();
        take_next_schedulable_jobs(&mut guard)
    };
    spawn_scheduled_jobs(handle, store, batch);
}
