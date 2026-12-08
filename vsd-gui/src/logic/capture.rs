use base64::Engine;
use chromiumoxide::{
    Browser, BrowserConfig,
    cdp::browser_protocol::network::{
        Cookie as BrowserCookie, CookieParam, EventRequestWillBeSent, Request, ResourceType,
        TimeSinceEpoch,
    },
};
use serde_json::Value;
use std::path::{Path, PathBuf};
use tokio_stream::StreamExt;
use vsd::{
    cookie::Cookies,
    tokio::{self, fs},
    tokio_util::sync::CancellationToken,
};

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
pub struct CaptureSessionHandle {
    token: CancellationToken,
}

impl CaptureSessionHandle {
    pub fn stop(&self) {
        self.token.cancel();
    }
}

pub const DEFAULT_CAPTURE_EXTENSIONS: [&str; 3] = [".m3u", ".m3u8", ".mpd"];

/// Parse a Netscape `cookies.txt` file and return how many cookies it contains.
pub fn count_netscape_cookies_in_file(path: &Path) -> Result<usize, String> {
    let raw = std::fs::read(path)
        .map_err(|e| format!("Failed to read cookies file '{}': {e}", path.display()))?;
    let parsed = Cookies::parse(&raw).map_err(|e| format!("Invalid cookies file: {e}"))?;
    Ok(parsed.len())
}

/// Deduplicate captured requests by `(method, url)`, updating metadata in place
/// while preserving the existing entry's ID so UI lists do not flicker or duplicate.
pub fn upsert_captured_request(list: &mut Vec<CapturedRequest>, req: CapturedRequest) {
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

pub fn matches_capture_url(raw_url: &str, extensions: &[String]) -> bool {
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

pub fn parse_resource_types(tokens: &[String]) -> Result<Vec<ResourceType>, String> {
    let mut parsed = Vec::new();
    for token in tokens {
        let rt = token
            .trim()
            .parse::<ResourceType>()
            .map_err(|_| format!("Unknown browser resource type '{token}'."))?;
        parsed.push(rt);
    }
    Ok(parsed)
}

pub fn starts_capture_session(
    rt: &tokio::runtime::Runtime,
    options: CaptureOptions,
    tx: async_channel::Sender<CaptureEvent>,
) -> CaptureSessionHandle {
    let token = CancellationToken::new();
    let session_token = token.clone();

    rt.spawn(async move {
        if let Err(err) = run_capture(options, session_token, &tx).await {
            let _ = tx.send(CaptureEvent::Error(err)).await;
        }
        let _ = tx.send(CaptureEvent::Stopped).await;
    });

    CaptureSessionHandle { token }
}

async fn run_capture(
    options: CaptureOptions,
    token: CancellationToken,
    tx: &async_channel::Sender<CaptureEvent>,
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

    if let Some(proxy) = options.proxy.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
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

    if let Some(cookies_path) = options
        .cookies_file
        .as_deref()
        .filter(|p| !p.as_os_str().is_empty())
    {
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

    let _ = tx.send(CaptureEvent::Started).await;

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
                let captured = CapturedRequest {
                    id: next_id,
                    method: event.request.method.clone(),
                    url: event.request.url.clone(),
                    resource_type: format!("{resource_type:?}").to_ascii_lowercase(),
                    headers: extract_headers(&event.request),
                    post_data: extract_post_data(&event.request),
                    curl_command: build_curl_command(&event.request),
                    captured_cookies_netscape: netscape,
                    cookie_count: cookies.len(),
                };
                next_id += 1;
                let _ = tx.send(CaptureEvent::RequestCaptured(captured)).await;
            }
        }
    }

    let _ = browser.close().await;
    handler_task.abort();
    let _ = handler_task.await;
    Ok(())
}

pub fn extract_headers(request: &Request) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Value::Object(obj) = request.headers.inner() {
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

pub fn extract_post_data(request: &Request) -> Option<String> {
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

pub fn build_curl_command(request: &Request) -> String {
    build_curl_command_parts(
        &request.method,
        &request.url,
        &extract_headers(request),
        extract_post_data(request).as_deref(),
    )
}

pub fn build_curl_command_parts(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    post_data: Option<&str>,
) -> String {
    let mut cmd = format!("curl -X {method}");
    for (key, value) in headers {
        if key.eq_ignore_ascii_case("content-length") {
            continue;
        }
        let escaped = value.replace('\'', "'\\''");
        cmd.push_str(&format!(" -H '{key}: {escaped}'"));
    }
    if let Some(body) = post_data
        && !body.is_empty()
    {
        let escaped = body.replace('\'', "'\\''");
        cmd.push_str(&format!(" -d '{escaped}'"));
    }
    let escaped_url = url.replace('\'', "'\\''");
    cmd.push_str(&format!(" '{escaped_url}' --compressed"));
    cmd
}

pub fn browser_cookies_to_netscape(cookies: &[BrowserCookie]) -> String {
    let mut out = String::from(
        "# Netscape HTTP Cookie File\n\
         # https://curl.se/docs/http-cookies.html\n\
         # This file was generated by vsd-gui!\n\n",
    );
    for c in cookies {
        let domain_col = if c.http_only {
            format!("#HttpOnly_{}", c.domain)
        } else {
            c.domain.clone()
        };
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
        out.push_str(&format!(
            "{domain_col}\t{include_subdomains}\t{}\t{secure}\t{expires}\t{}\t{}\n",
            c.path, c.name, c.value
        ));
    }
    out
}

pub fn netscape_to_cookie_params(raw: &[u8]) -> Result<Vec<CookieParam>, String> {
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
        let parts: Vec<&str> = effective.split('\t').collect();
        if parts.len() != 7 {
            continue;
        }
        let domain = parts[0];
        let path = parts[2];
        let secure = parts[3].eq_ignore_ascii_case("true");
        let expires = parts[4].parse::<i64>().unwrap_or(0);
        let name = parts[5];
        let value = parts[6];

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

#[cfg(test)]
mod tests {
    use super::*;
    use chromiumoxide::cdp::browser_protocol::network::{CookiePriority, CookieSameSite};

    #[test]
    fn curl_command_escapes_quotes_and_skips_content_length() {
        let cmd = build_curl_command_parts(
            "POST",
            "https://example.com/live/master.m3u8?a='1'",
            &[
                ("Content-Length".to_owned(), "12".to_owned()),
                ("User-Agent".to_owned(), "Mozilla/5.0".to_owned()),
                ("X-Token".to_owned(), "abc'def".to_owned()),
            ],
            Some("{\"k\":'v'}"),
        );
        assert!(!cmd.contains("Content-Length"));
        assert!(cmd.contains("-H 'User-Agent: Mozilla/5.0'"));
        assert!(cmd.contains("-H 'X-Token: abc'\\''def'"));
        assert!(cmd.contains("-d '{\"k\":'\\''v'\\''}'"));
        assert!(cmd.ends_with("'https://example.com/live/master.m3u8?a='\\''1'\\''' --compressed"));
    }

    #[test]
    fn browser_cookies_roundtrip_with_vsd_cookie_parser() {
        let cookies = vec![BrowserCookie {
            name: "session".to_owned(),
            value: "secret123".to_owned(),
            domain: ".example.com".to_owned(),
            path: "/".to_owned(),
            expires: 1_800_000_000.0,
            size: 16,
            http_only: true,
            secure: true,
            session: false,
            same_site: Some(CookieSameSite::Lax),
            priority: CookiePriority::Medium,
            source_scheme: chromiumoxide::cdp::browser_protocol::network::CookieSourceScheme::Secure,
            source_port: 443,
            partition_key: None,
            partition_key_opaque: None,
        }];
        let netscape = browser_cookies_to_netscape(&cookies);
        let parsed = Cookies::parse(netscape.as_bytes()).unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(parsed[0].as_header().contains("session=secret123"));

        let params = netscape_to_cookie_params(netscape.as_bytes()).unwrap();
        assert_eq!(params.len(), 1);
        assert_eq!(params[0].name, "session");
    }

    #[test]
    fn extension_filter_matches_only_m3u_m3u8_mpd() {
        let exts: Vec<String> = DEFAULT_CAPTURE_EXTENSIONS
            .iter()
            .map(|e| (*e).to_owned())
            .collect();
        assert!(matches_capture_url(
            "https://cdn.example.com/live/master.m3u8?token=abc",
            &exts
        ));
        assert!(matches_capture_url(
            "https://cdn.example.com/dash/manifest.MPD#t=10",
            &exts
        ));
        assert!(matches_capture_url("https://cdn.example.com/list.m3u", &exts));
        assert!(!matches_capture_url("https://cdn.example.com/subs.vtt", &exts));
        assert!(!matches_capture_url("https://cdn.example.com/subs.srt", &exts));
        assert!(!matches_capture_url("https://cdn.example.com/seg.ts", &exts));
    }

    #[test]
    fn upsert_captured_request_deduplicates_matching_method_and_url() {
        let mut list = Vec::new();
        let make = |id: u64, method: &str, url: &str, ua: &str| CapturedRequest {
            id,
            method: method.to_owned(),
            url: url.to_owned(),
            resource_type: "xhr".to_owned(),
            headers: vec![("User-Agent".to_owned(), ua.to_owned())],
            post_data: None,
            curl_command: format!("curl {url}"),
            captured_cookies_netscape: String::new(),
            cookie_count: id as usize,
        };

        upsert_captured_request(&mut list, make(1, "GET", "https://cdn.example.com/a.m3u8", "UA1"));
        upsert_captured_request(&mut list, make(2, "GET", "https://cdn.example.com/a.m3u8", "UA2"));
        upsert_captured_request(&mut list, make(3, "POST", "https://cdn.example.com/a.m3u8", "UA3"));

        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, 1);
        assert_eq!(list[0].headers[0].1, "UA2");
        assert_eq!(list[0].cookie_count, 2);
        assert_eq!(list[1].id, 3);
    }

    #[test]
    fn count_netscape_cookies_in_file_counts_valid_entries() {
        let dir = std::env::temp_dir().join("vsd_gui_capture_cookie_count_test");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("cookies.txt");
        std::fs::write(
            &file,
            "# Netscape HTTP Cookie File\n.example.com\tTRUE\t/\tTRUE\t1800000000\ta\t1\n.example.com\tTRUE\t/\tTRUE\t1800000000\tb\t2\n",
        )
        .unwrap();

        assert_eq!(count_netscape_cookies_in_file(&file).unwrap(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
