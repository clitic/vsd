mod client;
mod form;
mod results;

use std::{path::PathBuf, sync::Arc};

use gpui_kit::{
    AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement, Render, Styled, Window,
    component::{
        input::{InputEvent, InputState, TextareaState},
        scroll::ScrollableElement as _,
        v_flex,
    },
};
use vsd::tokio::sync::oneshot;

use self::client::{LicenseRequest, LicenseResponse, request_license_keys};
use crate::{
    downloads::DownloadManager,
    drm::DrmSystem,
    i18n::{self, Language, lang},
    settings::{SettingsGlobal, format_headers_lines, parse_headers_lines},
    util::{non_empty_string, opt_path_string},
    widgets::{page_header, paste_clipboard_into_input, validated_global_proxy},
};

pub struct LicenseView {
    download_manager: Arc<DownloadManager>,

    input_source: Entity<InputState>,
    wv_url_input: Entity<InputState>,
    wv_device_input: Entity<InputState>,
    pr_url_input: Entity<InputState>,
    pr_device_input: Entity<InputState>,
    options_open: bool,
    last_lang: Language,
    headers_input: Entity<TextareaState>,
    headers_error: Option<String>,

    enable_widevine: bool,
    enable_playready: bool,

    requesting: bool,
    error_message: Option<String>,
    last_response: Option<LicenseResponse>,

    _subscriptions: Vec<gpui_kit::Subscription>,
}

impl LicenseView {
    pub fn new(
        download_manager: Arc<DownloadManager>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = &cx.global::<SettingsGlobal>().0;
        let l = settings.language;
        let wv_dev = opt_path_string(settings.widevine_device.as_deref());
        let pr_dev = opt_path_string(settings.playready_device.as_deref());
        let default_headers = format_headers_lines(&settings.headers);
        let headers_error = parse_headers_lines(&default_headers).err();

        let input_source = cx
            .new(|cx| InputState::new(window, cx).placeholder(i18n::license_source_placeholder(l)));
        let wv_url_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://license.example.com/widevine")
        });
        let wv_device_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(i18n::license_wv_device_placeholder(l))
                .default_value(wv_dev)
        });
        let pr_url_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://license.example.com/playready")
        });
        let pr_device_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(i18n::license_pr_device_placeholder(l))
                .default_value(pr_dev)
        });
        let headers_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder(i18n::headers_placeholder(l))
                .default_value(default_headers)
        });

        let sub_input = cx.subscribe_in(
            &input_source,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && !this.requesting {
                    this.submit_license_request(window, cx);
                }
            },
        );
        let sub_headers = cx.subscribe_in(
            &headers_input,
            window,
            |this, input, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.headers_error = parse_headers_lines(&input.read(cx).value()).err();
                    cx.notify();
                }
            },
        );

        let sub_settings = cx.observe_global_in::<SettingsGlobal>(window, |this, window, cx| {
            let current_lang = cx.global::<SettingsGlobal>().0.language;
            if this.last_lang != current_lang {
                this.last_lang = current_lang;
                this.input_source.update(cx, |s, cx| {
                    s.set_placeholder(i18n::license_source_placeholder(current_lang), window, cx);
                });
                this.wv_device_input.update(cx, |s, cx| {
                    s.set_placeholder(
                        i18n::license_wv_device_placeholder(current_lang),
                        window,
                        cx,
                    );
                });
                this.pr_device_input.update(cx, |s, cx| {
                    s.set_placeholder(
                        i18n::license_pr_device_placeholder(current_lang),
                        window,
                        cx,
                    );
                });
                this.headers_input.update(cx, |s, cx| {
                    s.set_placeholder(i18n::headers_placeholder(current_lang), window, cx);
                });
                cx.notify();
            }
        });

        Self {
            download_manager,
            input_source,
            wv_url_input,
            wv_device_input,
            pr_url_input,
            pr_device_input,
            options_open: false,
            last_lang: l,
            headers_input,
            headers_error,
            enable_widevine: true,
            enable_playready: false,
            requesting: false,
            error_message: None,
            last_response: None,
            _subscriptions: vec![sub_input, sub_headers, sub_settings],
        }
    }

    /// Populate a specific Base64 PSSH box forwarded from `SaveView`, enable
    /// the matching Widevine or PlayReady key system, and immediately request
    /// keys if credentials for that system are already configured.
    pub fn apply_pssh_payload(
        &mut self,
        pssh_base64: String,
        system: DrmSystem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input_source
            .update(cx, |s, cx| s.set_value(pssh_base64, window, cx));
        match system {
            DrmSystem::Widevine => {
                self.enable_widevine = true;
                self.enable_playready = false;
            }
            DrmSystem::PlayReady => {
                self.enable_widevine = false;
                self.enable_playready = true;
            }
            _ => {
                self.enable_widevine = true;
                self.enable_playready = true;
            }
        }
        self.error_message = None;
        self.last_response = None;
        cx.notify();

        let ready_to_request = match system {
            DrmSystem::Widevine => {
                !self.wv_url_input.read(cx).value().trim().is_empty()
                    && !self.wv_device_input.read(cx).value().trim().is_empty()
            }
            DrmSystem::PlayReady => {
                !self.pr_url_input.read(cx).value().trim().is_empty()
                    && !self.pr_device_input.read(cx).value().trim().is_empty()
            }
            _ => false,
        };

        if ready_to_request && !self.requesting {
            self.submit_license_request(window, cx);
        } else {
            self.input_source.focus_handle(cx).focus(window, cx);
        }
    }

    fn paste_into(
        &mut self,
        target: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paste_clipboard_into_input(target, window, cx) {
            self.error_message = None;
            cx.notify();
        }
    }

    fn submit_license_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.requesting {
            return;
        }

        let input_raw = self.input_source.read(cx).value().trim().to_string();
        if input_raw.is_empty() {
            self.error_message = Some(i18n::license_err_empty_input(lang(cx)).to_string());
            cx.notify();
            return;
        }

        let headers = match parse_headers_lines(&self.headers_input.read(cx).value()) {
            Ok(parsed) => {
                self.headers_error = None;
                parsed
            }
            Err(err) => {
                self.headers_error = Some(err);
                self.options_open = true;
                self.headers_input.focus_handle(cx).focus(window, cx);
                cx.notify();
                return;
            }
        };

        let proxy = match validated_global_proxy(cx) {
            Ok(p) => p,
            Err(e) => {
                self.error_message = Some(e);
                cx.notify();
                return;
            }
        };
        let cookies_file = cx
            .global::<SettingsGlobal>()
            .0
            .cookies_path
            .clone()
            .filter(|p| !p.as_os_str().is_empty());

        let req = LicenseRequest {
            input: input_raw,
            headers,
            cookies_file,
            proxy,
            widevine_device: non_empty_string(&self.wv_device_input.read(cx).value())
                .map(PathBuf::from),
            widevine_url: non_empty_string(&self.wv_url_input.read(cx).value()),
            skip_widevine: !self.enable_widevine,
            playready_device: non_empty_string(&self.pr_device_input.read(cx).value())
                .map(PathBuf::from),
            playready_url: non_empty_string(&self.pr_url_input.read(cx).value()),
            skip_playready: !self.enable_playready,
        };

        self.requesting = true;
        self.error_message = None;
        cx.notify();

        let runtime = self.download_manager.runtime().clone();
        let (tx, rx) = oneshot::channel();
        runtime.spawn(async move {
            let res = request_license_keys(req).await;
            let _ = tx.send(res);
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(res) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |this, _window, cx| {
                this.requesting = false;
                match res {
                    Ok(resp) => {
                        this.last_response = Some(resp);
                    }
                    Err(e) => {
                        this.error_message = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for LicenseView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = v_flex()
            .id("license-view-scroll")
            .size_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p_6()
            .gap_5()
            .child(page_header(
                i18n::license_title(lang(cx)),
                i18n::license_subtitle(lang(cx)),
                None,
                cx,
            ))
            .child(self.render_form(window, cx))
            .child(self.render_results(cx));

        v_flex().size_full().flex_1().min_h_0().child(content)
    }
}
