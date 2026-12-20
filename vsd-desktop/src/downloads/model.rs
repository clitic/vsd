use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use serde::{Deserialize, Serialize};
use vsd::{
    playlist::{MediaPlaylist, MediaType},
    tokio::sync::{mpsc, oneshot},
    tokio_util::sync::CancellationToken,
};

use crate::{
    core::{muxer::MuxPlan, settings::data_dir_path, util::atomic_write_json},
    i18n::{self, Language},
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
    pub fn label(self, l: Language) -> &'static str {
        match self {
            Self::Queued => i18n::downloads::status_queued(l),
            Self::Downloading => i18n::downloads::status_downloading(l),
            Self::Pausing => i18n::downloads::status_pausing(l),
            Self::Paused => i18n::downloads::status_paused(l),
            Self::Muxing => i18n::downloads::status_muxing(l),
            Self::Completed => i18n::downloads::status_completed(l),
            Self::Failed => i18n::downloads::status_failed(l),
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

/// Lightweight UI-facing job state emitted on progress updates without cloning
/// heavy `DownloadJobRequest` payloads (playlists, segments, headers, keys).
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

/// Full persisted record matching the historical `downloads.json` flat layout.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct JobRecord {
    #[serde(flatten)]
    pub snapshot: DownloadJobSnapshot,
    pub request: DownloadJobRequest,
}

#[derive(Clone, Debug)]
pub enum DownloadManagerEvent {
    JobsChanged(Vec<DownloadJobSnapshot>),
    JobCompleted { target: String },
}

pub(super) struct JobControl {
    pub token: CancellationToken,
    pub done_rx: oneshot::Receiver<()>,
}

pub(super) struct StoreInner {
    pub next_id: u64,
    pub jobs: Vec<JobRecord>,
    pub active_tokens: HashMap<u64, JobControl>,
    pub max_concurrent: usize,
    pub events_tx: mpsc::UnboundedSender<DownloadManagerEvent>,
    pub persist_tx: mpsc::Sender<()>,
}

impl StoreInner {
    pub fn job_mut(&mut self, id: u64) -> Option<&mut DownloadJobSnapshot> {
        self.jobs
            .iter_mut()
            .find(|r| r.snapshot.id == id)
            .map(|r| &mut r.snapshot)
    }

    pub fn snapshot_list(&self) -> Vec<DownloadJobSnapshot> {
        self.jobs.iter().map(|r| r.snapshot.clone()).collect()
    }

    pub fn emit(&self, persist: bool) {
        let _ = self
            .events_tx
            .send(DownloadManagerEvent::JobsChanged(self.snapshot_list()));
        if persist {
            let _ = self.persist_tx.try_send(());
        }
    }
}

pub(super) fn settle_active_streams(
    job: &mut DownloadJobSnapshot,
    target_status: StreamDownloadStatus,
) {
    for stream in &mut job.streams {
        if stream.status == StreamDownloadStatus::Downloading {
            stream.status = target_status;
            stream.speed_bps = 0.0;
            stream.eta_seconds = 0;
        }
    }
}

pub(super) fn settle_job(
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

pub(super) struct SchedulableJob {
    pub id: u64,
    pub title: String,
    pub temp_dir: PathBuf,
    pub mux_plan: MuxPlan,
    pub elapsed_secs: u64,
    pub request: DownloadJobRequest,
    pub token: CancellationToken,
}

pub(super) type SharedStore = Arc<Mutex<StoreInner>>;

fn downloads_file_path() -> PathBuf {
    data_dir_path().join("downloads.json")
}

pub(super) fn load_persisted_jobs() -> Vec<JobRecord> {
    let path = downloads_file_path();
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let mut records = serde_json::from_slice::<Vec<JobRecord>>(&bytes).unwrap_or_default();
    for record in &mut records {
        record.snapshot.download_dir = record.request.download_dir.clone();
    }
    records
}

pub(super) fn persist_jobs(jobs: &[JobRecord]) {
    let _ = atomic_write_json(&downloads_file_path(), jobs);
}
