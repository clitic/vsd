use std::{
    fs,
    path::{Path, PathBuf},
};

use gpui_kit::{App, Global};
use serde::{Deserialize, Serialize};

use super::{
    http::validate_proxy_url,
    util::{atomic_write_json, non_empty_path},
};
use crate::i18n::Language;

pub const MIN_THREADS: u8 = 1;
pub const MAX_THREADS: u8 = 16;
pub const MIN_RETRIES: u8 = 1;
pub const MAX_RETRIES: u8 = 20;
pub const MIN_CONCURRENT_DOWNLOADS: u8 = 1;
pub const MAX_CONCURRENT_DOWNLOADS: u8 = 5;

/// Application settings stored in GPUI global state so views and the Settings
/// screen stay synchronized without tight coupling.
pub struct SettingsGlobal(pub AppSettings);

impl Global for SettingsGlobal {}

/// Read the active UI language from `SettingsGlobal`.
pub fn active_language(cx: &App) -> Language {
    cx.global::<SettingsGlobal>().0.language
}

/// Update `SettingsGlobal` and persist settings to disk when the value changed.
pub fn update_and_save_settings<F>(cx: &mut App, mutate: F) -> Result<(), String>
where
    F: FnOnce(&mut AppSettings),
{
    let mut next = cx.global::<SettingsGlobal>().0.clone();
    mutate(&mut next);
    if next == cx.global::<SettingsGlobal>().0 {
        return Ok(());
    }
    cx.global_mut::<SettingsGlobal>().0 = next.clone();
    let save_res = save_settings(&next);
    cx.refresh_windows();
    save_res
}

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
