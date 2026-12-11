mod card;
mod manager;
mod model;
mod progress;
mod runner;
mod view;

pub use manager::DownloadManager;
pub use model::{
    DownloadJobRequest, DownloadJobSnapshot, DownloadManagerEvent, DownloadStatus,
    StreamDownloadStatus, StreamProgressSnapshot,
};
pub use view::DownloadsView;
