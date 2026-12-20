mod client;
mod form;
mod results;

use std::{path::PathBuf, sync::Arc};

use gpui_kit::{
    AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement, Render, Styled, Window,
    component::{scroll::ScrollableElement as _, v_flex},
};

use self::client::{LicenseRequest, LicenseResponse, request_license_keys};
use crate::{
    downloads::DownloadManager,
    drm::DrmSystem,
    settings::{SettingsGlobal, format_headers_lines, parse_headers_lines},
    widgets::{page_header, paste_clipboard_into_input, validated_global_proxy},
};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use vsd::tokio::sync::oneshot;

pub struct LicenseView {
    download_manager: Arc<DownloadManager>,

    input_source: Entity<InputState>,
    wv_url_input: Entity<InputState>,
    wv_device_input: Entity<InputState>,
    pr_url_input: Entity<InputState>,
    pr_device_input: Entity<InputState>,
    options_open: bool,
    headers_input: Entity<TextareaState>,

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
        let settings = cx.global::<SettingsGlobal>().0.clone();

        let input_source = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://example.com/manifest.mpd, ./init.mp4, or Base64 PSSH")
        });
        let wv_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://license.example.com/widevine")
                .default_value(settings.widevine_url.clone().unwrap_or_default())
        });
        let wv_device_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Path to .wvd file")
                .default_value(
                    settings
                        .widevine_device
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                )
        });
        let pr_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://license.example.com/playready")
                .default_value(settings.playready_url.clone().unwrap_or_default())
        });
        let pr_device_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Path to .prd file")
                .default_value(
                    settings
                        .playready_device
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                )
        });
        let headers_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder("Key: Value (one per line)")
                .default_value(format_headers_lines(&settings.defaults.headers))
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
            |_this, _, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        );

        Self {
            download_manager,
            input_source,
            wv_url_input,
            wv_device_input,
            pr_url_input,
            pr_device_input,
            options_open: false,
            headers_input,
            enable_widevine: true,
            enable_playready: false,
            requesting: false,
            error_message: None,
            last_response: None,
            _subscriptions: vec![sub_input, sub_headers],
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

    fn browse_path_into(
        target: Entity<InputState>,
        prompt: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = target.update_in(cx, |s, window, cx| {
                s.set_value(path.display().to_string(), window, cx);
            });
        })
        .detach();
    }

    fn submit_license_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.requesting {
            return;
        }

        let input_raw = self.input_source.read(cx).value().trim().to_string();
        if input_raw.is_empty() {
            self.error_message =
                Some("Provide a playlist URL, local init.mp4 path, or Base64 PSSH.".to_string());
            cx.notify();
            return;
        }

        let Ok(headers) = parse_headers_lines(&self.headers_input.read(cx).value()) else {
            self.options_open = true;
            self.headers_input.focus_handle(cx).focus(window, cx);
            cx.notify();
            return;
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
            .defaults
            .cookies_file
            .clone()
            .filter(|p| !p.as_os_str().is_empty());

        let wv_url = self.wv_url_input.read(cx).value().trim().to_string();
        let wv_dev = self.wv_device_input.read(cx).value().trim().to_string();
        let pr_url = self.pr_url_input.read(cx).value().trim().to_string();
        let pr_dev = self.pr_device_input.read(cx).value().trim().to_string();

        let req = LicenseRequest {
            input: input_raw,
            headers,
            cookies_file,
            proxy,
            widevine_device: if wv_dev.is_empty() {
                None
            } else {
                Some(PathBuf::from(wv_dev))
            },
            widevine_url: if wv_url.is_empty() {
                None
            } else {
                Some(wv_url)
            },
            skip_widevine: !self.enable_widevine,
            playready_device: if pr_dev.is_empty() {
                None
            } else {
                Some(PathBuf::from(pr_dev))
            },
            playready_url: if pr_url.is_empty() {
                None
            } else {
                Some(pr_url)
            },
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
                "License & Keys",
                "Request Widevine and PlayReady decryption keys from playlists, init segments, or Base64 PSSH.",
                None,
                cx,
            ))
            .child(self.render_form(window, cx))
            .child(self.render_results(cx));

        v_flex().size_full().flex_1().min_h_0().child(content)
    }
}
