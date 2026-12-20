mod card;
mod manager;
mod model;
mod progress;
mod runner;
mod scheduler;
mod view;

pub use manager::{DownloadManager, StartJobError};
pub use model::{
    DownloadJobRequest, DownloadJobSnapshot, DownloadManagerEvent, DownloadStatus,
    StreamDownloadStatus, StreamProgressSnapshot,
};
pub use view::DownloadsView;
