use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use vsd::{
    Error as VsdError, PlaylistDownloader, Stream,
    playlist::{MasterPlaylist, MediaPlaylist, MediaType},
    progress::{ProgressCallback, ProgressState},
    tokio::{self, runtime::Runtime},
    tokio_util::sync::CancellationToken,
};

use crate::logic::{
    drm::{StreamEncryptionInfo, inspect_streams_encryption},
    format_select::format_stream_label,
    muxer::{
        MuxPlan, check_output_conflict, clean_temp_dir, compute_selection_hash, evaluate_mux_plan,
        run_ffmpeg_mux, unmuxed_streams_downloaded, validate_custom_output_filename,
    },
    settings::{build_http_client, data_dir_path, resolve_ffmpeg_path},
};

#[derive(Clone, Debug)]
pub struct ParsePlaylistRequest {
    pub input: String,
    pub base_url: Option<String>,
    pub headers: Vec<(String, String)>,
    pub cookies_netscape: Option<String>,
    pub cookies_file: Option<PathBuf>,
    pub proxy: Option<String>,
    pub query: Option<String>,
    pub clip: Option<String>,
    pub retries: u8,
    pub threads: u8,
}

#[derive(Clone, Debug)]
pub struct LoadedPlaylist {
    pub master: MasterPlaylist,
    pub encryption_infos: Vec<StreamEncryptionInfo>,
}

pub async fn parse_and_inspect_playlist(
    req: ParsePlaylistRequest,
) -> Result<LoadedPlaylist, String> {
    let client = build_http_client(
        &req.headers,
        req.cookies_netscape.as_deref(),
        req.cookies_file.as_deref(),
        req.proxy.as_deref(),
    )?;

    let mut dl = PlaylistDownloader::new(&client)
        .retries(req.retries.clamp(1, 20))
        .threads(req.threads.clamp(1, 16));

    if let Some(base_url) = req
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let parsed = base_url
            .parse::<vsd::reqwest::Url>()
            .map_err(|e| format!("Invalid base URL '{base_url}': {e}"))?;
        dl = dl.base_url(parsed);
    }
    if let Some(query) = req
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        dl = dl.query(query);
    }
    if let Some(clip) = req.clip.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        dl = dl.clip(clip).map_err(|e| e.to_string())?;
    }

    let mp = dl
        .parse(req.input.trim(), false)
        .await
        .map_err(|e| format!("Failed to parse playlist: {e}"))?;

    let encryption_infos = inspect_streams_encryption(dl.get_config(), &mp.streams).await;
    Ok(LoadedPlaylist {
        master: mp,
        encryption_infos,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum DownloadStatus {
    Queued,
    Downloading,
    Pausing,
    Paused,
    Muxing,
    Completed,
    Failed,
    Cancelled,
}

impl DownloadStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Downloading => "Downloading",
            Self::Pausing => "Pausing...",
            Self::Paused => "Paused",
            Self::Muxing => "Muxing",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Downloading | Self::Pausing | Self::Muxing
        )
    }

    pub fn is_resumable(self) -> bool {
        matches!(self, Self::Paused | Self::Failed)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum StreamDownloadStatus {
    Pending,
    Downloading,
    Paused,
    Completed,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StreamProgressSnapshot {
    pub stream_id: String,
    pub media_type: MediaType,
    pub label: String,
    pub downloaded_parts: usize,
    pub total_parts: usize,
    pub downloaded_bytes: usize,
    pub estimated_bytes: usize,
    pub speed_bps: f64,
    pub eta_seconds: usize,
    pub percent: f32,
    pub status: StreamDownloadStatus,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DownloadJobRequest {
    pub source_url: String,
    pub base_url: Option<String>,
    pub selected_streams: Vec<MediaPlaylist>,
    pub headers: Vec<(String, String)>,
    pub cookies_netscape: Option<String>,
    pub cookies_file: Option<PathBuf>,
    pub proxy: Option<String>,
    pub query: Option<String>,
    pub clip: Option<String>,
    pub keys: HashMap<String, String>,
    pub decrypt: bool,
    pub merge: bool,
    pub retries: u8,
    pub threads: u8,
    pub subs_codec: String,
    pub download_dir: PathBuf,
    pub output_filename: String,
    pub ffmpeg_path: Option<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DownloadJobSnapshot {
    pub id: u64,
    pub job_hash: String,
    pub title: String,
    pub source_url: String,
    pub status: DownloadStatus,
    pub overall_percent: f32,
    pub downloaded_bytes: usize,
    pub estimated_bytes: usize,
    pub speed_bps: f64,
    pub eta_seconds: usize,
    pub parts_done: usize,
    pub parts_total: usize,
    pub elapsed_secs: u64,
    pub mux_plan: MuxPlan,
    pub temp_dir: PathBuf,
    pub output_path: Option<PathBuf>,
    pub streams: Vec<StreamProgressSnapshot>,
    pub error: Option<String>,
    pub request: DownloadJobRequest,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum DownloadManagerEvent {
    JobsChanged(Vec<DownloadJobSnapshot>),
    JobCompleted {
        id: u64,
        title: String,
        output: PathBuf,
    },
    JobFailed {
        id: u64,
        title: String,
        error: String,
    },
}

struct JobControl {
    token: CancellationToken,
    done_rx: async_channel::Receiver<()>,
}

struct StoreInner {
    next_id: u64,
    jobs: Vec<DownloadJobSnapshot>,
    active_tokens: HashMap<u64, JobControl>,
    max_concurrent: usize,
    events_tx: async_channel::Sender<DownloadManagerEvent>,
    persist_tx: async_channel::Sender<()>,
}

impl StoreInner {
    fn emit(&self, persist: bool) {
        let snapshots = self.jobs.clone();
        let _ = self
            .events_tx
            .try_send(DownloadManagerEvent::JobsChanged(snapshots));
        if persist {
            let _ = self.persist_tx.try_send(());
        }
    }
}

#[derive(Clone)]
pub struct DownloadManager {
    runtime: Arc<Runtime>,
    store: Arc<Mutex<StoreInner>>,
}

impl DownloadManager {
    pub fn new(
        events_tx: async_channel::Sender<DownloadManagerEvent>,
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
        let (persist_tx, persist_rx) = async_channel::bounded::<()>(1);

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
            while persist_rx.recv().await.is_ok() {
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
            j.status.is_active()
                && matches!(j.mux_plan, MuxPlan::NoMux { .. })
                && j.temp_dir == temp_dir
        });
        let any_active_temp_dir = guard
            .jobs
            .iter()
            .any(|j| j.status.is_active() && j.temp_dir == temp_dir);
        let completed_nomux_job = guard.jobs.iter().any(|j| {
            j.status == DownloadStatus::Completed
                && matches!(j.mux_plan, MuxPlan::NoMux { .. })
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
            MuxPlan::NoMux { .. } => format!("{job_hash} (unmuxed)"),
        };

        let streams: Vec<StreamProgressSnapshot> = req
            .selected_streams
            .iter()
            .map(|s| StreamProgressSnapshot {
                stream_id: s.id.clone(),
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

        let parts_total = streams.iter().map(|s| s.total_parts).sum();
        let output_path = mux_plan.output_path().cloned();

        let (id, batch) = {
            let mut guard = self.store.lock().unwrap();
            let id = guard.next_id;
            guard.next_id += 1;

            let snapshot = DownloadJobSnapshot {
                id,
                job_hash,
                title,
                source_url: req.source_url.clone(),
                status: DownloadStatus::Queued,
                overall_percent: 0.0,
                downloaded_bytes: 0,
                estimated_bytes: 0,
                speed_bps: 0.0,
                eta_seconds: 0,
                parts_done: 0,
                parts_total,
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
                    let _ = ctrl.done_rx.recv().await;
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
        guard.jobs.retain(|j| {
            !matches!(
                j.status,
                DownloadStatus::Completed | DownloadStatus::Cancelled
            )
        });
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

type SchedulableJob = (
    u64,
    DownloadJobSnapshot,
    CancellationToken,
    async_channel::Sender<()>,
);

fn take_next_schedulable_jobs(guard: &mut StoreInner) -> Vec<SchedulableJob> {
    let limit = guard.max_concurrent.max(1);
    let mut to_spawn = Vec::new();

    while guard.active_tokens.len() < limit {
        let next_id = guard
            .jobs
            .iter()
            .filter(|j| {
                j.status == DownloadStatus::Queued && !guard.active_tokens.contains_key(&j.id)
            })
            .map(|j| j.id)
            .min();
        let Some(id) = next_id else {
            break;
        };
        let Some(snapshot) = guard.jobs.iter().find(|j| j.id == id).cloned() else {
            break;
        };
        let token = CancellationToken::new();
        let (done_tx, done_rx) = async_channel::bounded::<()>(1);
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

fn spawn_scheduled_jobs(
    handle: &tokio::runtime::Handle,
    store: &Arc<Mutex<StoreInner>>,
    batch: Vec<SchedulableJob>,
) {
    for (id, snapshot, token, done_tx) in batch {
        let store = store.clone();
        handle.spawn(async move {
            run_download_job(id, snapshot, token, done_tx, store).await;
        });
    }
}

fn schedule_queued_jobs(handle: &tokio::runtime::Handle, store: &Arc<Mutex<StoreInner>>) {
    let batch = {
        let mut guard = store.lock().unwrap();
        take_next_schedulable_jobs(&mut guard)
    };
    spawn_scheduled_jobs(handle, store, batch);
}

struct GuardedProgress {
    job_id: u64,
    stream_ix: usize,
    active: Arc<AtomicBool>,
    token: CancellationToken,
    store: Arc<Mutex<StoreInner>>,
    started_at: Instant,
    base_elapsed: u64,
}

impl ProgressCallback for GuardedProgress {
    fn on_progress(&self, state: &ProgressState) {
        if !self.active.load(Ordering::Acquire) || self.token.is_cancelled() {
            return;
        }
        let mut guard = self.store.lock().unwrap();
        let Some(job) = guard.jobs.iter_mut().find(|j| j.id == self.job_id) else {
            return;
        };
        if matches!(job.status, DownloadStatus::Pausing | DownloadStatus::Paused) {
            return;
        }
        if let Some(stream) = job.streams.get_mut(self.stream_ix) {
            stream.downloaded_parts = state.downloaded_parts;
            stream.total_parts = state.total_parts.max(state.downloaded_parts);
            stream.downloaded_bytes = state.downloaded_bytes;
            stream.estimated_bytes = state.estimated_bytes.max(state.downloaded_bytes);
            stream.speed_bps = state.speed_bps;
            stream.eta_seconds = state.eta_seconds;
            stream.percent = state.percent.clamp(0.0, 100.0);
            stream.status = StreamDownloadStatus::Downloading;
        }
        recompute_job_totals(job, self.base_elapsed + self.started_at.elapsed().as_secs());
        guard.emit(false);
    }

    fn on_finish(&self, state: &ProgressState) {
        self.on_progress(state);
    }
}

struct ActiveFlagGuard(Arc<AtomicBool>);

impl Drop for ActiveFlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct ActiveJobGuard {
    id: u64,
    fallback_title: String,
    token: CancellationToken,
    store: Arc<Mutex<StoreInner>>,
    _done_tx: async_channel::Sender<()>,
    completed: bool,
}

impl Drop for ActiveJobGuard {
    fn drop(&mut self) {
        if self.completed {
            return;
        }
        let Ok(mut guard) = self.store.lock() else {
            return;
        };
        guard.active_tokens.remove(&self.id);
        let cancelled = self.token.is_cancelled();
        if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == self.id)
            && job.status.is_active()
        {
            job.status = if cancelled {
                DownloadStatus::Paused
            } else {
                DownloadStatus::Failed
            };
            job.speed_bps = 0.0;
            job.eta_seconds = 0;
            job.error =
                (!cancelled).then(|| format!("Download aborted for '{}'.", self.fallback_title));
            for s in &mut job.streams {
                if s.status == StreamDownloadStatus::Downloading {
                    s.status = if cancelled {
                        StreamDownloadStatus::Paused
                    } else {
                        StreamDownloadStatus::Failed
                    };
                    s.speed_bps = 0.0;
                    s.eta_seconds = 0;
                }
            }
        }
        guard.emit(true);
    }
}

fn recompute_job_totals(job: &mut DownloadJobSnapshot, elapsed_secs: u64) {
    let mut parts_done = 0usize;
    let mut parts_total = 0usize;
    let mut downloaded_bytes = 0usize;
    let mut estimated_bytes = 0usize;
    let mut active_speed = 0.0f64;
    let mut active_eta = 0usize;

    for s in &job.streams {
        parts_done += s.downloaded_parts;
        parts_total += s.total_parts.max(s.downloaded_parts);
        downloaded_bytes += s.downloaded_bytes;
        estimated_bytes += s.estimated_bytes.max(s.downloaded_bytes);
        if s.status == StreamDownloadStatus::Downloading {
            active_speed = s.speed_bps;
            active_eta = s.eta_seconds;
        }
    }

    job.parts_done = parts_done;
    job.parts_total = parts_total;
    job.downloaded_bytes = downloaded_bytes;
    job.estimated_bytes = estimated_bytes;
    job.speed_bps = active_speed;
    job.eta_seconds = active_eta;
    job.elapsed_secs = elapsed_secs;
    job.overall_percent = if parts_total > 0 {
        ((parts_done as f32 / parts_total as f32) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
}

fn mark_stream_completed(
    store: &Arc<Mutex<StoreInner>>,
    job_id: u64,
    stream_ix: usize,
    elapsed_secs: u64,
    recompute: bool,
) {
    let mut guard = store.lock().unwrap();
    if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == job_id) {
        if let Some(s) = job.streams.get_mut(stream_ix) {
            s.status = StreamDownloadStatus::Completed;
            s.percent = 100.0;
            if recompute {
                s.downloaded_parts = s.total_parts.max(s.downloaded_parts);
            }
            s.speed_bps = 0.0;
            s.eta_seconds = 0;
        }
        if recompute {
            recompute_job_totals(job, elapsed_secs);
        }
    }
    guard.emit(true);
}

async fn run_download_job(
    id: u64,
    initial: DownloadJobSnapshot,
    token: CancellationToken,
    done_tx: async_channel::Sender<()>,
    store: Arc<Mutex<StoreInner>>,
) {
    let mut job_guard = ActiveJobGuard {
        id,
        fallback_title: initial.title.clone(),
        token: token.clone(),
        store: store.clone(),
        _done_tx: done_tx,
        completed: false,
    };
    let req = initial.request.clone();
    let temp_dir = initial.temp_dir.clone();
    let mux_plan = initial.mux_plan.clone();
    let base_elapsed = initial.elapsed_secs;
    let job_started = Instant::now();

    let mut finish_with_error = |err_msg: String, cancelled: bool| {
        job_guard.completed = true;
        let (title, batch, events_tx) = {
            let mut guard = store.lock().unwrap();
            guard.active_tokens.remove(&id);
            let title = if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == id) {
                job.status = if cancelled {
                    DownloadStatus::Paused
                } else {
                    DownloadStatus::Failed
                };
                job.speed_bps = 0.0;
                job.eta_seconds = 0;
                job.elapsed_secs = base_elapsed + job_started.elapsed().as_secs();
                job.error = if cancelled {
                    None
                } else {
                    Some(err_msg.clone())
                };
                for s in &mut job.streams {
                    if s.status == StreamDownloadStatus::Downloading {
                        s.status = if cancelled {
                            StreamDownloadStatus::Paused
                        } else {
                            StreamDownloadStatus::Failed
                        };
                        s.speed_bps = 0.0;
                        s.eta_seconds = 0;
                    }
                }
                job.title.clone()
            } else {
                initial.title.clone()
            };
            let batch = take_next_schedulable_jobs(&mut guard);
            guard.emit(true);
            (title, batch, guard.events_tx.clone())
        };
        spawn_scheduled_jobs(&tokio::runtime::Handle::current(), &store, batch);
        if !cancelled {
            let _ = events_tx.try_send(DownloadManagerEvent::JobFailed {
                id,
                title,
                error: err_msg,
            });
        }
    };

    if token.is_cancelled() {
        finish_with_error("Download paused.".to_owned(), true);
        return;
    }

    let client = match build_http_client(
        &req.headers,
        req.cookies_netscape.as_deref(),
        req.cookies_file.as_deref(),
        req.proxy.as_deref(),
    ) {
        Ok(c) => c,
        Err(e) => {
            finish_with_error(e, token.is_cancelled());
            return;
        }
    };

    let mut dl = PlaylistDownloader::new(&client)
        .decrypt(req.decrypt)
        .directory(&temp_dir)
        .keys(req.keys.clone())
        .retries(req.retries.clamp(1, 20))
        .threads(req.threads.clamp(1, 16));

    if let Some(query) = req
        .query
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty())
    {
        dl = dl.query(query);
    }
    let config = dl.get_config().clone();

    {
        let mut guard = store.lock().unwrap();
        if token.is_cancelled() {
            drop(guard);
            finish_with_error("Download paused.".to_owned(), true);
            return;
        }
        if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == id) {
            job.status = DownloadStatus::Downloading;
        }
        guard.emit(true);
    }

    let mut downloaded_streams: Vec<Stream> = Vec::with_capacity(req.selected_streams.len());

    for (ix, stream) in req.selected_streams.iter().enumerate() {
        {
            let mut guard = store.lock().unwrap();
            if token.is_cancelled() {
                drop(guard);
                finish_with_error("Download paused.".to_owned(), true);
                return;
            }
            if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == id)
                && let Some(s) = job.streams.get_mut(ix)
            {
                s.status = StreamDownloadStatus::Downloading;
            }
            guard.emit(true);
        }

        let active_flag = Arc::new(AtomicBool::new(true));
        let _active_guard = ActiveFlagGuard(active_flag.clone());
        let progress_cb = Arc::new(GuardedProgress {
            job_id: id,
            stream_ix: ix,
            active: active_flag,
            token: token.clone(),
            store: store.clone(),
            started_at: job_started,
            base_elapsed,
        });

        match stream.download(&config, progress_cb, &token).await {
            Ok(info) => {
                downloaded_streams.push(info);
                mark_stream_completed(
                    &store,
                    id,
                    ix,
                    base_elapsed + job_started.elapsed().as_secs(),
                    true,
                );
            }
            Err(VsdError::DownloadInterrupted) => {
                finish_with_error("Download paused.".to_owned(), true);
                return;
            }
            Err(VsdError::MissingSegments) => {
                if token.is_cancelled() {
                    finish_with_error("Download paused.".to_owned(), true);
                    return;
                }
                mark_stream_completed(
                    &store,
                    id,
                    ix,
                    base_elapsed + job_started.elapsed().as_secs(),
                    false,
                );
            }
            Err(err) => {
                if token.is_cancelled() {
                    finish_with_error("Download paused.".to_owned(), true);
                } else {
                    finish_with_error(err.to_string(), false);
                }
                return;
            }
        }
    }

    if token.is_cancelled() {
        finish_with_error("Download paused.".to_owned(), true);
        return;
    }

    let final_output = match &mux_plan {
        MuxPlan::Mux { output_path, .. } => {
            let Some(ffmpeg_bin) = resolve_ffmpeg_path(req.ffmpeg_path.as_ref()) else {
                finish_with_error(
                    "ffmpeg could not be located. Install ffmpeg or configure its path in Settings."
                        .to_owned(),
                    false,
                );
                return;
            };

            {
                let mut guard = store.lock().unwrap();
                if token.is_cancelled() {
                    drop(guard);
                    finish_with_error("Download paused.".to_owned(), true);
                    return;
                }
                if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == id) {
                    job.status = DownloadStatus::Muxing;
                    job.speed_bps = 0.0;
                    job.eta_seconds = 0;
                }
                guard.emit(true);
            }

            if let Err(err) = run_ffmpeg_mux(
                &ffmpeg_bin,
                &downloaded_streams,
                output_path,
                &req.subs_codec,
            )
            .await
            {
                finish_with_error(err, false);
                return;
            }

            if let Err(err) = clean_temp_dir(&downloaded_streams, &temp_dir).await {
                finish_with_error(err, false);
                return;
            }

            output_path.clone()
        }
        MuxPlan::NoMux { .. } => temp_dir.clone(),
    };

    job_guard.completed = true;
    let (title, batch, events_tx) = {
        let mut guard = store.lock().unwrap();
        guard.active_tokens.remove(&id);
        let title = if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == id) {
            job.status = DownloadStatus::Completed;
            job.overall_percent = 100.0;
            job.speed_bps = 0.0;
            job.eta_seconds = 0;
            job.elapsed_secs = base_elapsed + job_started.elapsed().as_secs();
            job.output_path = Some(final_output.clone());
            job.error = None;
            job.title.clone()
        } else {
            initial.title.clone()
        };
        let batch = take_next_schedulable_jobs(&mut guard);
        guard.emit(true);
        (title, batch, guard.events_tx.clone())
    };
    spawn_scheduled_jobs(&tokio::runtime::Handle::current(), &store, batch);
    let _ = events_tx.try_send(DownloadManagerEvent::JobCompleted {
        id,
        title,
        output: final_output,
    });
}

fn downloads_file_path() -> PathBuf {
    data_dir_path().join("downloads.json")
}

fn load_persisted_jobs() -> Vec<DownloadJobSnapshot> {
    let path = downloads_file_path();
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    serde_json::from_slice::<Vec<DownloadJobSnapshot>>(&bytes).unwrap_or_default()
}

fn persist_jobs(jobs: &[DownloadJobSnapshot]) {
    let path = downloads_file_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(jobs) {
        let tmp_path = path.with_extension("json.tmp");
        if fs::write(&tmp_path, &json).is_ok() {
            if fs::rename(&tmp_path, &path).is_err() {
                let _ = fs::remove_file(&tmp_path);
                let _ = fs::write(path, json);
            }
        } else {
            let _ = fs::write(path, json);
        }
    }
}
