use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};

use base64::Engine;
use chromiumoxide::{
    Browser, BrowserConfig,
    cdp::browser_protocol::network::{
        Cookie as BrowserCookie, CookieParam, EventRequestWillBeSent, Request, ResourceType,
        TimeSinceEpoch,
    },
};
use serde_json::Value;
use tokio_stream::StreamExt;
use vsd::{
    cookie::Cookies,
    tokio::{self, fs, sync::mpsc},
    tokio_util::sync::CancellationToken,
};

use super::{non_empty_path, non_empty_str};

pub const DEFAULT_CAPTURE_EXTENSIONS: [&str; 3] = [".m3u", ".m3u8", ".mpd"];

#[derive(Clone, Debug)]
pub struct CaptureOptions {
    pub url: String,
    pub cookies_file: Option<PathBuf>,
    pub extensions: Vec<String>,
    pub resource_types: Vec<String>,
    pub proxy: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CapturedRequest {
    pub id: u64,
    pub method: String,
    pub url: String,
    pub resource_type: String,
    pub headers: Vec<(String, String)>,
    pub post_data: Option<String>,
    pub curl_command: String,
    pub captured_cookies_netscape: String,
    pub cookie_count: usize,
}

#[derive(Clone, Debug)]
pub enum CaptureEvent {
    Started,
    RequestCaptured(CapturedRequest),
    Stopped,
    Error(String),
}

#[derive(Clone)]
pub struct CaptureSessionHandle(CancellationToken);

impl CaptureSessionHandle {
    pub fn stop(&self) {
        self.0.cancel();
    }
}

pub struct CookiesFile {
    pub path: Option<PathBuf>,
    pub status: Option<Result<usize, String>>,
    last_default: Option<PathBuf>,
}

impl CookiesFile {
    pub fn from_default(default: Option<PathBuf>) -> Self {
        let status = default.as_deref().map(count_netscape_cookies_in_file);
        Self {
            path: default.clone(),
            status,
            last_default: default,
        }
    }
    pub fn valid_path(&self) -> Option<PathBuf> {
        (!matches!(self.status, Some(Err(_))))
            .then(|| self.path.clone())
            .flatten()
    }
    pub fn set(&mut self, path: Option<PathBuf>) {
        self.status = path.as_deref().map(count_netscape_cookies_in_file);
        self.path = path;
    }
    pub fn sync_default(&mut self, next: Option<PathBuf>) -> bool {
        if self.last_default == next {
            return false;
        }
        if self.path == self.last_default || self.path.is_none() {
            self.set(next.clone());
        }
        self.last_default = next;
        true
    }
}

pub fn count_netscape_cookies(raw: &[u8]) -> Result<usize, String> {
    Cookies::parse(raw)
        .map(|c| c.len())
        .map_err(|e| format!("Could not parse cookies: {e}"))
}

pub fn count_netscape_cookies_in_file(path: &Path) -> Result<usize, String> {
    let raw = std::fs::read(path)
        .map_err(|e| format!("Failed to read cookies file '{}': {e}", path.display()))?;
    Cookies::parse(&raw)
        .map(|c| c.len())
        .map_err(|e| format!("Could not parse cookies from '{}': {e}", path.display()))
}

pub fn upsert_captured_request(list: &mut Vec<CapturedRequest>, req: CapturedRequest) {
    if let Some(existing) = list
        .iter_mut()
        .find(|i| i.url == req.url && i.method == req.method)
    {
        *existing = CapturedRequest {
            id: existing.id,
            ..req
        };
    } else {
        list.push(req);
    }
}

fn matches_capture_url(raw_url: &str, extensions: &[String]) -> bool {
    if extensions.is_empty() {
        return true;
    }
    let clean = raw_url
        .split(['?', '#'])
        .next()
        .unwrap_or(raw_url)
        .to_ascii_lowercase();
    extensions.iter().any(|ext| clean.ends_with(ext))
}

pub fn start_capture_session(
    rt: &tokio::runtime::Runtime,
    options: CaptureOptions,
    tx: mpsc::UnboundedSender<CaptureEvent>,
) -> CaptureSessionHandle {
    let token = CancellationToken::new();
    let session_token = token.clone();
    rt.spawn(async move {
        if let Err(err) = run_capture(options, session_token, &tx).await {
            let _ = tx.send(CaptureEvent::Error(err));
        }
        let _ = tx.send(CaptureEvent::Stopped);
    });
    CaptureSessionHandle(token)
}

async fn run_capture(
    options: CaptureOptions,
    token: CancellationToken,
    tx: &mpsc::UnboundedSender<CaptureEvent>,
) -> Result<(), String> {
    let resource_types: Vec<ResourceType> = options
        .resource_types
        .iter()
        .map(|t| {
            t.trim()
                .parse::<ResourceType>()
                .map_err(|_| format!("Unknown browser resource type '{t}'."))
        })
        .collect::<Result<_, _>>()?;
    let extensions: Vec<String> = options
        .extensions
        .iter()
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect();

    let mut cfg = BrowserConfig::builder()
        .disable_default_args()
        .args(["no-first-run", "no-default-browser-check"])
        .arg(("disable-blink-features", "AutomationControlled"))
        .arg(("lang", "en_US"))
        .viewport(None)
        .with_head();
    if let Some(proxy) = non_empty_str(options.proxy.as_deref()) {
        cfg = cfg.arg(("proxy-server", proxy));
    }

    let built = cfg
        .build()
        .map_err(|e| format!("Failed to configure Chrome/Chromium: {e}"))?;
    let (mut browser, mut handler) = Browser::launch(built)
        .await
        .map_err(|e| format!("Failed to launch Chrome/Chromium: {e}"))?;

    let handler_token = token.clone();
    let handler_task = tokio::spawn(async move {
        while let Some(item) = handler.next().await {
            if item.is_err() {
                handler_token.cancel();
                break;
            }
        }
    });

    if let Some(cookies_path) = non_empty_path(options.cookies_file.as_deref()) {
        let raw = fs::read(cookies_path)
            .await
            .map_err(|e| format!("Failed to read cookies file: {e}"))?;
        let params = netscape_to_cookie_params(&raw)?;
        browser
            .set_cookies(params)
            .await
            .map_err(|e| format!("Failed to load cookies into browser: {e}"))?;
    }

    let page = browser
        .new_page("about:blank")
        .await
        .map_err(|e| format!("Failed to open browser tab: {e}"))?;
    let mut events = page
        .event_listener::<EventRequestWillBeSent>()
        .await
        .map_err(|e| format!("Failed to attach network listener: {e}"))?;

    let _ = tx.send(CaptureEvent::Started);
    page.goto(options.url.trim())
        .await
        .map_err(|e| format!("Failed to navigate to '{}': {e}", options.url))?;

    let mut next_id = 1u64;
    loop {
        tokio::select! {
            _ = token.cancelled() => break,
            maybe_event = events.next() => {
                let Some(ev) = maybe_event else { break; };
                let Some(rt) = &ev.r#type else { continue; };
                if !resource_types.contains(rt) || !matches_capture_url(&ev.request.url, &extensions) {
                    continue;
                }
                let cookies = browser.get_cookies().await.unwrap_or_default();
                let headers = extract_headers(&ev.request);
                let post_data = extract_post_data(&ev.request);
                let curl_command = build_curl(&ev.request.method, &ev.request.url, &headers, post_data.as_deref());
                let _ = tx.send(CaptureEvent::RequestCaptured(CapturedRequest {
                    id: next_id,
                    method: ev.request.method.clone(),
                    url: ev.request.url.clone(),
                    resource_type: format!("{rt:?}").to_ascii_lowercase(),
                    headers,
                    post_data,
                    curl_command,
                    captured_cookies_netscape: browser_cookies_to_netscape(&cookies),
                    cookie_count: cookies.len(),
                }));
                next_id += 1;
            }
        }
    }

    let _ = browser.close().await;
    handler_task.abort();
    let _ = handler_task.await;
    Ok(())
}

fn extract_headers(req: &Request) -> Vec<(String, String)> {
    let Value::Object(obj) = req.headers.inner() else {
        return Vec::new();
    };
    obj.iter()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("content-length") && !k.starts_with(':'))
        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
        .collect()
}

fn extract_post_data(req: &Request) -> Option<String> {
    let mut body = String::new();
    for entry in req.post_data_entries.as_ref()? {
        if let Some(b64) = &entry.bytes
            && let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(b64)
        {
            body.push_str(&String::from_utf8_lossy(&decoded));
        }
    }
    (!body.is_empty()).then_some(body)
}

fn quote_sh(out: &mut String, value: &str) {
    out.push('\'');
    for ch in value.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
}

fn build_curl(method: &str, url: &str, headers: &[(String, String)], post: Option<&str>) -> String {
    let mut cmd = format!("curl -X {method}");
    for (k, v) in headers {
        if !k.eq_ignore_ascii_case("content-length") {
            cmd.push_str(" -H ");
            quote_sh(&mut cmd, &format!("{k}: {v}"));
        }
    }
    if let Some(body) = post.filter(|b| !b.is_empty()) {
        cmd.push_str(" -d ");
        quote_sh(&mut cmd, body);
    }
    cmd.push(' ');
    quote_sh(&mut cmd, url);
    cmd.push_str(" --compressed");
    cmd
}

fn browser_cookies_to_netscape(cookies: &[BrowserCookie]) -> String {
    let mut out = String::from(
        "# Netscape HTTP Cookie File\n# https://curl.se/docs/http-cookies.html\n# This file was generated by vsd-desktop!\n\n",
    );
    for c in cookies {
        let prefix = if c.http_only { "#HttpOnly_" } else { "" };
        let sub = if c.domain.starts_with('.') {
            "TRUE"
        } else {
            "FALSE"
        };
        let sec = if c.secure { "TRUE" } else { "FALSE" };
        let exp = if c.expires.is_finite() && c.expires > 0.0 {
            c.expires as i64
        } else {
            0
        };
        let _ = writeln!(
            out,
            "{prefix}{}\t{sub}\t{}\t{sec}\t{exp}\t{}\t{}",
            c.domain, c.path, c.name, c.value
        );
    }
    out
}

fn netscape_to_cookie_params(raw: &[u8]) -> Result<Vec<CookieParam>, String> {
    let text = std::str::from_utf8(raw).map_err(|e| format!("Cookies file is not UTF-8: {e}"))?;
    Cookies::parse(raw).map_err(|e| format!("Invalid cookies file: {e}"))?;
    let mut params = Vec::new();
    for line in text
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.is_empty())
    {
        let (http_only, eff) = match line.strip_prefix("#HttpOnly_") {
            Some(rest) => (true, rest),
            None if line.starts_with('#') => continue,
            None => (false, line),
        };
        let cols: Vec<&str> = eff.split('\t').collect();
        if cols.len() != 7 {
            continue;
        }
        let (domain, path, name, value) = (cols[0], cols[2], cols[5], cols[6]);
        let secure = cols[3].eq_ignore_ascii_case("true");
        let expires = cols[4].parse::<i64>().unwrap_or(0);
        let url = format!(
            "{}://{}{}",
            if secure { "https" } else { "http" },
            domain.strip_prefix('.').unwrap_or(domain),
            if path.starts_with('/') { path } else { "/" }
        );
        let mut b = CookieParam::builder()
            .name(name)
            .value(value)
            .url(url)
            .secure(secure)
            .http_only(http_only);
        if !domain.is_empty() {
            b = b.domain(domain);
        }
        if !path.is_empty() {
            b = b.path(path);
        }
        if expires > 0 {
            b = b.expires(TimeSinceEpoch::new(expires as f64));
        }
        params.push(
            b.build()
                .map_err(|e| format!("Failed to build cookie param '{name}': {e}"))?,
        );
    }
    Ok(params)
}
