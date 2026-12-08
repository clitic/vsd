use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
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
    format_select::summarize_stream,
    muxer::{
        MuxPlan, check_output_conflict, clean_temp_dir, compute_selection_hash, evaluate_mux_plan,
        run_ffmpeg_mux,
    },
    settings::{build_http_client, data_dir_path},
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

    if let Some(base_url) = req.base_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let parsed = base_url
            .parse::<vsd::reqwest::Url>()
            .map_err(|e| format!("Invalid base URL '{base_url}': {e}"))?;
        dl = dl.base_url(parsed);
    }
    if let Some(query) = req.query.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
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
    pub resume: bool,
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
    JobCompleted { id: u64, title: String, output: PathBuf },
    JobFailed { id: u64, title: String, error: String },
}

struct JobControl {
    token: CancellationToken,
}

struct StoreInner {
    next_id: u64,
    jobs: Vec<DownloadJobSnapshot>,
    active_tokens: HashMap<u64, JobControl>,
    pending_resumes: HashSet<u64>,
    max_concurrent: usize,
}

#[derive(Clone)]
pub struct DownloadManager {
    runtime: Arc<Runtime>,
    store: Arc<Mutex<StoreInner>>,
    events_tx: async_channel::Sender<DownloadManagerEvent>,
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

        Ok(Self {
            runtime: Arc::new(runtime),
            store: Arc::new(Mutex::new(StoreInner {
                next_id,
                jobs: persisted,
                active_tokens: HashMap::new(),
                pending_resumes: HashSet::new(),
                max_concurrent: max_concurrent.clamp(1, 5),
            })),
            events_tx,
        })
    }

    pub fn set_max_concurrent(&self, limit: usize) {
        let clamped = limit.clamp(1, 5);
        {
            let mut guard = self.store.lock().unwrap();
            if guard.max_concurrent == clamped {
                return;
            }
            guard.max_concurrent = clamped;
        }
        schedule_queued_jobs(self.runtime.handle(), &self.store, &self.events_tx);
    }

    pub fn runtime(&self) -> &Arc<Runtime> {
        &self.runtime
    }

    pub fn snapshots(&self) -> Vec<DownloadJobSnapshot> {
        self.store.lock().unwrap().jobs.clone()
    }

    pub fn active_output_paths(&self, exclude_job_id: Option<u64>) -> Vec<PathBuf> {
        let guard = self.store.lock().unwrap();
        guard
            .jobs
            .iter()
            .filter(|j| Some(j.id) != exclude_job_id && j.status.is_active())
            .filter_map(|j| j.mux_plan.output_path().cloned())
            .collect()
    }

    pub fn start_job(&self, req: DownloadJobRequest) -> Result<u64, String> {
        if req.selected_streams.is_empty() {
            return Err("Select at least one stream to download.".to_owned());
        }

        let job_hash = compute_selection_hash(&req.selected_streams);
        let mux_plan = evaluate_mux_plan(
            &req.selected_streams,
            req.decrypt,
            req.merge,
            &req.download_dir,
            &req.output_filename,
        );

        if let Some(output_path) = mux_plan.output_path() {
            let active_paths = self.active_output_paths(None);
            if let Some(conflict) = check_output_conflict(output_path, &active_paths) {
                return Err(conflict);
            }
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
            .enumerate()
            .map(|(ix, s)| {
                let summary = summarize_stream(ix, s);
                StreamProgressSnapshot {
                    stream_id: s.id.clone(),
                    media_type: s.media_type.clone(),
                    label: format!(
                        "{} {}",
                        s.media_type, summary.primary_label
                    ),
                    downloaded_parts: 0,
                    total_parts: s.segments.len(),
                    downloaded_bytes: 0,
                    estimated_bytes: 0,
                    speed_bps: 0.0,
                    eta_seconds: 0,
                    percent: 0.0,
                    status: StreamDownloadStatus::Pending,
                }
            })
            .collect();

        let parts_total = streams.iter().map(|s| s.total_parts).sum();
        let output_path = mux_plan.output_path().cloned();

        let id = {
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
            id
        };

        self.emit_and_persist();
        schedule_queued_jobs(self.runtime.handle(), &self.store, &self.events_tx);
        Ok(id)
    }

    pub fn pause_job(&self, id: u64) {
        let mut changed = false;
        {
            let mut guard = self.store.lock().unwrap();
            let running = guard.active_tokens.get(&id).map(|ctrl| ctrl.token.clone());
            if let Some(token) = running {
                token.cancel();
                if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == id)
                    && matches!(
                        job.status,
                        DownloadStatus::Queued | DownloadStatus::Downloading
                    )
                {
                    job.status = DownloadStatus::Pausing;
                    changed = true;
                }
            } else {
                guard.pending_resumes.remove(&id);
                if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == id)
                    && job.status == DownloadStatus::Queued
                {
                    job.status = DownloadStatus::Paused;
                    job.speed_bps = 0.0;
                    job.eta_seconds = 0;
                    changed = true;
                }
            }
        }
        if changed {
            self.emit_and_persist();
        }
    }

    pub fn resume_job(&self, id: u64) -> Result<(), String> {
        {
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
            guard.pending_resumes.insert(id);
        }

        // Force `resume = true` when resuming so partial segments in temp_dir are kept.
        self.emit_and_persist();
        schedule_queued_jobs(self.runtime.handle(), &self.store, &self.events_tx);
        Ok(())
    }

    pub fn pause_all(&self) {
        let ids: Vec<u64> = {
            let guard = self.store.lock().unwrap();
            guard
                .jobs
                .iter()
                .filter(|j| matches!(j.status, DownloadStatus::Queued | DownloadStatus::Downloading))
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

    pub fn remove_job(&self, id: u64, delete_temp_files: bool) {
        let temp_dir = {
            let mut guard = self.store.lock().unwrap();
            if let Some(ctrl) = guard.active_tokens.remove(&id) {
                ctrl.token.cancel();
            }
            guard.pending_resumes.remove(&id);
            let pos = guard.jobs.iter().position(|j| j.id == id);
            pos.map(|ix| guard.jobs.remove(ix).temp_dir)
        };
        if delete_temp_files
            && let Some(dir) = temp_dir
            && dir.exists()
        {
            let _ = fs::remove_dir_all(dir);
        }
        self.emit_and_persist();
        schedule_queued_jobs(self.runtime.handle(), &self.store, &self.events_tx);
    }

    pub fn clear_finished(&self) {
        {
            let mut guard = self.store.lock().unwrap();
            guard.jobs.retain(|j| {
                !matches!(
                    j.status,
                    DownloadStatus::Completed | DownloadStatus::Cancelled
                )
            });
        }
        self.emit_and_persist();
    }

    fn emit_and_persist(&self) {
        let snapshots = self.store.lock().unwrap().jobs.clone();
        persist_jobs(&snapshots);
        let _ = self
            .events_tx
            .try_send(DownloadManagerEvent::JobsChanged(snapshots));
    }
}

fn take_next_schedulable_jobs(
    guard: &mut StoreInner,
) -> Vec<(u64, DownloadJobSnapshot, bool, CancellationToken)> {
    let limit = guard.max_concurrent.max(1);
    let mut to_spawn = Vec::new();

    while guard.active_tokens.len() < limit {
        let next_id = guard
            .jobs
            .iter()
            .filter(|j| j.status == DownloadStatus::Queued && !guard.active_tokens.contains_key(&j.id))
            .map(|j| j.id)
            .min();
        let Some(id) = next_id else {
            break;
        };
        let Some(snapshot) = guard.jobs.iter().find(|j| j.id == id).cloned() else {
            break;
        };
        let token = CancellationToken::new();
        guard.active_tokens.insert(
            id,
            JobControl {
                token: token.clone(),
            },
        );
        let force_resume = guard.pending_resumes.remove(&id);
        to_spawn.push((id, snapshot, force_resume, token));
    }

    to_spawn
}

fn schedule_queued_jobs(
    handle: &tokio::runtime::Handle,
    store: &Arc<Mutex<StoreInner>>,
    events_tx: &async_channel::Sender<DownloadManagerEvent>,
) {
    let batch = {
        let mut guard = store.lock().unwrap();
        take_next_schedulable_jobs(&mut guard)
    };
    for (id, snapshot, force_resume, token) in batch {
        let store = store.clone();
        let events_tx = events_tx.clone();
        handle.spawn(async move {
            run_download_job(id, snapshot, force_resume, token, store, events_tx).await;
        });
    }
}

struct GuardedProgress {
    job_id: u64,
    stream_ix: usize,
    active: Arc<AtomicBool>,
    store: Arc<Mutex<StoreInner>>,
    events_tx: async_channel::Sender<DownloadManagerEvent>,
    started_at: Instant,
    base_elapsed: u64,
}

impl ProgressCallback for GuardedProgress {
    fn on_progress(&self, state: &ProgressState) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        let snapshots = {
            let mut guard = self.store.lock().unwrap();
            let Some(job) = guard.jobs.iter_mut().find(|j| j.id == self.job_id) else {
                return;
            };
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
            guard.jobs.clone()
        };
        let _ = self
            .events_tx
            .try_send(DownloadManagerEvent::JobsChanged(snapshots));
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

fn mutate_store_and_emit<F>(
    store: &Arc<Mutex<StoreInner>>,
    events_tx: &async_channel::Sender<DownloadManagerEvent>,
    mutate: F,
) where
    F: FnOnce(&mut StoreInner),
{
    let snapshots = {
        let mut guard = store.lock().unwrap();
        mutate(&mut guard);
        guard.jobs.clone()
    };
    persist_jobs(&snapshots);
    let _ = events_tx.try_send(DownloadManagerEvent::JobsChanged(snapshots));
}

fn mark_stream_completed(
    store: &Arc<Mutex<StoreInner>>,
    events_tx: &async_channel::Sender<DownloadManagerEvent>,
    job_id: u64,
    stream_ix: usize,
    elapsed_secs: u64,
    recompute: bool,
) {
    mutate_store_and_emit(store, events_tx, |guard| {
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
    });
}

fn emit_and_persist_store(
    store: &Arc<Mutex<StoreInner>>,
    events_tx: &async_channel::Sender<DownloadManagerEvent>,
) {
    let snapshots = store.lock().unwrap().jobs.clone();
    persist_jobs(&snapshots);
    let _ = events_tx.try_send(DownloadManagerEvent::JobsChanged(snapshots));
}

async fn run_download_job(
    id: u64,
    initial: DownloadJobSnapshot,
    force_resume: bool,
    token: CancellationToken,
    store: Arc<Mutex<StoreInner>>,
    events_tx: async_channel::Sender<DownloadManagerEvent>,
) {
    let req = initial.request.clone();
    let temp_dir = initial.temp_dir.clone();
    let mux_plan = initial.mux_plan.clone();
    let base_elapsed = initial.elapsed_secs;
    let job_started = Instant::now();

    let finish_with_error = |err_msg: String, cancelled: bool| {
        let title;
        {
            let mut guard = store.lock().unwrap();
            guard.active_tokens.remove(&id);
            if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == id) {
                job.status = if cancelled {
                    DownloadStatus::Paused
                } else {
                    DownloadStatus::Failed
                };
                job.speed_bps = 0.0;
                job.eta_seconds = 0;
                job.elapsed_secs = base_elapsed + job_started.elapsed().as_secs();
                job.error = if cancelled { None } else { Some(err_msg.clone()) };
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
                title = job.title.clone();
            } else {
                title = initial.title.clone();
            }
        }
        emit_and_persist_store(&store, &events_tx);
        schedule_queued_jobs(&tokio::runtime::Handle::current(), &store, &events_tx);
        if !cancelled {
            let _ = events_tx.try_send(DownloadManagerEvent::JobFailed {
                id,
                title,
                error: err_msg,
            });
        }
    };

    let client = match build_http_client(
        &req.headers,
        req.cookies_netscape.as_deref(),
        req.cookies_file.as_deref(),
        req.proxy.as_deref(),
    ) {
        Ok(c) => c,
        Err(e) => {
            finish_with_error(e, false);
            return;
        }
    };

    let mut dl = PlaylistDownloader::new(&client)
        .decrypt(req.decrypt)
        .directory(&temp_dir)
        .keys(req.keys.clone())
        .merge(req.merge)
        .resume(if force_resume { true } else { req.resume })
        .retries(req.retries.clamp(1, 20))
        .threads(req.threads.clamp(1, 16));

    if let Some(query) = req.query.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
        dl = dl.query(query);
    }
    let config = dl.get_config().clone();

    {
        let mut guard = store.lock().unwrap();
        if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == id) {
            job.status = DownloadStatus::Downloading;
        }
    }
    emit_and_persist_store(&store, &events_tx);

    let mut downloaded_streams: Vec<Stream> = Vec::with_capacity(req.selected_streams.len());

    for (ix, stream) in req.selected_streams.iter().enumerate() {
        if token.is_cancelled() {
            finish_with_error("Download paused.".to_owned(), true);
            return;
        }

        {
            let mut guard = store.lock().unwrap();
            if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == id)
                && let Some(s) = job.streams.get_mut(ix)
            {
                s.status = StreamDownloadStatus::Downloading;
            }
        }
        emit_and_persist_store(&store, &events_tx);

        let active_flag = Arc::new(AtomicBool::new(true));
        let _active_guard = ActiveFlagGuard(active_flag.clone());
        let progress_cb = Arc::new(GuardedProgress {
            job_id: id,
            stream_ix: ix,
            active: active_flag,
            store: store.clone(),
            events_tx: events_tx.clone(),
            started_at: job_started,
            base_elapsed,
        });

        match stream.download(&config, progress_cb, &token).await {
            Ok(info) => {
                downloaded_streams.push(info);
                mark_stream_completed(
                    &store,
                    &events_tx,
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
                mark_stream_completed(
                    &store,
                    &events_tx,
                    id,
                    ix,
                    base_elapsed + job_started.elapsed().as_secs(),
                    false,
                );
            }
            Err(err) => {
                finish_with_error(err.to_string(), false);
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
            let ffmpeg = req
                .ffmpeg_path
                .as_ref()
                .filter(|p| !p.as_os_str().is_empty() && p.exists())
                .cloned()
                .or_else(vsd::find_ffmpeg);
            let Some(ffmpeg_bin) = ffmpeg else {
                finish_with_error(
                    "ffmpeg could not be located. Install ffmpeg or configure its path in Settings."
                        .to_owned(),
                    false,
                );
                return;
            };

            {
                let mut guard = store.lock().unwrap();
                if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == id) {
                    job.status = DownloadStatus::Muxing;
                    job.speed_bps = 0.0;
                    job.eta_seconds = 0;
                }
            }
            emit_and_persist_store(&store, &events_tx);

            if let Err(err) =
                run_ffmpeg_mux(&ffmpeg_bin, &downloaded_streams, output_path, &req.subs_codec).await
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

    let title;
    {
        let mut guard = store.lock().unwrap();
        guard.active_tokens.remove(&id);
        if let Some(job) = guard.jobs.iter_mut().find(|j| j.id == id) {
            job.status = DownloadStatus::Completed;
            job.overall_percent = 100.0;
            job.speed_bps = 0.0;
            job.eta_seconds = 0;
            job.elapsed_secs = base_elapsed + job_started.elapsed().as_secs();
            job.output_path = Some(final_output.clone());
            job.error = None;
            title = job.title.clone();
        } else {
            title = initial.title.clone();
        }
    }
    emit_and_persist_store(&store, &events_tx);
    schedule_queued_jobs(&tokio::runtime::Handle::current(), &store, &events_tx);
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
        let _ = fs::write(path, json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recompute_totals_aggregates_streams() {
        let mut job = DownloadJobSnapshot {
            id: 1,
            job_hash: "abcdef1".to_owned(),
            title: "abcdef1.mp4".to_owned(),
            source_url: "https://example.com/a.mpd".to_owned(),
            status: DownloadStatus::Downloading,
            overall_percent: 0.0,
            downloaded_bytes: 0,
            estimated_bytes: 0,
            speed_bps: 0.0,
            eta_seconds: 0,
            parts_done: 0,
            parts_total: 20,
            elapsed_secs: 0,
            mux_plan: MuxPlan::NoMux {
                reason: "test".to_owned(),
            },
            temp_dir: PathBuf::from("tmp"),
            output_path: None,
            streams: vec![
                StreamProgressSnapshot {
                    stream_id: "v".to_owned(),
                    media_type: MediaType::Video,
                    label: "vid".to_owned(),
                    downloaded_parts: 5,
                    total_parts: 10,
                    downloaded_bytes: 1000,
                    estimated_bytes: 2000,
                    speed_bps: 500.0,
                    eta_seconds: 2,
                    percent: 50.0,
                    status: StreamDownloadStatus::Downloading,
                },
                StreamProgressSnapshot {
                    stream_id: "a".to_owned(),
                    media_type: MediaType::Audio,
                    label: "aud".to_owned(),
                    downloaded_parts: 0,
                    total_parts: 10,
                    downloaded_bytes: 0,
                    estimated_bytes: 0,
                    speed_bps: 0.0,
                    eta_seconds: 0,
                    percent: 0.0,
                    status: StreamDownloadStatus::Pending,
                },
            ],
            error: None,
            request: DownloadJobRequest {
                source_url: "https://example.com/a.mpd".to_owned(),
                base_url: None,
                selected_streams: Vec::new(),
                headers: Vec::new(),
                cookies_netscape: None,
                cookies_file: None,
                proxy: None,
                query: None,
                clip: None,
                keys: HashMap::new(),
                decrypt: true,
                merge: true,
                resume: true,
                retries: 10,
                threads: 5,
                subs_codec: "copy".to_owned(),
                download_dir: PathBuf::from("tmp"),
                output_filename: String::new(),
                ffmpeg_path: None,
            },
        };

        recompute_job_totals(&mut job, 4);
        assert_eq!(job.parts_done, 5);
        assert_eq!(job.parts_total, 20);
        assert_eq!(job.downloaded_bytes, 1000);
        assert_eq!(job.estimated_bytes, 2000);
        assert_eq!(job.speed_bps, 500.0);
        assert_eq!(job.eta_seconds, 2);
        assert_eq!(job.overall_percent, 25.0);
        assert_eq!(job.elapsed_secs, 4);
    }

    #[test]
    fn mark_stream_completed_updates_and_emits_without_deadlock() {
        let (tx, rx) = async_channel::unbounded();
        let store = Arc::new(Mutex::new(StoreInner {
            next_id: 2,
            jobs: vec![DownloadJobSnapshot {
                id: 1,
                job_hash: "abcdef1".to_owned(),
                title: "abcdef1.mp4".to_owned(),
                source_url: "https://example.com/a.mpd".to_owned(),
                status: DownloadStatus::Downloading,
                overall_percent: 50.0,
                downloaded_bytes: 1000,
                estimated_bytes: 1000,
                speed_bps: 250.0,
                eta_seconds: 1,
                parts_done: 5,
                parts_total: 10,
                elapsed_secs: 2,
                mux_plan: MuxPlan::NoMux {
                    reason: "test".to_owned(),
                },
                temp_dir: PathBuf::from("tmp"),
                output_path: None,
                streams: vec![StreamProgressSnapshot {
                    stream_id: "v".to_owned(),
                    media_type: MediaType::Video,
                    label: "vid".to_owned(),
                    downloaded_parts: 9,
                    total_parts: 10,
                    downloaded_bytes: 900,
                    estimated_bytes: 1000,
                    speed_bps: 250.0,
                    eta_seconds: 1,
                    percent: 90.0,
                    status: StreamDownloadStatus::Downloading,
                }],
                error: None,
                request: DownloadJobRequest {
                    source_url: "https://example.com/a.mpd".to_owned(),
                    base_url: None,
                    selected_streams: Vec::new(),
                    headers: Vec::new(),
                    cookies_netscape: None,
                    cookies_file: None,
                    proxy: None,
                    query: None,
                    clip: None,
                    keys: HashMap::new(),
                    decrypt: true,
                    merge: true,
                    resume: true,
                    retries: 10,
                    threads: 5,
                    subs_codec: "copy".to_owned(),
                    download_dir: PathBuf::from("tmp"),
                    output_filename: String::new(),
                    ffmpeg_path: None,
                },
            }],
            active_tokens: HashMap::new(),
            pending_resumes: HashSet::new(),
            max_concurrent: 3,
        }));

        mark_stream_completed(&store, &tx, 1, 0, 5, true);

        let guard = store.lock().unwrap();
        let job = &guard.jobs[0];
        assert_eq!(job.streams[0].status, StreamDownloadStatus::Completed);
        assert_eq!(job.streams[0].percent, 100.0);
        assert_eq!(job.streams[0].downloaded_parts, 10);
        assert_eq!(job.overall_percent, 100.0);
        assert_eq!(job.speed_bps, 0.0);
        assert_eq!(job.elapsed_secs, 5);
        drop(guard);

        let ev = rx.try_recv().expect("expected JobsChanged event");
        assert!(matches!(ev, DownloadManagerEvent::JobsChanged(jobs) if jobs.len() == 1));
    }

    #[test]
    fn take_next_schedulable_jobs_respects_limit_and_fifo_order() {
        let dummy_job = |id: u64, status: DownloadStatus| DownloadJobSnapshot {
            id,
            job_hash: format!("hash00{id}"),
            title: format!("{id}.mp4"),
            source_url: "https://example.com/a.mpd".to_owned(),
            status,
            overall_percent: 0.0,
            downloaded_bytes: 0,
            estimated_bytes: 0,
            speed_bps: 0.0,
            eta_seconds: 0,
            parts_done: 0,
            parts_total: 10,
            elapsed_secs: 0,
            mux_plan: MuxPlan::NoMux {
                reason: "test".to_owned(),
            },
            temp_dir: PathBuf::from("tmp"),
            output_path: None,
            streams: Vec::new(),
            error: None,
            request: DownloadJobRequest {
                source_url: "https://example.com/a.mpd".to_owned(),
                base_url: None,
                selected_streams: Vec::new(),
                headers: Vec::new(),
                cookies_netscape: None,
                cookies_file: None,
                proxy: None,
                query: None,
                clip: None,
                keys: HashMap::new(),
                decrypt: true,
                merge: true,
                resume: true,
                retries: 10,
                threads: 5,
                subs_codec: "copy".to_owned(),
                download_dir: PathBuf::from("tmp"),
                output_filename: String::new(),
                ffmpeg_path: None,
            },
        };

        let mut store = StoreInner {
            next_id: 5,
            // Jobs stored newest-first as inserted by start_job
            jobs: vec![
                dummy_job(4, DownloadStatus::Queued),
                dummy_job(3, DownloadStatus::Queued),
                dummy_job(2, DownloadStatus::Queued),
                dummy_job(1, DownloadStatus::Paused),
            ],
            active_tokens: HashMap::new(),
            pending_resumes: HashSet::from([3]),
            max_concurrent: 2,
        };

        let batch = take_next_schedulable_jobs(&mut store);
        assert_eq!(batch.len(), 2);
        // Oldest queued (id=2) first, then id=3 with force_resume=true; id=4 waits in queue.
        assert_eq!(batch[0].0, 2);
        assert!(!batch[0].2);
        assert_eq!(batch[1].0, 3);
        assert!(batch[1].2);
        assert_eq!(store.active_tokens.len(), 2);
        assert!(take_next_schedulable_jobs(&mut store).is_empty());
    }
}
