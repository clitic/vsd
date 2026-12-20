use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex},
};
use vsd::{
    playlist::MediaPlaylist,
    tokio::{self, runtime::Runtime, sync::mpsc},
};

use super::{
    model::{
        DownloadJobRequest, DownloadJobSnapshot, DownloadManagerEvent, DownloadStatus, JobRecord,
        SharedStore, StoreInner, StreamDownloadStatus, StreamProgressSnapshot, load_persisted_jobs,
        persist_jobs, settle_active_streams,
    },
    scheduler::{
        check_conflict_with_hash, delete_job_disk_artifacts, pause_job_locked, resume_job_locked,
        schedule_queued_jobs, spawn_scheduled_jobs, take_next_schedulable_jobs,
    },
};
use crate::{
    muxer::{MuxPlan, compute_selection_hash, evaluate_mux_plan, validate_custom_output_filename},
    save::format_stream_label,
    settings::{MAX_CONCURRENT_DOWNLOADS, MIN_CONCURRENT_DOWNLOADS, resolve_ffmpeg_path},
};

#[derive(Clone, Debug)]
pub enum StartJobError {
    Conflict(String),
    Other(String),
}

impl std::fmt::Display for StartJobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Conflict(msg) | Self::Other(msg) => f.write_str(msg),
        }
    }
}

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
        for record in &mut persisted {
            for (st, media) in record
                .snapshot
                .streams
                .iter_mut()
                .zip(record.request.selected_streams.iter())
            {
                st.label = format_stream_label(media);
            }
            if record.snapshot.status.is_active() {
                record.snapshot.status = DownloadStatus::Paused;
                record.snapshot.speed_bps = 0.0;
                record.snapshot.eta_seconds = 0;
                settle_active_streams(&mut record.snapshot, StreamDownloadStatus::Paused);
            }
        }
        let next_id = persisted.iter().map(|j| j.snapshot.id).max().unwrap_or(0) + 1;
        let (persist_tx, mut persist_rx) = mpsc::channel::<()>(1);

        let store = Arc::new(Mutex::new(StoreInner {
            next_id,
            jobs: persisted,
            active_tokens: HashMap::new(),
            max_concurrent: max_concurrent.clamp(
                MIN_CONCURRENT_DOWNLOADS as usize,
                MAX_CONCURRENT_DOWNLOADS as usize,
            ),
            events_tx,
            persist_tx,
        }));

        let persist_store = store.clone();
        runtime.spawn(async move {
            while persist_rx.recv().await.is_some() {
                let records = persist_store.lock().unwrap().jobs.clone();
                let _ = tokio::task::spawn_blocking(move || persist_jobs(&records)).await;
            }
        });

        Ok(Self {
            runtime: Arc::new(runtime),
            store,
        })
    }

    pub fn set_max_concurrent(&self, limit: usize) {
        let clamped = limit.clamp(
            MIN_CONCURRENT_DOWNLOADS as usize,
            MAX_CONCURRENT_DOWNLOADS as usize,
        );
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
        self.store.lock().unwrap().snapshot_list()
    }

    pub fn check_download_conflict(
        &self,
        selected: &[&MediaPlaylist],
        mux_plan: &MuxPlan,
        download_dir: &Path,
    ) -> Option<String> {
        if selected.is_empty() {
            return None;
        }
        let job_hash = compute_selection_hash(selected);
        check_conflict_with_hash(&self.store, selected, &job_hash, mux_plan, download_dir)
    }

    pub fn start_job(&self, req: DownloadJobRequest) -> Result<u64, StartJobError> {
        if req.selected_streams.is_empty() {
            return Err(StartJobError::Other(
                "Select at least one stream to download.".to_owned(),
            ));
        }

        let ffmpeg_available = resolve_ffmpeg_path(req.ffmpeg_path.as_deref()).is_some();
        let effective_merge = req.merge && ffmpeg_available;
        let output_filename = if effective_merge {
            req.output_filename.as_str()
        } else {
            ""
        };

        let selected_refs: Vec<&MediaPlaylist> = req.selected_streams.iter().collect();
        let job_hash = compute_selection_hash(&selected_refs);
        let mux_plan = evaluate_mux_plan(
            &selected_refs,
            req.decrypt,
            effective_merge,
            &req.download_dir,
            output_filename,
        );

        if mux_plan.output_path().is_some() {
            validate_custom_output_filename(&req.output_filename).map_err(StartJobError::Other)?;
        }
        if let Some(conflict) = check_conflict_with_hash(
            &self.store,
            &selected_refs,
            &job_hash,
            &mux_plan,
            &req.download_dir,
        ) {
            return Err(StartJobError::Conflict(conflict));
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
                download_dir: req.download_dir.clone(),
            };
            guard.jobs.insert(
                0,
                JobRecord {
                    snapshot,
                    request: req,
                },
            );
            let batch = take_next_schedulable_jobs(&mut guard);
            guard.emit(true);
            (id, batch)
        };

        spawn_scheduled_jobs(self.runtime.handle(), &self.store, batch);
        Ok(id)
    }

    pub fn pause_job(&self, id: u64) {
        let mut guard = self.store.lock().unwrap();
        if pause_job_locked(&mut guard, id) {
            guard.emit(true);
        }
    }

    pub fn resume_job(&self, id: u64) -> Result<(), String> {
        let batch = {
            let mut guard = self.store.lock().unwrap();
            resume_job_locked(&mut guard, id)?;
            let batch = take_next_schedulable_jobs(&mut guard);
            guard.emit(true);
            batch
        };

        spawn_scheduled_jobs(self.runtime.handle(), &self.store, batch);
        Ok(())
    }

    pub fn pause_all(&self) {
        let mut guard = self.store.lock().unwrap();
        let ids: Vec<u64> = guard
            .jobs
            .iter()
            .filter(|r| {
                matches!(
                    r.snapshot.status,
                    DownloadStatus::Queued | DownloadStatus::Downloading
                )
            })
            .map(|r| r.snapshot.id)
            .collect();
        let mut changed = false;
        for id in ids {
            changed |= pause_job_locked(&mut guard, id);
        }
        if changed {
            guard.emit(true);
        }
    }

    pub fn resume_all(&self) {
        let batch = {
            let mut guard = self.store.lock().unwrap();
            let ids: Vec<u64> = guard
                .jobs
                .iter()
                .filter(|r| r.snapshot.status.is_resumable())
                .map(|r| r.snapshot.id)
                .collect();
            let mut changed = false;
            for id in ids {
                if resume_job_locked(&mut guard, id).is_ok() {
                    changed = true;
                }
            }
            if !changed {
                return;
            }
            let batch = take_next_schedulable_jobs(&mut guard);
            guard.emit(true);
            batch
        };
        spawn_scheduled_jobs(self.runtime.handle(), &self.store, batch);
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
                .position(|r| r.snapshot.id == id)
                .map(|ix| guard.jobs.remove(ix));
            let removal = removed.map(|record| {
                let job = record.snapshot;
                let temp_dir = (!guard
                    .jobs
                    .iter()
                    .any(|r| r.snapshot.temp_dir == job.temp_dir))
                .then_some(job.temp_dir);
                let mux_output = job
                    .mux_plan
                    .output_path()
                    .filter(|p| {
                        !guard
                            .jobs
                            .iter()
                            .any(|r| r.snapshot.mux_plan.output_path() == Some(*p))
                    })
                    .cloned();
                let final_output = job.output_path.filter(|p| {
                    Some(p) != temp_dir.as_ref()
                        && Some(p) != mux_output.as_ref()
                        && !guard
                            .jobs
                            .iter()
                            .any(|r| r.snapshot.output_path.as_ref() == Some(p))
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
        let before = guard.jobs.len();
        guard
            .jobs
            .retain(|r| r.snapshot.status != DownloadStatus::Completed);
        if guard.jobs.len() != before {
            guard.emit(true);
        }
    }
}
