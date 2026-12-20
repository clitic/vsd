mod browser;
mod cookies;
mod results;

use std::{path::PathBuf, sync::Arc};

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement, Render,
    Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        Icon, Sizable as _, Size,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use vsd::tokio::{runtime::Runtime, sync::mpsc};

use self::{
    browser::{
        CaptureEvent, CaptureOptions, CaptureSessionHandle, CapturedRequest,
        DEFAULT_CAPTURE_EXTENSIONS, start_capture_session, upsert_captured_request,
    },
    cookies::{CookiesFileSelection, load_cookies_button, render_cookies_badge},
};
use crate::{
    core::{
        settings::{SettingsGlobal, active_language},
        util::non_empty_str,
    },
    i18n,
    ui::widgets::{input_paste_button, page_header, paste_clipboard_into_input, pick_path},
};

/// Event emitted when `CaptureView` forwards a captured request to `SaveView`.
#[derive(Debug, Clone)]
pub struct CaptureToSaveEvent {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub cookies_netscape: Option<String>,
    pub cookies_file: Option<PathBuf>,
}

pub struct CaptureView {
    runtime: Arc<Runtime>,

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
    pub fn new(runtime: Arc<Runtime>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let default_cookies = cx.global::<SettingsGlobal>().0.cookies_path.clone();

        let url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(i18n::capture::url_placeholder(active_language(cx)))
        });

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
            let current_default = cx.global::<SettingsGlobal>().0.cookies_path.clone();
            if this.cookies.sync_default(current_default) {
                cx.notify();
            }
        });

        let cookies = CookiesFileSelection::from_default(default_cookies);

        Self {
            runtime,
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
        let entity = cx.entity().downgrade();
        pick_path(
            i18n::common::pick_cookies_prompt(active_language(cx)),
            false,
            window,
            cx,
            move |path, _, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.cookies.set_path(Some(path));
                    cx.notify();
                });
            },
        );
    }

    fn start_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.capturing {
            return;
        }

        let url = self.url_input.read(cx).value().trim().to_string();
        if url.is_empty() {
            self.status_error = Some(i18n::capture::err_empty_url(active_language(cx)).to_string());
            cx.notify();
            return;
        }
        if let Err(e) = vsd::reqwest::Url::parse(&url) {
            self.status_error = Some(format!("Invalid webpage URL: {e}"));
            cx.notify();
            return;
        }

        let global_proxy =
            non_empty_str(cx.global::<SettingsGlobal>().0.proxy.as_deref()).map(ToOwned::to_owned);

        let opts = CaptureOptions {
            url,
            cookies_file: self.cookies.valid_path(),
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
        let handle = start_capture_session(&self.runtime, opts, tx);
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
        let l = active_language(cx);
        let paste_btn = input_paste_button(
            "paste-capture-url-btn",
            self.capturing,
            cx,
            cx.listener(|this, _, window, cx| {
                this.paste_url_from_clipboard(window, cx);
            }),
        );

        let cookies_badge = render_cookies_badge(
            &self.cookies,
            "cap-clear-cookies",
            self.capturing,
            cx,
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
                                cx,
                                cx.listener(|this, _, window, cx| {
                                    this.browse_cookies_file(window, cx);
                                }),
                            ))
                            .child(if self.capturing {
                                Button::new("stop-capture-btn")
                                    .danger()
                                    .icon(Icon::new(LucideIcon::Close))
                                    .label(i18n::capture::stop(l))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.stop_capture(cx);
                                    }))
                            } else {
                                Button::new("start-capture-btn")
                                    .primary()
                                    .icon(Icon::new(LucideIcon::Radar))
                                    .label(i18n::capture::start(l))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.start_capture(window, cx);
                                    }))
                            }),
                    )
                    .when_some(cookies_badge, |el, badge| el.child(badge))
                    .when_some(self.status_error.as_ref(), |el, err| {
                        el.child(
                            Alert::error("capture-error-alert", err.clone()).with_size(Size::Small),
                        )
                    }),
            )
            .into_any_element()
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
