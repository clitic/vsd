use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::{atomic_write_json, http::validate_proxy_url, non_empty_path};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    En,
    #[serde(rename = "zh-CN")]
    ZhCn,
}

impl Language {
    pub const ALL: [Language; 2] = [Self::En, Self::ZhCn];
}

pub const MIN_THREADS: u8 = 1;
pub const MAX_THREADS: u8 = 16;
pub const MIN_RETRIES: u8 = 1;
pub const MAX_RETRIES: u8 = 20;
pub const MIN_CONCURRENT_DOWNLOADS: u8 = 1;
pub const MAX_CONCURRENT_DOWNLOADS: u8 = 5;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub language: Language,
    pub download_dir: PathBuf,
    pub ffmpeg_path: Option<PathBuf>,
    pub concurrent_downloads: u8,
    pub threads: u8,
    pub retries: u8,
    pub proxy: Option<String>,
    pub cookies_path: Option<PathBuf>,
    pub headers: Vec<(String, String)>,
    pub widevine_device: Option<PathBuf>,
    pub playready_device: Option<PathBuf>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            download_dir: default_download_dir(),
            ffmpeg_path: None,
            concurrent_downloads: 3,
            threads: 5,
            retries: 10,
            proxy: None,
            cookies_path: None,
            headers: Vec::new(),
            widevine_device: None,
            playready_device: None,
            language: Language::default(),
        }
    }
}

pub fn resolve_ffmpeg_path(configured: Option<&Path>) -> Option<PathBuf> {
    non_empty_path(configured)
        .filter(|p| p.exists())
        .map(Path::to_path_buf)
        .or_else(vsd::find_ffmpeg)
}

pub fn ffmpeg_status(configured: Option<&Path>) -> (Option<PathBuf>, bool) {
    let auto_path = vsd::find_ffmpeg();
    let custom_missing = non_empty_path(configured).is_some_and(|p| !p.exists());
    (auto_path, custom_missing)
}

impl AppSettings {
    pub fn resolved_ffmpeg(&self) -> Option<PathBuf> {
        resolve_ffmpeg_path(self.ffmpeg_path.as_deref())
    }

    pub fn effective_download_dir(&self) -> PathBuf {
        if self.download_dir.as_os_str().is_empty() {
            default_download_dir()
        } else {
            self.download_dir.clone()
        }
    }

    pub fn effective_threads(&self) -> u8 {
        self.threads.clamp(MIN_THREADS, MAX_THREADS)
    }

    pub fn effective_retries(&self) -> u8 {
        self.retries.clamp(MIN_RETRIES, MAX_RETRIES)
    }

    pub fn effective_concurrent_downloads(&self) -> usize {
        self.concurrent_downloads
            .clamp(MIN_CONCURRENT_DOWNLOADS, MAX_CONCURRENT_DOWNLOADS) as usize
    }

    pub fn validated_proxy(&self) -> Result<Option<String>, String> {
        validate_proxy_url(self.proxy.as_deref())
    }

    pub fn has_widevine_device(&self) -> bool {
        non_empty_path(self.widevine_device.as_deref()).is_some()
    }

    pub fn has_playready_device(&self) -> bool {
        non_empty_path(self.playready_device.as_deref()).is_some()
    }
}

/// Resolves `{OS default downloads dir}/vsd-downloads`.
pub fn default_download_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("vsd-downloads")
}

pub fn data_dir_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("vsd-desktop")
}

fn settings_file_path() -> PathBuf {
    data_dir_path().join("settings.json")
}

pub fn load_settings() -> AppSettings {
    let path = settings_file_path();
    let Ok(bytes) = fs::read(path) else {
        return AppSettings::default();
    };
    serde_json::from_slice::<AppSettings>(&bytes).unwrap_or_default()
}

pub fn save_settings(settings: &AppSettings) -> Result<(), String> {
    atomic_write_json(&settings_file_path(), settings)
}
