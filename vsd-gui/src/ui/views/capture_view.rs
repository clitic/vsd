use std::sync::Arc;

use gpui_kit::{
    AnyElement, AppContext as _, ClipboardItem, Context, Entity, EventEmitter,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, WindowExt as _,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        scroll::ScrollableElement as _,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    relative,
};

use crate::{
    logic::{
        capture::{
            CaptureEvent, CaptureOptions, CaptureSessionHandle, CapturedRequest,
            DEFAULT_CAPTURE_EXTENSIONS, starts_capture_session, upsert_captured_request,
        },
        downloader::DownloadManager,
    },
    ui::{
        SettingsGlobal,
        motion::card_enter,
        views::{
            CaptureToSaveEvent, CookiesFileSelection, browse_cookies_file_into, input_paste_button,
            load_cookies_button, page_header, paste_clipboard_into_input, render_cookies_badge,
        },
    },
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

        let url_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://example.com/watch")
        });

        let sub_url = cx.subscribe_in(&url_input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && !this.capturing {
                this.start_capture(window, cx);
            }
        });
        let sub_settings = cx.observe_global::<SettingsGlobal>(|this, cx| {
            let current_default = cx.global::<SettingsGlobal>().0.defaults.cookies_file.clone();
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

        let (tx, rx) = async_channel::unbounded();
        let handle = starts_capture_session(self.download_manager.runtime(), opts, tx);
        self.active_session = Some(handle);
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            while let Ok(ev) = rx.recv().await {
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

    fn render_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let cookies_file_fwd = self.cookies.path.clone();

        let cards: Vec<AnyElement> = self
            .captured_requests
            .iter()
            .rev()
            .map(|req| {
                let id = req.id;
                let url_display = req.url.clone();
                let url_href = req.url.clone();
                let curl_copy = req.curl_command.clone();
                let fwd_url = req.url.clone();
                let fwd_headers = req.headers.clone();
                let fwd_cookies = req.captured_cookies_netscape.clone();
                let fwd_cookies_file = cookies_file_fwd.clone();

                let card = v_flex()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().group_box)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(Tag::secondary().small().child(req.method.clone()))
                                    .child(Tag::secondary().small().child(req.resource_type.clone()))
                                    .child(
                                        Tag::secondary()
                                            .small()
                                            .child(format!("{} header(s)", req.headers.len())),
                                    )
                                    .when(req.post_data.is_some(), |el| {
                                        el.child(Tag::secondary().small().child("POST Body"))
                                    })
                                    .when(req.cookie_count > 0, |el| {
                                        el.child(
                                            Tag::secondary()
                                                .small()
                                                .child(format!("{} cookie(s)", req.cookie_count)),
                                        )
                                    }),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        Button::new(SharedString::from(format!("cap-copy-curl-{id}")))
                                            .ghost()
                                            .small()
                                            .icon(Icon::new(LucideIcon::Copy))
                                            .tooltip("Copy request as cURL command")
                                            .accessibility_label("Copy request as cURL command")
                                            .on_click(move |_, window, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(curl_copy.clone()));
                                                window.push_notification(
                                                    Notification::success("Copied request as cURL command."),
                                                    cx,
                                                );
                                            }),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!("cap-dl-{id}")))
                                            .primary()
                                            .small()
                                            .icon(Icon::new(LucideIcon::Download))
                                            .label("Download")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.stop_capture(cx);
                                                cx.emit(CaptureToSaveEvent {
                                                    url: fwd_url.clone(),
                                                    headers: fwd_headers.clone(),
                                                    cookies_netscape: if fwd_cookies.is_empty() {
                                                        None
                                                    } else {
                                                        Some(fwd_cookies.clone())
                                                    },
                                                    cookies_file: fwd_cookies_file.clone(),
                                                });
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("cap-link-{id}")))
                            .w_full()
                            .min_w_0()
                            .text_sm()
                            .text_color(cx.theme().foreground)
                            .cursor_pointer()
                            .hover(|s| s.text_color(cx.theme().link))
                            .on_click(move |_, _, cx| {
                                cx.open_url(&url_href);
                            })
                            .child(url_display),
                    );

                card_enter(card, SharedString::from(format!("cap-card-{id}")), cx)
            })
            .collect();

        let clear_btn = if self.captured_requests.is_empty() {
            None
        } else {
            Some(
                Button::new("clear-captured-btn")
                    .ghost()
                    .small()
                    .icon(Icon::new(LucideIcon::Trash))
                    .label("Clear Captured")
                    .accessibility_label("Remove all captured links from this list")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.captured_requests.clear();
                        cx.notify();
                    }))
                    .into_any_element(),
            )
        };

        let has_cards = !cards.is_empty();

        let list_area = v_flex()
            .id("capture-results-list-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .px_6()
            .pb_6()
            .overflow_y_scrollbar()
            .gap_3()
            .when(!has_cards, |el| {
                el.child(
                    div()
                        .w_full()
                        .px_4()
                        .py_6()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().group_box)
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("No playlist requests captured yet. Start Capture and play the video in Chromium."),
                )
            })
            .children(cards);

        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .px_6()
                    .min_h_6()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_base()
                            .line_height(relative(1.25))
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("Captured Playlist Links ({})", self.captured_requests.len())),
                    )
                    .when_some(clear_btn, |el, btn| el.child(btn)),
            )
            .child(list_area)
            .into_any_element()
    }
}

impl Render for CaptureView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .flex_1()
            .min_h_0()
            .pt_6()
            .gap_5()
            .child(
                v_flex()
                    .px_6()
                    .gap_5()
                    .child(page_header(
                        "Capture Network Streams",
                        "Capture .m3u, .m3u8, and .mpd playlist requests with headers and cookies in Chromium.",
                        None,
                        cx,
                    ))
                    .child(self.render_controls(cx)),
            )
            .child(self.render_results(cx))
    }
}
