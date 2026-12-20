mod browser;
mod results;

use std::{path::PathBuf, sync::Arc};

use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, IntoElement,
    ParentElement, Render, SharedString, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        Disableable as _, Icon, Sizable as _,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use vsd::tokio::sync::mpsc;

use self::browser::{
    CaptureEvent, CaptureOptions, CaptureSessionHandle, CapturedRequest,
    DEFAULT_CAPTURE_EXTENSIONS, count_netscape_cookies_in_file, starts_capture_session,
    upsert_captured_request,
};
use crate::{
    app::CaptureToSaveEvent,
    downloads::DownloadManager,
    settings::SettingsGlobal,
    widgets::{input_paste_button, page_header, paste_clipboard_into_input},
};

pub struct CaptureView {
    download_manager: Arc<DownloadManager>,

    url_input: Entity<InputState>,
    cookies: CookiesFileSelection,

    capturing: bool,
    status_error: Option<String>,
    captured_requests: Vec<CapturedRequest>,
    active_session: Option<CaptureSessionHandle>,

    _subscriptions: Vec<gpui_kit::Subscription>,
}

impl EventEmitter<CaptureToSaveEvent> for CaptureView {}

impl CaptureView {
    pub fn new(
        download_manager: Arc<DownloadManager>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = cx.global::<SettingsGlobal>().0.clone();

        let url_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://example.com/watch"));

        let sub_url = cx.subscribe_in(
            &url_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && !this.capturing {
                    this.start_capture(window, cx);
                }
            },
        );
        let sub_settings = cx.observe_global::<SettingsGlobal>(|this, cx| {
            let current_default = cx
                .global::<SettingsGlobal>()
                .0
                .defaults
                .cookies_file
                .clone();
            if this.cookies.sync_default(current_default) {
                cx.notify();
            }
        });

        let cookies = CookiesFileSelection::from_default(settings.defaults.cookies_file.clone());

        Self {
            download_manager,
            url_input,
            cookies,
            capturing: false,
            status_error: None,
            captured_requests: Vec::new(),
            active_session: None,
            _subscriptions: vec![sub_url, sub_settings],
        }
    }

    fn paste_url_from_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.capturing {
            return;
        }
        if paste_clipboard_into_input(&self.url_input, window, cx) {
            self.status_error = None;
            cx.notify();
        }
    }

    fn browse_cookies_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        browse_cookies_file_into(window, cx, |this, path, _| {
            this.cookies.set_path(Some(path));
        });
    }

    fn start_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.capturing {
            return;
        }

        let url = self.url_input.read(cx).value().trim().to_string();
        if url.is_empty() {
            self.status_error = Some("Enter a webpage URL before starting capture.".to_string());
            cx.notify();
            return;
        }
        if let Err(e) = vsd::reqwest::Url::parse(&url) {
            self.status_error = Some(format!("Invalid webpage URL: {e}"));
            cx.notify();
            return;
        }

        let global_proxy = cx
            .global::<SettingsGlobal>()
            .0
            .proxy
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(ToOwned::to_owned);

        let opts = CaptureOptions {
            url,
            cookies_file: self.cookies.path.clone(),
            extensions: DEFAULT_CAPTURE_EXTENSIONS
                .iter()
                .map(|e| (*e).to_owned())
                .collect(),
            resource_types: vec!["fetch".to_owned(), "xhr".to_owned()],
            proxy: global_proxy,
        };

        self.capturing = true;
        self.status_error = None;

        let (tx, mut rx) = mpsc::unbounded_channel();
        let handle = starts_capture_session(self.download_manager.runtime(), opts, tx);
        self.active_session = Some(handle);
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            while let Some(ev) = rx.recv().await {
                let keep_going = this.update_in(cx, |this, _, cx| match ev {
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
                match keep_going {
                    Ok(true) => {}
                    _ => break,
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

    fn render_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let paste_btn = input_paste_button(
            "paste-capture-url-btn",
            self.capturing,
            cx.listener(|this, _, window, cx| {
                this.paste_url_from_clipboard(window, cx);
            }),
        );

        let cookies_badge = render_cookies_badge(
            &self.cookies,
            "cap-clear-cookies",
            self.capturing,
            cx.listener(|this, _, _, cx| {
                this.cookies.set_path(None);
                cx.notify();
            }),
        );

        GroupBox::new()
            .fill()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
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
                            .child(load_cookies_button(
                                "cap-load-cookies-btn",
                                self.capturing,
                                cx.listener(|this, _, window, cx| {
                                    this.browse_cookies_file(window, cx);
                                }),
                            ))
                            .child(if self.capturing {
                                Button::new("stop-capture-btn")
                                    .danger()
                                    .icon(Icon::new(LucideIcon::Close))
                                    .label("Stop Capture")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.stop_capture(cx);
                                    }))
                            } else {
                                Button::new("start-capture-btn")
                                    .primary()
                                    .icon(Icon::new(LucideIcon::Radar))
                                    .label("Start Capture")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.start_capture(window, cx);
                                    }))
                            }),
                    )
                    .when_some(cookies_badge, |el, badge| el.child(badge))
                    .when_some(self.status_error.as_ref(), |el, err| {
                        el.child(
                            Alert::error("capture-error-alert", err.clone())
                                .with_size(gpui_kit::component::Size::Small),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Render for CaptureView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .p_6()
            .gap_5()
            .child(div().flex_shrink_0().child(page_header(
                "Capture Streams",
                "Launch a Chrome/Chromium window and sniff live playlist requests (.m3u, .m3u8, .mpd).",
                None,
                cx,
            )))
            .child(div().flex_shrink_0().child(self.render_controls(cx)))
            .child(self.render_results(cx))
    }
}

/// Tracks an attached Netscape cookies file, its parsed cookie count, and
/// synchronization with global Settings defaults while preserving manual edits.
#[derive(Clone, Debug)]
struct CookiesFileSelection {
    path: Option<PathBuf>,
    status: Option<Result<usize, String>>,
    last_default: Option<PathBuf>,
}

impl CookiesFileSelection {
    fn from_default(default_path: Option<PathBuf>) -> Self {
        let status = default_path.as_deref().map(count_netscape_cookies_in_file);
        Self {
            path: default_path.clone(),
            status,
            last_default: default_path,
        }
    }

    fn set_path(&mut self, path: Option<PathBuf>) {
        self.status = path.as_deref().map(count_netscape_cookies_in_file);
        self.path = path;
    }

    fn sync_default(&mut self, current_default: Option<PathBuf>) -> bool {
        if self.last_default == current_default {
            return false;
        }
        if self.path == self.last_default || self.path.is_none() {
            self.set_path(current_default.clone());
        }
        self.last_default = current_default;
        true
    }
}

/// Render the attached cookies status chip (`Attached N cookies from ...` or
/// orange parse warning) paired with a dustbin clear button.
fn render_cookies_badge(
    selection: &CookiesFileSelection,
    clear_btn_id: impl Into<SharedString>,
    disabled: bool,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Option<AnyElement> {
    let path = selection.path.as_ref()?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());
    let tag = match &selection.status {
        Some(Ok(count)) => {
            let noun = if *count == 1 { "cookie" } else { "cookies" };
            Tag::primary()
                .small()
                .child(format!("Attached {count} {noun} from {file_name}"))
        }
        Some(Err(_)) => Tag::warning()
            .small()
            .child(format!("Could not parse cookies from {file_name}")),
        None => Tag::primary()
            .small()
            .child(format!("Attached cookies from {file_name}")),
    };
    let clear_id: SharedString = clear_btn_id.into();
    Some(
        h_flex()
            .gap_1p5()
            .items_center()
            .child(tag)
            .child(
                Button::new(clear_id)
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(LucideIcon::Trash))
                    .accessibility_label("Remove attached cookies")
                    .disabled(disabled)
                    .on_click(on_clear),
            )
            .into_any_element(),
    )
}

/// Secondary outline `Load Cookies` button for selecting a Netscape cookies file.
fn load_cookies_button(
    id: impl Into<SharedString>,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let id: SharedString = id.into();
    Button::new(id)
        .outline()
        .icon(Icon::new(LucideIcon::Cookie))
        .label("Load Cookies")
        .accessibility_label("Attach Netscape cookies file")
        .disabled(disabled)
        .on_click(on_click)
}

/// Open a file picker for Netscape `cookies.txt` and apply the chosen path to `V`.
fn browse_cookies_file_into<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    apply: impl FnOnce(&mut V, PathBuf, &mut Context<V>) + 'static,
) {
    let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Select Netscape cookies.txt".into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = rx.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = this.update_in(cx, |view, _, cx| {
            apply(view, path, cx);
            cx.notify();
        });
    })
    .detach();
}
