use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use vsd::{
    playlist::{MediaPlaylist, MediaType},
    tokio_util::sync::CancellationToken,
};

use crate::{muxer::MuxPlan, settings::data_dir_path};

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
    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Downloading => "Downloading",
            Self::Pausing => "Pausing...",
            Self::Paused => "Paused",
            Self::Muxing => "Muxing",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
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
    pub request: DownloadJobRequest,
}

#[derive(Clone, Debug)]
pub enum DownloadManagerEvent {
    JobsChanged(Vec<DownloadJobSnapshot>),
    JobCompleted { target: String },
    JobFailed { title: String, error: String },
}

pub(super) struct JobControl {
    pub token: CancellationToken,
    pub done_rx: async_channel::Receiver<()>,
}

pub(super) struct StoreInner {
    pub next_id: u64,
    pub jobs: Vec<DownloadJobSnapshot>,
    pub active_tokens: HashMap<u64, JobControl>,
    pub max_concurrent: usize,
    pub events_tx: async_channel::Sender<DownloadManagerEvent>,
    pub persist_tx: async_channel::Sender<()>,
}

impl StoreInner {
    pub fn emit(&self, persist: bool) {
        let snapshots = self.jobs.clone();
        let _ = self
            .events_tx
            .try_send(DownloadManagerEvent::JobsChanged(snapshots));
        if persist {
            let _ = self.persist_tx.try_send(());
        }
    }
}

pub(super) type SchedulableJob = (
    u64,
    DownloadJobSnapshot,
    CancellationToken,
    async_channel::Sender<()>,
);

pub(super) type SharedStore = Arc<Mutex<StoreInner>>;

fn downloads_file_path() -> PathBuf {
    data_dir_path().join("downloads.json")
}

pub(super) fn load_persisted_jobs() -> Vec<DownloadJobSnapshot> {
    let path = downloads_file_path();
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    serde_json::from_slice::<Vec<DownloadJobSnapshot>>(&bytes).unwrap_or_default()
}

pub(super) fn persist_jobs(jobs: &[DownloadJobSnapshot]) {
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
