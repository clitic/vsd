use base64::Engine;
use chromiumoxide::{
    Browser, BrowserConfig,
    cdp::browser_protocol::network::{
        Cookie as BrowserCookie, CookieParam, EventRequestWillBeSent, Request, ResourceType,
        TimeSinceEpoch,
    },
};
use serde_json::Value;
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};
use tokio_stream::StreamExt;
use vsd::{
    cookie::Cookies,
    tokio::{self, fs, sync::mpsc},
    tokio_util::sync::CancellationToken,
};

use crate::util::{non_empty_path, non_empty_str};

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

/// Parse a Netscape `cookies.txt` file and return how many cookies it contains.
pub(super) fn count_netscape_cookies_in_file(path: &Path) -> Result<usize, String> {
    let raw = std::fs::read(path)
        .map_err(|e| format!("Failed to read cookies file '{}': {e}", path.display()))?;
    let parsed = Cookies::parse(&raw)
        .map_err(|e| format!("Could not parse cookies from '{}': {e}", path.display()))?;
    Ok(parsed.len())
}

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

fn matches_capture_url(raw_url: &str, extensions: &[String]) -> bool {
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

pub(super) fn starts_capture_session(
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

fn build_curl_command_parts(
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

fn browser_cookies_to_netscape(cookies: &[BrowserCookie]) -> String {
    const HEADER: &str = "# Netscape HTTP Cookie File\n\
        # https://curl.se/docs/http-cookies.html\n\
        # This file was generated by vsd-desktop!\n\n";
    let mut out = String::with_capacity(HEADER.len() + cookies.len() * 64);
    out.push_str(HEADER);
    for c in cookies {
        if c.http_only {
            out.push_str("#HttpOnly_");
        }
        let include_subdomains = if c.domain.starts_with('.') {
            "TRUE"
        } else {
            "FALSE"
        };
        let secure = if c.secure { "TRUE" } else { "FALSE" };
        let expires = if c.expires.is_finite() && c.expires > 0.0 {
            c.expires as i64
        } else {
            0
        };
        let _ = writeln!(
            out,
            "{}\t{include_subdomains}\t{}\t{secure}\t{expires}\t{}\t{}",
            c.domain, c.path, c.name, c.value
        );
    }
    out
}

fn netscape_to_cookie_params(raw: &[u8]) -> Result<Vec<CookieParam>, String> {
    let text = std::str::from_utf8(raw).map_err(|e| format!("Cookies file is not UTF-8: {e}"))?;
    // Validate syntax via vsd's Netscape parser first.
    let _ = Cookies::parse(raw).map_err(|e| format!("Invalid cookies file: {e}"))?;

    let mut params = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            continue;
        }
        let (http_only, effective) = if let Some(rest) = trimmed.strip_prefix("#HttpOnly_") {
            (true, rest)
        } else if trimmed.starts_with('#') {
            continue;
        } else {
            (false, trimmed)
        };
        let mut fields = effective.split('\t');
        let (
            Some(domain),
            Some(_include_subdomains),
            Some(path),
            Some(secure_str),
            Some(expires_str),
            Some(name),
            Some(value),
            None,
        ) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        )
        else {
            continue;
        };
        let secure = secure_str.eq_ignore_ascii_case("true");
        let expires = expires_str.parse::<i64>().unwrap_or(0);

        let url = format!(
            "{}://{}{}",
            if secure { "https" } else { "http" },
            domain.strip_prefix('.').unwrap_or(domain),
            if path.starts_with('/') { path } else { "/" }
        );

        let mut builder = CookieParam::builder()
            .name(name)
            .value(value)
            .url(url)
            .secure(secure)
            .http_only(http_only);
        if !domain.is_empty() {
            builder = builder.domain(domain);
        }
        if !path.is_empty() {
            builder = builder.path(path);
        }
        if expires > 0 {
            builder = builder.expires(TimeSinceEpoch::new(expires as f64));
        }
        let param = builder
            .build()
            .map_err(|e| format!("Failed to build cookie param '{name}': {e}"))?;
        params.push(param);
    }
    Ok(params)
}
