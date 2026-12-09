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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DefaultDownloadOptions {
    pub format_expr: String,
    pub cookies_file: Option<PathBuf>,
    pub headers: Vec<(String, String)>,
    pub query: Option<String>,
    pub subs_codec: String,
    pub decrypt: bool,
    pub merge: bool,
    pub resume: bool,
}

impl Default for DefaultDownloadOptions {
    fn default() -> Self {
        Self {
            format_expr: "b+s+allund".to_owned(),
            cookies_file: None,
            headers: Vec::new(),
            query: None,
            subs_codec: "copy".to_owned(),
            decrypt: true,
            merge: true,
            resume: true,
        }
    }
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

impl AppSettings {
    pub fn resolved_ffmpeg(&self) -> Option<PathBuf> {
        self.ffmpeg_path
            .as_ref()
            .filter(|p| !p.as_os_str().is_empty() && p.exists())
            .cloned()
            .or_else(vsd::find_ffmpeg)
    }

    pub fn effective_download_dir(&self) -> PathBuf {
        if self.download_dir.as_os_str().is_empty() {
            default_download_dir()
        } else {
            self.download_dir.clone()
        }
    }

    pub fn effective_max_concurrent_downloads(&self) -> usize {
        self.max_concurrent_downloads.clamp(1, 5) as usize
    }
}

/// Resolves `{OS default downloads dir}/vsd-downloads`.
pub fn default_download_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("vsd-downloads")
}

pub fn settings_file_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from(".vsd-gui"))
        .join("vsd-gui")
        .join("settings.json")
}

pub fn data_dir_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from(".vsd-gui"))
        .join("vsd-gui")
}

pub fn load_settings() -> AppSettings {
    let path = settings_file_path();
    let Ok(bytes) = fs::read(path) else {
        return AppSettings::default();
    };
    serde_json::from_slice::<AppSettings>(&bytes).unwrap_or_default()
}

pub fn save_settings(settings: &AppSettings) -> Result<(), String> {
    let path = settings_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create settings folder: {e}"))?;
    }
    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| format!("Failed to serialize settings: {e}"))?;
    fs::write(path, json).map_err(|e| format!("Failed to write settings file: {e}"))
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
                "Line {}: expected 'KEY: VALUE' header format, found '{}'.",
                ix + 1,
                line
            ));
        };
        let key = k.trim();
        let val = v.trim();
        if key.is_empty() {
            return Err(format!("Line {}: header name cannot be empty.", ix + 1));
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
        if let Some(existing) = merged
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
        {
            *existing = (key.clone(), value.clone());
        } else {
            merged.push((key.clone(), value.clone()));
        }
    }
    merged
}

pub fn parse_header_map(headers: &[(String, String)]) -> Result<HeaderMap, String> {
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
    let Some(proxy_url) = proxy.map(str::trim).filter(|p| !p.is_empty()) else {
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

    if let Some(path) = cookies_file
        && !path.as_os_str().is_empty()
    {
        let raw = fs::read(path)
            .map_err(|e| format!("Failed to read cookies file '{}': {e}", path.display()))?;
        add_cookies_to_jar(&jar, &raw)?;
        has_cookies = true;
    }

    if let Some(netscape) = cookies_netscape
        && !netscape.trim().is_empty()
    {
        add_cookies_to_jar(&jar, netscape.as_bytes())?;
        has_cookies = true;
    }

    if has_cookies {
        builder = builder.cookie_provider(Arc::new(jar));
    }

    if let Some(proxy_url) = validate_proxy_url(proxy)? {
        let proxy = Proxy::all(&proxy_url)
            .map_err(|e| format!("Invalid proxy URL '{proxy_url}': {e}"))?;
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
