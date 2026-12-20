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

use serde::{Deserialize, Serialize};
use vsd::{
    Error as VsdError, PlaylistDownloader,
    playlist::{MediaPlaylist, MediaType},
    progress::{ProgressCallback, ProgressState},
    tokio::{
        self,
        runtime::Runtime,
        sync::{mpsc, oneshot},
    },
    tokio_util::sync::CancellationToken,
};

use super::{
    atomic_write_json, format_stream_label,
    http::build_http_client,
    muxer::{
        MuxPlan, check_output_conflict, clean_temp_dir, compute_selection_hash, evaluate_mux_plan,
        format_download_target, run_ffmpeg_mux, unmuxed_streams_downloaded,
        validate_custom_output_filename,
    },
    non_empty_str,
    settings::{
        MAX_CONCURRENT_DOWNLOADS, MAX_RETRIES, MAX_THREADS, MIN_CONCURRENT_DOWNLOADS, MIN_RETRIES,
        MIN_THREADS, data_dir_path, resolve_ffmpeg_path,
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum DownloadStatus {
    Queued,
    Downloading,
    Pausing,
    Paused,
    Muxing,
    Completed,
    Failed,
}

impl DownloadStatus {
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
    pub selected_streams: Vec<MediaPlaylist>,
    pub headers: Vec<(String, String)>,
    pub cookies_netscape: Option<String>,
    pub cookies_file: Option<PathBuf>,
    pub proxy: Option<String>,
    pub query: Option<String>,
    pub keys: HashMap<String, String>,
    pub decrypt: bool,
    pub merge: bool,
    pub retries: u8,
    pub threads: u8,
    pub download_dir: PathBuf,
    pub output_filename: String,
    pub ffmpeg_path: Option<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DownloadJobSnapshot {
    pub id: u64,
    pub title: String,
    pub source_url: String,
    pub status: DownloadStatus,
    pub overall_percent: f32,
    pub downloaded_bytes: usize,
    pub estimated_bytes: usize,
    pub speed_bps: f64,
    pub eta_seconds: usize,
    pub elapsed_secs: u64,
    pub mux_plan: MuxPlan,
    pub temp_dir: PathBuf,
    pub output_path: Option<PathBuf>,
    pub streams: Vec<StreamProgressSnapshot>,
    pub error: Option<String>,
    #[serde(skip)]
    pub download_dir: PathBuf,
}

impl DownloadJobSnapshot {
    pub fn open_target(&self) -> Option<PathBuf> {
        let muxed = self
            .mux_plan
            .will_mux()
            .then(|| self.output_path.as_ref().or(self.mux_plan.output_path()))
            .flatten();
        if self.status == DownloadStatus::Completed
            && let Some(file) = muxed.filter(|p| p.is_file())
        {
            return Some(file.clone());
        }
        if self.temp_dir.is_dir() {
            Some(self.temp_dir.clone())
        } else if let Some(p) = muxed.and_then(|p| p.parent()).filter(|p| p.is_dir()) {
            Some(p.to_path_buf())
        } else if self.download_dir.is_dir() {
            Some(self.download_dir.clone())
        } else {
            None
        }
    }

    pub fn has_deletable_files(&self) -> bool {
        self.status.is_active()
            || self.temp_dir.exists()
            || self.mux_plan.output_path().is_some_and(|p| p.exists())
            || self.output_path.as_ref().is_some_and(|p| p.exists())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct JobRecord {
    #[serde(flatten)]
    snapshot: DownloadJobSnapshot,
    request: DownloadJobRequest,
}

#[derive(Clone, Debug)]
pub enum DownloadManagerEvent {
    JobsChanged(Vec<DownloadJobSnapshot>),
    JobCompleted { target: String },
}

#[derive(Clone, Debug)]
pub enum StartJobError {
    Conflict(String),
    Other(String),
}

impl std::fmt::Display for StartJobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Conflict(m) | Self::Other(m) => f.write_str(m),
        }
    }
}

struct JobControl {
    token: CancellationToken,
    done_rx: oneshot::Receiver<()>,
}

struct StoreInner {
    next_id: u64,
    jobs: Vec<JobRecord>,
    active_tokens: HashMap<u64, JobControl>,
    max_concurrent: usize,
    events_tx: mpsc::UnboundedSender<DownloadManagerEvent>,
    persist_tx: mpsc::Sender<()>,
}

impl StoreInner {
    fn job_mut(&mut self, id: u64) -> Option<&mut DownloadJobSnapshot> {
        self.jobs
            .iter_mut()
            .find(|r| r.snapshot.id == id)
            .map(|r| &mut r.snapshot)
    }

    fn snapshot_list(&self) -> Vec<DownloadJobSnapshot> {
        self.jobs.iter().map(|r| r.snapshot.clone()).collect()
    }

    fn emit(&self, persist: bool) {
        let _ = self
            .events_tx
            .send(DownloadManagerEvent::JobsChanged(self.snapshot_list()));
        if persist {
            let _ = self.persist_tx.try_send(());
        }
    }
}

struct SchedulableJob {
    id: u64,
    title: String,
    temp_dir: PathBuf,
    mux_plan: MuxPlan,
    elapsed_secs: u64,
    request: DownloadJobRequest,
    token: CancellationToken,
}

type SharedStore = Arc<Mutex<StoreInner>>;

fn downloads_file_path() -> PathBuf {
    data_dir_path().join("downloads.json")
}

fn settle_active_streams(job: &mut DownloadJobSnapshot, target: StreamDownloadStatus) {
    for s in &mut job.streams {
        if s.status == StreamDownloadStatus::Downloading {
            s.status = target;
            s.speed_bps = 0.0;
            s.eta_seconds = 0;
        }
    }
}

fn settle_job(
    job: &mut DownloadJobSnapshot,
    status: DownloadStatus,
    stream_status: StreamDownloadStatus,
    error: Option<String>,
    elapsed_secs: Option<u64>,
) {
    job.status = status;
    job.speed_bps = 0.0;
    job.eta_seconds = 0;
    if let Some(secs) = elapsed_secs {
        job.elapsed_secs = secs;
    }
    job.error = error;
    settle_active_streams(job, stream_status);
}

#[derive(Clone)]
pub struct DownloadManager {
    runtime: Arc<Runtime>,
    store: SharedStore,
}

impl DownloadManager {
    pub fn new(
        runtime: Arc<Runtime>,
        events_tx: mpsc::UnboundedSender<DownloadManagerEvent>,
        max_concurrent: usize,
    ) -> Self {
        let mut persisted: Vec<JobRecord> = fs::read(downloads_file_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        for r in &mut persisted {
            r.snapshot.download_dir = r.request.download_dir.clone();
            for (st, media) in r
                .snapshot
                .streams
                .iter_mut()
                .zip(&r.request.selected_streams)
            {
                st.label = format_stream_label(media);
            }
            if r.snapshot.status.is_active() {
                settle_job(
                    &mut r.snapshot,
                    DownloadStatus::Paused,
                    StreamDownloadStatus::Paused,
                    None,
                    None,
                );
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
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = atomic_write_json(&downloads_file_path(), &records);
                })
                .await;
            }
        });
        Self { runtime, store }
    }

    pub fn set_max_concurrent(&self, limit: usize) {
        let clamped = limit.clamp(
            MIN_CONCURRENT_DOWNLOADS as usize,
            MAX_CONCURRENT_DOWNLOADS as usize,
        );
        let batch = {
            let mut g = self.store.lock().unwrap();
            if g.max_concurrent == clamped {
                return;
            }
            g.max_concurrent = clamped;
            take_next_jobs(&mut g)
        };
        spawn_jobs(self.runtime.handle(), &self.store, batch);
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
        check_conflict(
            &self.store,
            selected,
            &compute_selection_hash(selected),
            mux_plan,
            download_dir,
        )
    }

    pub fn start_job(&self, req: DownloadJobRequest) -> Result<u64, StartJobError> {
        if req.selected_streams.is_empty() {
            return Err(StartJobError::Other(
                "Select at least one stream to download.".to_owned(),
            ));
        }
        let effective_merge =
            req.merge && resolve_ffmpeg_path(req.ffmpeg_path.as_deref()).is_some();
        let out_name = if effective_merge {
            req.output_filename.as_str()
        } else {
            ""
        };
        let refs: Vec<&MediaPlaylist> = req.selected_streams.iter().collect();
        let hash = compute_selection_hash(&refs);
        let mux_plan = evaluate_mux_plan(
            &refs,
            req.decrypt,
            effective_merge,
            &req.download_dir,
            out_name,
        );
        if mux_plan.output_path().is_some() {
            validate_custom_output_filename(&req.output_filename).map_err(StartJobError::Other)?;
        }
        if let Some(msg) = check_conflict(&self.store, &refs, &hash, &mux_plan, &req.download_dir) {
            return Err(StartJobError::Conflict(msg));
        }
        let title = match &mux_plan {
            MuxPlan::Mux {
                output_filename, ..
            } => output_filename.clone(),
            MuxPlan::NoMux => format!("{hash} (unmuxed)"),
        };
        let streams = req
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
        let (id, batch) = {
            let mut g = self.store.lock().unwrap();
            let id = g.next_id;
            g.next_id += 1;
            let output_path = mux_plan.output_path().cloned();
            let download_dir = req.download_dir.clone();
            let source_url = req.source_url.clone();
            g.jobs.insert(
                0,
                JobRecord {
                    snapshot: DownloadJobSnapshot {
                        id,
                        title,
                        source_url,
                        status: DownloadStatus::Queued,
                        overall_percent: 0.0,
                        downloaded_bytes: 0,
                        estimated_bytes: 0,
                        speed_bps: 0.0,
                        eta_seconds: 0,
                        elapsed_secs: 0,
                        mux_plan,
                        temp_dir: download_dir.join(&hash),
                        output_path,
                        streams,
                        error: None,
                        download_dir,
                    },
                    request: req,
                },
            );
            let batch = take_next_jobs(&mut g);
            g.emit(true);
            (id, batch)
        };
        spawn_jobs(self.runtime.handle(), &self.store, batch);
        Ok(id)
    }

    pub fn pause_job(&self, id: u64) {
        let mut g = self.store.lock().unwrap();
        if pause_locked(&mut g, id) {
            g.emit(true);
        }
    }

    pub fn resume_job(&self, id: u64) -> Result<(), String> {
        let batch = {
            let mut g = self.store.lock().unwrap();
            resume_locked(&mut g, id)?;
            let batch = take_next_jobs(&mut g);
            g.emit(true);
            batch
        };
        spawn_jobs(self.runtime.handle(), &self.store, batch);
        Ok(())
    }

    pub fn pause_all(&self) {
        let mut g = self.store.lock().unwrap();
        let ids: Vec<u64> = g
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
        if ids
            .into_iter()
            .fold(false, |acc, id| pause_locked(&mut g, id) | acc)
        {
            g.emit(true);
        }
    }

    pub fn resume_all(&self) {
        let batch = {
            let mut g = self.store.lock().unwrap();
            let ids: Vec<u64> = g
                .jobs
                .iter()
                .filter(|r| r.snapshot.status.is_resumable())
                .map(|r| r.snapshot.id)
                .collect();
            if !ids
                .into_iter()
                .fold(false, |acc, id| resume_locked(&mut g, id).is_ok() | acc)
            {
                return;
            }
            let batch = take_next_jobs(&mut g);
            g.emit(true);
            batch
        };
        spawn_jobs(self.runtime.handle(), &self.store, batch);
    }

    pub fn remove_job(&self, id: u64, delete_files: bool) {
        let (ctrl, removal, batch) = {
            let mut g = self.store.lock().unwrap();
            let ctrl = g.active_tokens.remove(&id);
            if let Some(c) = &ctrl {
                c.token.cancel();
            }
            let removed = g
                .jobs
                .iter()
                .position(|r| r.snapshot.id == id)
                .map(|ix| g.jobs.remove(ix));
            let removal = removed.map(|rec| unique_job_artifacts(&g.jobs, rec.snapshot));
            let batch = if delete_files && ctrl.is_some() {
                Vec::new()
            } else {
                take_next_jobs(&mut g)
            };
            g.emit(true);
            (ctrl, removal, batch)
        };
        if delete_files && let Some((temp_dir, mux_out, final_out)) = removal {
            if let Some(c) = ctrl {
                let store = self.store.clone();
                self.runtime.spawn(async move {
                    let _ = c.done_rx.await;
                    delete_artifacts(temp_dir, mux_out, final_out);
                    let batch = take_next_jobs(&mut store.lock().unwrap());
                    spawn_jobs(&tokio::runtime::Handle::current(), &store, batch);
                });
                return;
            }
            delete_artifacts(temp_dir, mux_out, final_out);
        }
        spawn_jobs(self.runtime.handle(), &self.store, batch);
    }

    pub fn clear_finished(&self) {
        let mut g = self.store.lock().unwrap();
        let before = g.jobs.len();
        g.jobs
            .retain(|r| r.snapshot.status != DownloadStatus::Completed);
        if g.jobs.len() != before {
            g.emit(true);
        }
    }
}

fn unique_job_artifacts(
    remaining: &[JobRecord],
    job: DownloadJobSnapshot,
) -> (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>) {
    let temp_dir = (!remaining
        .iter()
        .any(|r| r.snapshot.temp_dir == job.temp_dir))
    .then_some(job.temp_dir);
    let mux_out = job
        .mux_plan
        .output_path()
        .filter(|p| {
            !remaining
                .iter()
                .any(|r| r.snapshot.mux_plan.output_path() == Some(*p))
        })
        .cloned();
    let final_out = job.output_path.filter(|p| {
        Some(p) != temp_dir.as_ref()
            && Some(p) != mux_out.as_ref()
            && !remaining
                .iter()
                .any(|r| r.snapshot.output_path.as_ref() == Some(p))
    });
    (temp_dir, mux_out, final_out)
}

fn delete_artifacts(
    temp_dir: Option<PathBuf>,
    mux_out: Option<PathBuf>,
    final_out: Option<PathBuf>,
) {
    if let Some(d) = temp_dir.filter(|d| d.exists()) {
        let _ = fs::remove_dir_all(d);
    }
    for f in [mux_out, final_out]
        .into_iter()
        .flatten()
        .filter(|f| f.is_file())
    {
        let _ = fs::remove_file(f);
    }
}

fn check_conflict(
    store: &SharedStore,
    selected: &[&MediaPlaylist],
    hash: &str,
    mux_plan: &MuxPlan,
    download_dir: &Path,
) -> Option<String> {
    let temp_dir = download_dir.join(hash);
    let will_mux = mux_plan.will_mux();
    let (mut active_outputs, mut active_temp, mut completed_nomux) = (Vec::new(), false, false);
    {
        let g = store.lock().unwrap();
        for r in &g.jobs {
            let s = &r.snapshot;
            let same_dir = s.temp_dir == temp_dir;
            let is_nomux = matches!(s.mux_plan, MuxPlan::NoMux);
            if s.status.is_active() {
                if will_mux && let Some(p) = s.mux_plan.output_path() {
                    active_outputs.push(p.clone());
                }
                if same_dir && (!will_mux || is_nomux) {
                    active_temp = true;
                }
            } else if s.status == DownloadStatus::Completed && is_nomux && same_dir {
                completed_nomux = true;
            }
        }
    }
    if let MuxPlan::Mux { output_path, .. } = mux_plan
        && let Some(msg) = check_output_conflict(output_path, &active_outputs)
    {
        return Some(msg);
    }
    if active_temp {
        return Some(format!(
            "Folder '{}' is already being downloaded.",
            temp_dir.display()
        ));
    }
    if (completed_nomux && temp_dir.is_dir()) || unmuxed_streams_downloaded(selected, &temp_dir) {
        return Some(format!(
            "Folder '{}' is already downloaded.",
            temp_dir.display()
        ));
    }
    None
}

fn pause_locked(g: &mut StoreInner, id: u64) -> bool {
    let Some(ix) = g.jobs.iter().position(|r| r.snapshot.id == id) else {
        return false;
    };
    let status = g.jobs[ix].snapshot.status;
    if !matches!(
        status,
        DownloadStatus::Queued | DownloadStatus::Downloading | DownloadStatus::Pausing
    ) {
        return false;
    }
    if let Some(ctrl) = g.active_tokens.get(&id) {
        ctrl.token.cancel();
        if status == DownloadStatus::Pausing {
            return false;
        }
        let job = &mut g.jobs[ix].snapshot;
        job.status = DownloadStatus::Pausing;
        job.speed_bps = 0.0;
        job.eta_seconds = 0;
        return true;
    }
    settle_job(
        &mut g.jobs[ix].snapshot,
        DownloadStatus::Paused,
        StreamDownloadStatus::Paused,
        None,
        None,
    );
    true
}

fn resume_locked(g: &mut StoreInner, id: u64) -> Result<(), String> {
    let job = &g
        .jobs
        .iter()
        .find(|r| r.snapshot.id == id)
        .ok_or_else(|| "Download job not found.".to_owned())?
        .snapshot;
    if !job.status.is_resumable() {
        return Err("Download is not in a resumable state.".to_owned());
    }
    if let Some(output_path) = job.mux_plan.output_path() {
        let active: Vec<PathBuf> = g
            .jobs
            .iter()
            .filter(|r| r.snapshot.id != id && r.snapshot.status.is_active())
            .filter_map(|r| r.snapshot.mux_plan.output_path().cloned())
            .collect();
        if let Some(msg) = check_output_conflict(output_path, &active) {
            return Err(msg);
        }
    } else if g.jobs.iter().any(|r| {
        r.snapshot.id != id && r.snapshot.status.is_active() && r.snapshot.temp_dir == job.temp_dir
    }) {
        return Err(format!(
            "Folder '{}' is already being downloaded.",
            job.temp_dir.display()
        ));
    }
    if let Some(job) = g.job_mut(id) {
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
    Ok(())
}

fn take_next_jobs(g: &mut StoreInner) -> Vec<(SchedulableJob, oneshot::Sender<()>)> {
    let limit = g.max_concurrent.max(1);
    let mut batch = Vec::new();
    while g.active_tokens.len() < limit {
        let Some(rec) = g.jobs.iter().rev().find(|r| {
            r.snapshot.status == DownloadStatus::Queued
                && !g.active_tokens.contains_key(&r.snapshot.id)
        }) else {
            break;
        };
        let (id, token) = (rec.snapshot.id, CancellationToken::new());
        let (done_tx, done_rx) = oneshot::channel();
        batch.push((
            SchedulableJob {
                id,
                title: rec.snapshot.title.clone(),
                temp_dir: rec.snapshot.temp_dir.clone(),
                mux_plan: rec.snapshot.mux_plan.clone(),
                elapsed_secs: rec.snapshot.elapsed_secs,
                request: rec.request.clone(),
                token: token.clone(),
            },
            done_tx,
        ));
        g.active_tokens.insert(id, JobControl { token, done_rx });
    }
    batch
}

fn spawn_jobs(
    handle: &tokio::runtime::Handle,
    store: &SharedStore,
    batch: Vec<(SchedulableJob, oneshot::Sender<()>)>,
) {
    for (job, done_tx) in batch {
        let store = store.clone();
        handle.spawn(async move {
            run_download_job(job, done_tx, store).await;
        });
    }
}

struct GuardedProgress {
    job_id: u64,
    stream_ix: usize,
    active: Arc<AtomicBool>,
    token: CancellationToken,
    store: SharedStore,
    started_at: Instant,
    base_elapsed: u64,
}

impl ProgressCallback for GuardedProgress {
    fn on_progress(&self, state: &ProgressState) {
        if !self.active.load(Ordering::Acquire) || self.token.is_cancelled() {
            return;
        }
        let mut g = self.store.lock().unwrap();
        let Some(job) = g.job_mut(self.job_id) else {
            return;
        };
        if matches!(job.status, DownloadStatus::Pausing | DownloadStatus::Paused) {
            return;
        }
        if let Some(s) = job.streams.get_mut(self.stream_ix) {
            s.downloaded_parts = state.downloaded_parts;
            s.total_parts = state.total_parts.max(state.downloaded_parts);
            s.downloaded_bytes = state.downloaded_bytes;
            s.estimated_bytes = state.estimated_bytes.max(state.downloaded_bytes);
            s.speed_bps = state.speed_bps;
            s.eta_seconds = state.eta_seconds;
            s.percent = state.percent.clamp(0.0, 100.0);
            s.status = StreamDownloadStatus::Downloading;
        }
        recompute_totals(job, self.base_elapsed + self.started_at.elapsed().as_secs());
        g.emit(false);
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
    title: String,
    token: CancellationToken,
    store: SharedStore,
    _done_tx: oneshot::Sender<()>,
    completed: bool,
}

impl Drop for ActiveJobGuard {
    fn drop(&mut self) {
        if self.completed {
            return;
        }
        let Ok(mut g) = self.store.lock() else {
            return;
        };
        g.active_tokens.remove(&self.id);
        if let Some(job) = g.job_mut(self.id)
            && job.status.is_active()
        {
            let (st, sst, err) = if self.token.is_cancelled() {
                (DownloadStatus::Paused, StreamDownloadStatus::Paused, None)
            } else {
                (
                    DownloadStatus::Failed,
                    StreamDownloadStatus::Failed,
                    Some(format!("Download aborted for '{}'.", self.title)),
                )
            };
            settle_job(job, st, sst, err, None);
        }
        g.emit(true);
    }
}

fn recompute_totals(job: &mut DownloadJobSnapshot, elapsed: u64) {
    let (mut done, mut total, mut bytes, mut est, mut speed, mut eta) = (0, 0, 0, 0, 0.0, 0);
    for s in &job.streams {
        done += s.downloaded_parts;
        total += s.total_parts.max(s.downloaded_parts);
        bytes += s.downloaded_bytes;
        est += s.estimated_bytes.max(s.downloaded_bytes);
        if s.status == StreamDownloadStatus::Downloading {
            (speed, eta) = (s.speed_bps, s.eta_seconds);
        }
    }
    job.downloaded_bytes = bytes;
    job.estimated_bytes = est;
    job.speed_bps = speed;
    job.eta_seconds = eta;
    job.elapsed_secs = elapsed;
    job.overall_percent = if total > 0 {
        ((done as f32 / total as f32) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
}

fn update_if_active(
    store: &SharedStore,
    id: u64,
    token: &CancellationToken,
    f: impl FnOnce(&mut DownloadJobSnapshot),
) -> Result<(), Option<String>> {
    let mut g = store.lock().unwrap();
    if token.is_cancelled() {
        return Err(None);
    }
    if let Some(job) = g.job_mut(id) {
        f(job);
    }
    g.emit(true);
    Ok(())
}

fn mark_stream_done(store: &SharedStore, id: u64, ix: usize, elapsed: u64, recompute: bool) {
    let mut g = store.lock().unwrap();
    if let Some(job) = g.job_mut(id) {
        if let Some(s) = job.streams.get_mut(ix) {
            s.status = StreamDownloadStatus::Completed;
            s.percent = 100.0;
            s.speed_bps = 0.0;
            s.eta_seconds = 0;
            if recompute {
                s.downloaded_parts = s.total_parts.max(s.downloaded_parts);
            }
        }
        if recompute {
            recompute_totals(job, elapsed);
        }
    }
    g.emit(true);
}

async fn execute_job(
    job: &SchedulableJob,
    store: &SharedStore,
    started_at: Instant,
) -> Result<PathBuf, Option<String>> {
    let (id, token, req, temp_dir, mux_plan, base) = (
        job.id,
        &job.token,
        &job.request,
        &job.temp_dir,
        &job.mux_plan,
        job.elapsed_secs,
    );
    if token.is_cancelled() {
        return Err(None);
    }
    let client = build_http_client(
        &req.headers,
        req.cookies_netscape.as_deref(),
        req.cookies_file.as_deref(),
        req.proxy.as_deref(),
    )
    .map_err(|e| (!token.is_cancelled()).then_some(e))?;
    let mut dl = PlaylistDownloader::new(&client)
        .decrypt(req.decrypt)
        .directory(temp_dir)
        .keys(req.keys.clone())
        .retries(req.retries.clamp(MIN_RETRIES, MAX_RETRIES))
        .threads(req.threads.clamp(MIN_THREADS, MAX_THREADS));
    if let Some(q) = non_empty_str(req.query.as_deref()) {
        dl = dl.query(q);
    }
    let config = dl.get_config().clone();
    update_if_active(store, id, token, |j| j.status = DownloadStatus::Downloading)?;

    let mut downloaded = Vec::with_capacity(req.selected_streams.len());
    for (ix, stream) in req.selected_streams.iter().enumerate() {
        update_if_active(store, id, token, |j| {
            if let Some(s) = j.streams.get_mut(ix) {
                s.status = StreamDownloadStatus::Downloading;
            }
        })?;
        let active = Arc::new(AtomicBool::new(true));
        let _guard = ActiveFlagGuard(active.clone());
        let cb = Arc::new(GuardedProgress {
            job_id: id,
            stream_ix: ix,
            active,
            token: token.clone(),
            store: store.clone(),
            started_at,
            base_elapsed: base,
        });
        match stream.download(&config, cb, token).await {
            Ok(info) => {
                downloaded.push(info);
                mark_stream_done(store, id, ix, base + started_at.elapsed().as_secs(), true);
            }
            Err(VsdError::DownloadInterrupted) => return Err(None),
            Err(VsdError::MissingSegments) if !token.is_cancelled() => {
                mark_stream_done(store, id, ix, base + started_at.elapsed().as_secs(), false)
            }
            Err(_) if token.is_cancelled() => return Err(None),
            Err(e) => return Err(Some(e.to_string())),
        }
    }
    if token.is_cancelled() {
        return Err(None);
    }
    let MuxPlan::Mux { output_path, .. } = mux_plan else {
        return Ok(temp_dir.clone());
    };
    let ffmpeg = resolve_ffmpeg_path(req.ffmpeg_path.as_deref()).ok_or_else(|| {
        Some(
            "ffmpeg could not be located. Install ffmpeg or configure its path in Settings."
                .to_owned(),
        )
    })?;
    update_if_active(store, id, token, |j| {
        j.status = DownloadStatus::Muxing;
        j.speed_bps = 0.0;
        j.eta_seconds = 0;
    })?;
    run_ffmpeg_mux(&ffmpeg, &downloaded, output_path)
        .await
        .map_err(Some)?;
    clean_temp_dir(&downloaded, temp_dir).await.map_err(Some)?;
    Ok(output_path.clone())
}

async fn run_download_job(
    scheduled: SchedulableJob,
    done_tx: oneshot::Sender<()>,
    store: SharedStore,
) {
    let started_at = Instant::now();
    let mut guard = ActiveJobGuard {
        id: scheduled.id,
        title: scheduled.title.clone(),
        token: scheduled.token.clone(),
        store: store.clone(),
        _done_tx: done_tx,
        completed: false,
    };
    let result = execute_job(&scheduled, &store, started_at).await;
    let elapsed = scheduled.elapsed_secs + started_at.elapsed().as_secs();
    guard.completed = true;

    let (batch, completed) = {
        let mut g = store.lock().unwrap();
        g.active_tokens.remove(&scheduled.id);
        let ok = result.is_ok();
        let mut completed = None;
        if let Some(job) = g.job_mut(scheduled.id) {
            match result {
                Ok(out) => {
                    job.status = DownloadStatus::Completed;
                    job.overall_percent = 100.0;
                    job.speed_bps = 0.0;
                    job.eta_seconds = 0;
                    job.elapsed_secs = elapsed;
                    job.output_path = Some(out);
                    job.error = None;
                }
                Err(None) => settle_job(
                    job,
                    DownloadStatus::Paused,
                    StreamDownloadStatus::Paused,
                    None,
                    Some(elapsed),
                ),
                Err(Some(msg)) => settle_job(
                    job,
                    DownloadStatus::Failed,
                    StreamDownloadStatus::Failed,
                    Some(msg),
                    Some(elapsed),
                ),
            }
            if ok {
                completed = Some((
                    g.events_tx.clone(),
                    format_download_target(&scheduled.mux_plan, &scheduled.temp_dir),
                ));
            }
        }
        let batch = take_next_jobs(&mut g);
        g.emit(true);
        (batch, completed)
    };
    spawn_jobs(&tokio::runtime::Handle::current(), &store, batch);
    if let Some((tx, target)) = completed {
        let _ = tx.send(DownloadManagerEvent::JobCompleted { target });
    }
}
