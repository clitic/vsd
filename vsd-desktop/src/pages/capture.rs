use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::Arc,
};

use base64::Engine;
use chromiumoxide::{
    Browser, BrowserConfig,
    cdp::browser_protocol::network::{
        Cookie as BrowserCookie, CookieParam, EventRequestWillBeSent, Request, ResourceType,
        TimeSinceEpoch,
    },
};
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement, ParentElement,
    Render, StatefulInteractiveElement as _, Styled, Subscription, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use serde_json::Value;
use tokio_stream::StreamExt;
use vsd::{
    cookie::Cookies,
    tokio::{self, fs, runtime::Runtime, sync::mpsc},
    tokio_util::sync::CancellationToken,
};

use crate::{
    core::{
        non_empty_path, non_empty_str,
        settings::{SettingsGlobal, active_language},
    },
    i18n,
    ui::{
        bordered_list, card_enter, card_title, col, copy_button, error_alert, icon_button,
        input_paste_button, new_input, page_header, paste_clipboard_into_input, pick_path, row,
    },
};

const DEFAULT_CAPTURE_EXTENSIONS: [&str; 3] = [".m3u", ".m3u8", ".mpd"];

#[derive(Debug, Clone)]
pub struct CaptureToSaveEvent {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub cookies_netscape: Option<String>,
    pub cookies_file: Option<PathBuf>,
}

struct CookiesFile {
    path: Option<PathBuf>,
    status: Option<Result<usize, String>>,
    last_default: Option<PathBuf>,
}

impl CookiesFile {
    fn from_default(default: Option<PathBuf>) -> Self {
        let status = default.as_deref().map(count_netscape_cookies_in_file);
        Self {
            path: default.clone(),
            status,
            last_default: default,
        }
    }
    fn valid_path(&self) -> Option<PathBuf> {
        (!matches!(self.status, Some(Err(_))))
            .then(|| self.path.clone())
            .flatten()
    }
    fn set(&mut self, path: Option<PathBuf>) {
        self.status = path.as_deref().map(count_netscape_cookies_in_file);
        self.path = path;
    }
    fn sync_default(&mut self, next: Option<PathBuf>) -> bool {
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

pub struct CaptureView {
    runtime: Arc<Runtime>,
    url_input: Entity<InputState>,
    cookies: CookiesFile,
    capturing: bool,
    status_error: Option<String>,
    captured_requests: Vec<CapturedRequest>,
    active_session: Option<CaptureSessionHandle>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CaptureToSaveEvent> for CaptureView {}

impl CaptureView {
    pub fn new(runtime: Arc<Runtime>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let default_cookies = cx.global::<SettingsGlobal>().0.cookies_path.clone();
        let url_ph = i18n::capture::url_placeholder(active_language(cx));
        let url_input = new_input(window, cx, url_ph, None);
        let sub_url = cx.subscribe_in(&url_input, window, |this, _, ev: &InputEvent, w, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) && !this.capturing {
                this.start_capture(w, cx);
            }
        });
        let sub_settings = cx.observe_global::<SettingsGlobal>(|this, cx| {
            if this
                .cookies
                .sync_default(cx.global::<SettingsGlobal>().0.cookies_path.clone())
            {
                cx.notify();
            }
        });
        Self {
            runtime,
            url_input,
            cookies: CookiesFile::from_default(default_cookies),
            capturing: false,
            status_error: None,
            captured_requests: Vec::new(),
            active_session: None,
            _subscriptions: vec![sub_url, sub_settings],
        }
    }

    fn start_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.capturing {
            return;
        }
        let url = self.url_input.read(cx).value().trim().to_string();
        if url.is_empty() {
            self.status_error = Some(i18n::capture::err_empty_url(active_language(cx)).to_string());
            return cx.notify();
        }
        if let Err(e) = vsd::reqwest::Url::parse(&url) {
            self.status_error = Some(format!("Invalid webpage URL: {e}"));
            return cx.notify();
        }
        let opts = CaptureOptions {
            url,
            cookies_file: self.cookies.valid_path(),
            extensions: DEFAULT_CAPTURE_EXTENSIONS
                .iter()
                .map(|e| (*e).to_owned())
                .collect(),
            resource_types: vec!["fetch".to_owned(), "xhr".to_owned()],
            proxy: non_empty_str(cx.global::<SettingsGlobal>().0.proxy.as_deref())
                .map(str::to_owned),
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        self.capturing = true;
        self.status_error = None;
        self.active_session = Some(start_capture_session(&self.runtime, opts, tx));
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            while let Some(ev) = rx.recv().await {
                let keep = this.update_in(cx, |this, _, cx| match ev {
                    CaptureEvent::Started => {
                        this.capturing = true;
                        cx.notify();
                        true
                    }
                    CaptureEvent::RequestCaptured(req) => {
                        upsert_captured_request(&mut this.captured_requests, req);
                        cx.notify();
                        true
                    }
                    CaptureEvent::Error(err) => {
                        this.status_error = Some(err);
                        this.capturing = false;
                        this.active_session = None;
                        cx.notify();
                        false
                    }
                    CaptureEvent::Stopped => {
                        this.capturing = false;
                        this.active_session = None;
                        cx.notify();
                        false
                    }
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn stop_capture(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.active_session.take() {
            session.stop();
        }
        self.capturing = false;
        cx.notify();
    }

    fn render_cookies_badge(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let path = self.cookies.path.as_ref()?;
        if let Some(Err(err)) = &self.cookies.status {
            return Some(error_alert("cap-cookies-error-alert", err.clone()));
        }
        let l = active_language(cx);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let label = match &self.cookies.status {
            Some(Ok(n)) => i18n::capture::attached_cookies_count(l, *n, &name),
            _ => i18n::capture::attached_cookies(l, &name),
        };
        Some(
            h_flex()
                .gap_1p5()
                .items_center()
                .child(Tag::primary().small().child(label))
                .child(
                    Button::new("cap-clear-cookies")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(LucideIcon::Trash))
                        .accessibility_label(i18n::capture::remove_cookies_a11y(l))
                        .disabled(self.capturing)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cookies.set(None);
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    fn render_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = active_language(cx);
        let paste_btn = input_paste_button(
            "paste-capture-url-btn",
            self.capturing,
            cx,
            cx.listener(|this, _, w, cx| {
                if !this.capturing && paste_clipboard_into_input(&this.url_input, w, cx) {
                    this.status_error = None;
                    cx.notify();
                }
            }),
        );
        let action_btn = if self.capturing {
            Button::new("stop-capture-btn")
                .danger()
                .icon(Icon::new(LucideIcon::Close))
                .label(i18n::capture::stop(l))
                .on_click(cx.listener(|this, _, _, cx| this.stop_capture(cx)))
        } else {
            Button::new("start-capture-btn")
                .primary()
                .icon(Icon::new(LucideIcon::Radar))
                .label(i18n::capture::start(l))
                .on_click(cx.listener(|this, _, w, cx| this.start_capture(w, cx)))
        };

        GroupBox::new()
            .fill()
            .child(
                col()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.url_input)
                                        .disabled(self.capturing)
                                        .suffix(paste_btn),
                                ),
                            )
                            .child(
                                Button::new("cap-load-cookies-btn")
                                    .outline()
                                    .icon(Icon::new(LucideIcon::Cookie))
                                    .label(i18n::capture::load_cookies(l))
                                    .accessibility_label(i18n::capture::load_cookies_a11y(l))
                                    .disabled(self.capturing)
                                    .on_click(cx.listener(move |_, _, w, cx| {
                                        let weak = cx.entity().downgrade();
                                        pick_path(
                                            i18n::common::pick_cookies_prompt(l),
                                            false,
                                            w,
                                            cx,
                                            move |p, _, cx| {
                                                let _ = weak.update(cx, |this, cx| {
                                                    this.cookies.set(Some(p));
                                                    cx.notify();
                                                });
                                            },
                                        );
                                    })),
                            )
                            .child(action_btn),
                    )
                    .when_some(self.render_cookies_badge(cx), |el, b| el.child(b))
                    .when_some(self.status_error.as_ref(), |el, e| {
                        el.child(error_alert("capture-error-alert", e.clone()))
                    }),
            )
            .into_any_element()
    }

    fn render_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = active_language(cx);
        let cookies_file = self.cookies.valid_path();
        let header = row()
            .items_center()
            .justify_between()
            .gap_3()
            .flex_wrap()
            .child(card_title(i18n::capture::results_title(l), cx))
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(i18n::capture::count(l, self.captured_requests.len())),
                    )
                    .child(
                        Button::new("clear-captured-btn")
                            .ghost()
                            .small()
                            .icon(Icon::new(LucideIcon::Trash))
                            .label(i18n::common::clear_all(l))
                            .disabled(self.captured_requests.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.captured_requests.clear();
                                cx.notify();
                            })),
                    ),
            );

        let rows: Vec<AnyElement> =
            self.captured_requests
                .iter()
                .rev()
                .enumerate()
                .map(|(ix, req)| {
                    let (id, href, fwd_url, fwd_headers, fwd_cookies, fwd_file) = (
                        req.id,
                        req.url.clone(),
                        req.url.clone(),
                        req.headers.clone(),
                        req.captured_cookies_netscape.clone(),
                        cookies_file.clone(),
                    );
                    row()
                        .id(("cap-row", id))
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .when(ix > 0, |el| el.border_t_1().border_color(cx.theme().border))
                        .bg(cx.theme().background)
                        .hover(|s| s.bg(cx.theme().list_hover))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    div()
                                        .id(("cap-link", id))
                                        .w_full()
                                        .min_w_0()
                                        .text_sm()
                                        .font_medium()
                                        .text_color(cx.theme().foreground)
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(cx.theme().link))
                                        .on_click(move |_, _, cx| cx.open_url(&href))
                                        .child(req.url.clone()),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .flex_wrap()
                                        .child(Tag::secondary().small().child(req.method.clone()))
                                        .child(
                                            Tag::secondary()
                                                .small()
                                                .child(req.resource_type.clone()),
                                        )
                                        .child(Tag::secondary().small().child(
                                            i18n::capture::headers_tag(l, req.headers.len()),
                                        ))
                                        .when(req.post_data.is_some(), |el| {
                                            el.child(
                                                Tag::secondary()
                                                    .small()
                                                    .child(i18n::capture::post_body(l)),
                                            )
                                        })
                                        .when(req.cookie_count > 0, |el| {
                                            el.child(Tag::secondary().small().child(
                                                i18n::capture::cookies_tag(l, req.cookie_count),
                                            ))
                                        }),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1()
                                .child(
                                    icon_button(
                                        ("cap-dl", id),
                                        LucideIcon::Download,
                                        i18n::capture::send_to_save_a11y(l),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.stop_capture(cx);
                                            cx.emit(CaptureToSaveEvent {
                                                url: fwd_url.clone(),
                                                headers: fwd_headers.clone(),
                                                cookies_netscape: (!fwd_cookies.is_empty())
                                                    .then(|| fwd_cookies.clone()),
                                                cookies_file: fwd_file.clone(),
                                            });
                                        },
                                    )),
                                )
                                .child(copy_button(
                                    ("cap-copy-curl", id),
                                    req.curl_command.clone(),
                                    i18n::capture::copy_curl_a11y(l),
                                    i18n::capture::copied_curl,
                                    true,
                                )),
                        )
                        .into_any_element()
                })
                .collect();

        let card = if rows.is_empty() {
            GroupBox::new()
                .fill()
                .child(
                    col().gap_3().child(header).child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(i18n::capture::empty(l)),
                    ),
                )
                .into_any_element()
        } else {
            col()
                .flex_1()
                .min_h_0()
                .p_4()
                .gap_3()
                .rounded(cx.theme().radius)
                .bg(cx.theme().group_box)
                .text_color(cx.theme().group_box_foreground)
                .child(div().flex_shrink_0().child(header))
                .child(
                    col()
                        .id("capture-results-list-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .child(bordered_list(rows, cx)),
                )
                .into_any_element()
        };
        card_enter(
            col().flex_1().min_h_0().child(card),
            "capture-links-card",
            cx,
        )
    }
}

impl Render for CaptureView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = active_language(cx);
        v_flex()
            .size_full()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .p_6()
            .gap_5()
            .child(div().flex_shrink_0().child(page_header(
                i18n::capture::title(l),
                i18n::capture::subtitle(l),
                None,
                cx,
            )))
            .child(div().flex_shrink_0().child(self.render_controls(cx)))
            .child(self.render_results(cx))
    }
}

#[derive(Clone, Debug)]
struct CaptureOptions {
    url: String,
    cookies_file: Option<PathBuf>,
    extensions: Vec<String>,
    resource_types: Vec<String>,
    proxy: Option<String>,
}

#[derive(Clone, Debug)]
struct CapturedRequest {
    id: u64,
    method: String,
    url: String,
    resource_type: String,
    headers: Vec<(String, String)>,
    post_data: Option<String>,
    curl_command: String,
    captured_cookies_netscape: String,
    cookie_count: usize,
}

#[derive(Clone, Debug)]
enum CaptureEvent {
    Started,
    RequestCaptured(CapturedRequest),
    Stopped,
    Error(String),
}

#[derive(Clone)]
struct CaptureSessionHandle(CancellationToken);

impl CaptureSessionHandle {
    fn stop(&self) {
        self.0.cancel();
    }
}

fn count_netscape_cookies_in_file(path: &Path) -> Result<usize, String> {
    let raw = std::fs::read(path)
        .map_err(|e| format!("Failed to read cookies file '{}': {e}", path.display()))?;
    Cookies::parse(&raw)
        .map(|c| c.len())
        .map_err(|e| format!("Could not parse cookies from '{}': {e}", path.display()))
}

fn upsert_captured_request(list: &mut Vec<CapturedRequest>, req: CapturedRequest) {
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

fn start_capture_session(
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
