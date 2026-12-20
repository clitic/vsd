mod controls;
mod sections;
mod view;

pub use view::SettingsView;

use gpui_kit::{App, Global};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use vsd::{
    cookie::Cookies,
    reqwest::{
        Client, Proxy, Url,
        cookie::Jar,
        header::{HeaderMap, HeaderName, HeaderValue},
    },
};

use crate::util::{atomic_write_json, is_pair_configured, non_empty_path, non_empty_str};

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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DefaultDownloadOptions {
    pub cookies_file: Option<PathBuf>,
    pub headers: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub download_dir: PathBuf,
    pub proxy: Option<String>,
    pub retries: u8,
    pub threads: u8,
    pub max_concurrent_downloads: u8,
    pub widevine_device: Option<PathBuf>,
    pub widevine_url: Option<String>,
    pub playready_device: Option<PathBuf>,
    pub playready_url: Option<String>,
    pub ffmpeg_path: Option<PathBuf>,
    pub defaults: DefaultDownloadOptions,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            download_dir: default_download_dir(),
            proxy: None,
            retries: 10,
            threads: 5,
            max_concurrent_downloads: 3,
            widevine_device: None,
            widevine_url: None,
            playready_device: None,
            playready_url: None,
            ffmpeg_path: None,
            defaults: DefaultDownloadOptions::default(),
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

    pub fn effective_max_concurrent_downloads(&self) -> usize {
        self.max_concurrent_downloads
            .clamp(MIN_CONCURRENT_DOWNLOADS, MAX_CONCURRENT_DOWNLOADS) as usize
    }

    pub fn has_widevine_config(&self) -> bool {
        is_pair_configured(
            self.widevine_url.as_deref(),
            self.widevine_device.as_deref(),
        )
    }

    pub fn has_playready_config(&self) -> bool {
        is_pair_configured(
            self.playready_url.as_deref(),
            self.playready_device.as_deref(),
        )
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

pub fn parse_headers_lines(input: &str) -> Result<Vec<(String, String)>, String> {
    let mut headers = Vec::new();
    for (ix, raw) in input.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            return Err(format!(
                "Line {}: expected 'Key: Value' format, found '{}'.",
                ix + 1,
                line
            ));
        };
        let key = k.trim();
        let val = v.trim();
        if key.is_empty() {
            return Err(format!("Line {}: empty header name.", ix + 1));
        }
        HeaderName::from_bytes(key.as_bytes())
            .map_err(|e| format!("Line {}: invalid header name '{}': {e}", ix + 1, key))?;
        HeaderValue::from_str(val)
            .map_err(|e| format!("Line {}: invalid header value for '{}': {e}", ix + 1, key))?;
        headers.push((key.to_owned(), val.to_owned()));
    }
    Ok(headers)
}

pub fn format_headers_lines(headers: &[(String, String)]) -> String {
    headers
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn merge_headers(
    defaults: &[(String, String)],
    overrides: &[(String, String)],
) -> Vec<(String, String)> {
    let mut merged = defaults.to_vec();
    for (key, value) in overrides {
        if let Some(existing) = merged.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            *existing = (key.clone(), value.clone());
        } else {
            merged.push((key.clone(), value.clone()));
        }
    }
    merged
}

fn parse_header_map(headers: &[(String, String)]) -> Result<HeaderMap, String> {
    let mut map = HeaderMap::new();
    for (k, v) in headers {
        let name: HeaderName = k
            .trim()
            .parse()
            .map_err(|e| format!("Invalid header name '{k}': {e}"))?;
        let value: HeaderValue = v
            .trim()
            .parse()
            .map_err(|e| format!("Invalid header value for '{k}': {e}"))?;
        map.insert(name, value);
    }
    Ok(map)
}

/// Validate and trim an optional proxy URL string.
pub fn validate_proxy_url(proxy: Option<&str>) -> Result<Option<String>, String> {
    let Some(proxy_url) = non_empty_str(proxy) else {
        return Ok(None);
    };
    Proxy::all(proxy_url)
        .map(|_| Some(proxy_url.to_owned()))
        .map_err(|e| format!("Invalid proxy URL in Settings: {e}"))
}

pub fn build_http_client(
    headers: &[(String, String)],
    cookies_netscape: Option<&str>,
    cookies_file: Option<&Path>,
    proxy: Option<&str>,
) -> Result<Client, String> {
    let header_map = parse_header_map(headers)?;
    let mut builder = Client::builder()
        .default_headers(header_map)
        .cookie_store(true)
        .timeout(Duration::from_secs(60));

    let jar = Jar::default();
    let mut has_cookies = false;

    if let Some(path) = non_empty_path(cookies_file) {
        let raw = fs::read(path)
            .map_err(|e| format!("Failed to read cookies file '{}': {e}", path.display()))?;
        add_cookies_to_jar(&jar, &raw)?;
        has_cookies = true;
    }

    if let Some(netscape) = non_empty_str(cookies_netscape) {
        add_cookies_to_jar(&jar, netscape.as_bytes())?;
        has_cookies = true;
    }

    if has_cookies {
        builder = builder.cookie_provider(Arc::new(jar));
    }

    if let Some(proxy_url) = validate_proxy_url(proxy)? {
        let proxy =
            Proxy::all(&proxy_url).map_err(|e| format!("Invalid proxy URL '{proxy_url}': {e}"))?;
        builder = builder.proxy(proxy);
    }

    builder
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))
}

fn add_cookies_to_jar(jar: &Jar, raw: &[u8]) -> Result<(), String> {
    let cookies =
        Cookies::parse(raw).map_err(|e| format!("Failed to parse Netscape cookies: {e}"))?;
    for cookie in cookies.iter() {
        if let Ok(url) = cookie.url().parse::<Url>() {
            jar.add_cookie_str(&cookie.as_header(), &url);
        }
    }
    Ok(())
}
