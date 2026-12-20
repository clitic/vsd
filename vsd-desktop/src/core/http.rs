use std::{fs, path::Path, sync::Arc, time::Duration};

use vsd::{
    cookie::Cookies,
    reqwest::{
        Client, Proxy, Url,
        cookie::Jar,
        header::{HeaderMap, HeaderName, HeaderValue},
    },
};

use super::util::{non_empty_path, non_empty_str};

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

fn parse_proxy(proxy: Option<&str>) -> Result<Option<(String, Proxy)>, String> {
    let Some(proxy_url) = non_empty_str(proxy) else {
        return Ok(None);
    };
    let parsed =
        Proxy::all(proxy_url).map_err(|e| format!("Invalid proxy URL in Settings: {e}"))?;
    Ok(Some((proxy_url.to_owned(), parsed)))
}

/// Validate and trim an optional proxy URL string.
pub fn validate_proxy_url(proxy: Option<&str>) -> Result<Option<String>, String> {
    parse_proxy(proxy).map(|opt| opt.map(|(url, _)| url))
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

    if let Some((_, parsed_proxy)) = parse_proxy(proxy)? {
        builder = builder.proxy(parsed_proxy);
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
