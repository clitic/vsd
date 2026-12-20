use std::{fmt::Write as _, path::PathBuf};

use base64::Engine;
use chromiumoxide::{
    Browser, BrowserConfig,
    cdp::browser_protocol::network::{EventRequestWillBeSent, Request, ResourceType},
};
use serde_json::Value;
use tokio_stream::StreamExt;
use vsd::{
    tokio::{self, fs, sync::mpsc},
    tokio_util::sync::CancellationToken,
};

use super::cookies::{browser_cookies_to_netscape, netscape_to_cookie_params};
use crate::core::util::{non_empty_path, non_empty_str};

#[derive(Clone, Debug)]
pub(super) struct CaptureOptions {
    pub url: String,
    pub cookies_file: Option<PathBuf>,
    pub extensions: Vec<String>,
    pub resource_types: Vec<String>,
    pub proxy: Option<String>,
}

#[derive(Clone, Debug)]
pub(super) struct CapturedRequest {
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
pub(super) enum CaptureEvent {
    Started,
    RequestCaptured(CapturedRequest),
    Stopped,
    Error(String),
}

#[derive(Clone)]
pub(super) struct CaptureSessionHandle {
    token: CancellationToken,
}

impl CaptureSessionHandle {
    pub fn stop(&self) {
        self.token.cancel();
    }
}

pub(super) const DEFAULT_CAPTURE_EXTENSIONS: [&str; 3] = [".m3u", ".m3u8", ".mpd"];

/// Deduplicate captured requests by `(method, url)`, updating metadata in place
/// while preserving the existing entry's ID so UI lists do not flicker or duplicate.
pub(super) fn upsert_captured_request(list: &mut Vec<CapturedRequest>, req: CapturedRequest) {
    if let Some(existing) = list
        .iter_mut()
        .find(|item| item.url == req.url && item.method == req.method)
    {
        existing.resource_type = req.resource_type;
        existing.headers = req.headers;
        existing.post_data = req.post_data;
        existing.curl_command = req.curl_command;
        existing.captured_cookies_netscape = req.captured_cookies_netscape;
        existing.cookie_count = req.cookie_count;
    } else {
        list.push(req);
    }
}

pub(super) fn matches_capture_url(raw_url: &str, extensions: &[String]) -> bool {
    if extensions.is_empty() {
        return true;
    }
    let clean_url = raw_url
        .split(['?', '#'])
        .next()
        .unwrap_or(raw_url)
        .to_ascii_lowercase();
    extensions.iter().any(|ext| clean_url.ends_with(ext))
}

fn parse_resource_types(tokens: &[String]) -> Result<Vec<ResourceType>, String> {
    let mut parsed = Vec::with_capacity(tokens.len());
    for token in tokens {
        let rt = token
            .trim()
            .parse::<ResourceType>()
            .map_err(|_| format!("Unknown browser resource type '{token}'."))?;
        parsed.push(rt);
    }
    Ok(parsed)
}

pub(super) fn start_capture_session(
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

    CaptureSessionHandle { token }
}

async fn run_capture(
    options: CaptureOptions,
    token: CancellationToken,
    tx: &mpsc::UnboundedSender<CaptureEvent>,
) -> Result<(), String> {
    let resource_types = parse_resource_types(&options.resource_types)?;
    let extensions = options
        .extensions
        .iter()
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect::<Vec<_>>();

    let mut config = BrowserConfig::builder()
        .disable_default_args()
        .args(["no-first-run", "no-default-browser-check"])
        .arg(("disable-blink-features", "AutomationControlled"))
        .arg(("lang", "en_US"))
        .viewport(None)
        .with_head();

    if let Some(proxy) = non_empty_str(options.proxy.as_deref()) {
        config = config.arg(("proxy-server", proxy));
    }

    let built = config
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

    let mut request_events = page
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
            maybe_event = request_events.next() => {
                let Some(event) = maybe_event else {
                    break;
                };
                let Some(resource_type) = &event.r#type else {
                    continue;
                };
                if !resource_types.iter().any(|rt| rt == resource_type) {
                    continue;
                }
                let raw_url = event.request.url.as_str();
                if !matches_capture_url(raw_url, &extensions) {
                    continue;
                }

                let cookies = browser.get_cookies().await.unwrap_or_default();
                let netscape = browser_cookies_to_netscape(&cookies);
                let headers = extract_headers(&event.request);
                let post_data = extract_post_data(&event.request);
                let curl_command = build_curl_command_parts(
                    &event.request.method,
                    &event.request.url,
                    &headers,
                    post_data.as_deref(),
                );
                let captured = CapturedRequest {
                    id: next_id,
                    method: event.request.method.clone(),
                    url: event.request.url.clone(),
                    resource_type: format!("{resource_type:?}").to_ascii_lowercase(),
                    headers,
                    post_data,
                    curl_command,
                    captured_cookies_netscape: netscape,
                    cookie_count: cookies.len(),
                };
                next_id += 1;
                let _ = tx.send(CaptureEvent::RequestCaptured(captured));
            }
        }
    }

    let _ = browser.close().await;
    handler_task.abort();
    let _ = handler_task.await;
    Ok(())
}

fn extract_headers(request: &Request) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Value::Object(obj) = request.headers.inner() {
        out.reserve(obj.len());
        for (key, value) in obj {
            if key.eq_ignore_ascii_case("content-length") || key.starts_with(':') {
                continue;
            }
            if let Some(val) = value.as_str() {
                out.push((key.clone(), val.to_owned()));
            }
        }
    }
    out
}

fn extract_post_data(request: &Request) -> Option<String> {
    let entries = request.post_data_entries.as_ref()?;
    let mut body = String::new();
    for entry in entries {
        if let Some(b64_str) = &entry.bytes
            && let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(b64_str)
        {
            body.push_str(&String::from_utf8_lossy(&decoded));
        }
    }
    (!body.is_empty()).then_some(body)
}

fn write_shell_single_quoted(out: &mut String, value: &str) {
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

pub(super) fn build_curl_command_parts(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    post_data: Option<&str>,
) -> String {
    let mut cmd = String::with_capacity(64 + url.len() + headers.len() * 32);
    let _ = write!(cmd, "curl -X {method}");
    for (key, value) in headers {
        if key.eq_ignore_ascii_case("content-length") {
            continue;
        }
        cmd.push_str(" -H ");
        let mut header_line = String::with_capacity(key.len() + 2 + value.len());
        header_line.push_str(key);
        header_line.push_str(": ");
        header_line.push_str(value);
        write_shell_single_quoted(&mut cmd, &header_line);
    }
    if let Some(body) = post_data
        && !body.is_empty()
    {
        cmd.push_str(" -d ");
        write_shell_single_quoted(&mut cmd, body);
    }
    cmd.push(' ');
    write_shell_single_quoted(&mut cmd, url);
    cmd.push_str(" --compressed");
    cmd
}
