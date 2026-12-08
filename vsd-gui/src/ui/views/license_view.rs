use std::{collections::HashMap, path::PathBuf, sync::Arc};

use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState, TextareaState},
        notification::Notification,
        scroll::ScrollableElement as _,
        switch::Switch,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use crate::{
    logic::{
        downloader::DownloadManager,
        drm::{DrmSystem, LicenseRequest, LicenseResponse, format_keys_str, request_license_keys},
        settings::{format_headers_lines, parse_headers_lines},
    },
    ui::{
        SettingsGlobal,
        motion::card_enter,
        views::{field_label, input_paste_button, page_header, paste_clipboard_into_input},
    },
};

pub struct LicenseView {
    download_manager: Arc<DownloadManager>,

    input_source: Entity<InputState>,
    wv_url_input: Entity<InputState>,
    wv_device_input: Entity<InputState>,
    pr_url_input: Entity<InputState>,
    pr_device_input: Entity<InputState>,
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

        let sub_input = cx.subscribe_in(&input_source, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && !this.requesting {
                this.submit_license_request(window, cx);
            }
        });

        Self {
            download_manager,
            input_source,
            wv_url_input,
            wv_device_input,
            pr_url_input,
            pr_device_input,
            headers_input,
            enable_widevine: true,
            enable_playready: false,
            requesting: false,
            error_message: None,
            last_response: None,
            _subscriptions: vec![sub_input],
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

        let headers = match parse_headers_lines(&self.headers_input.read(cx).value()) {
            Ok(h) => h,
            Err(e) => {
                self.error_message = Some(e);
                cx.notify();
                return;
            }
        };

        let proxy = match super::validated_global_proxy(cx) {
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
            cookies_netscape: None,
            cookies_file,
            proxy,
            widevine_device: if wv_dev.is_empty() {
                None
            } else {
                Some(PathBuf::from(wv_dev))
            },
            widevine_url: if wv_url.is_empty() { None } else { Some(wv_url) },
            skip_widevine: !self.enable_widevine,
            playready_device: if pr_dev.is_empty() {
                None
            } else {
                Some(PathBuf::from(pr_dev))
            },
            playready_url: if pr_url.is_empty() { None } else { Some(pr_url) },
            skip_playready: !self.enable_playready,
            known_pssh_base64: Vec::new(),
        };

        self.requesting = true;
        self.error_message = None;
        cx.notify();

        let runtime = self.download_manager.runtime().clone();
        let (tx, rx) = async_channel::bounded(1);
        runtime.spawn(async move {
            let res = request_license_keys(req).await;
            let _ = tx.send(res).await;
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(res) = rx.recv().await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.requesting = false;
                match res {
                    Ok(resp) => {
                        let key_count = resp.keys.len();
                        this.last_response = Some(resp);
                        window.push_notification(
                            Notification::success(format!("Extracted {key_count} content key(s).")),
                            cx,
                        );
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

    fn render_form(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let input_source = self.input_source.clone();
        let wv_dev = self.wv_device_input.clone();
        let pr_dev = self.pr_device_input.clone();

        let (source_paste_btn, wv_paste_btn, pr_paste_btn) = {
            let make_paste_btn = |id: &'static str, target: Entity<InputState>| {
                input_paste_button(
                    id,
                    false,
                    cx.listener(move |this, _, window, cx| {
                        this.paste_into(&target, window, cx);
                    }),
                )
            };
            (
                make_paste_btn("paste-license-source-btn", self.input_source.clone()),
                make_paste_btn("paste-license-wv-url-btn", self.wv_url_input.clone()),
                make_paste_btn("paste-license-pr-url-btn", self.pr_url_input.clone()),
            )
        };

        GroupBox::new()
            .fill()
            .child(
                v_flex()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.input_source)
                                        .suffix(source_paste_btn),
                                ),
                            )
                            .child(
                                Button::new("lic-browse-input")
                                    .outline()
                                    .icon(Icon::new(LucideIcon::FolderOpen))
                                    .label("Browse\u{2026}")
                                    .on_click(cx.listener(move |_, _, window, cx| {
                                        LicenseView::browse_path_into(
                                            input_source.clone(),
                                            "Select init.mp4 or playlist file",
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_4()
                            .items_start()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2()
                                    .p_3()
                                    .rounded(cx.theme().radius)
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(div().text_sm().font_semibold().child("Widevine"))
                                            .child(
                                                Switch::new("lic-enable-wv")
                                                    .checked(self.enable_widevine)
                                                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                                                        this.enable_widevine = *v;
                                                        cx.notify();
                                                    })),
                                            ),
                                    )
                                    .child(field_label("Widevine License URL", cx))
                                    .child(
                                        Input::new(&self.wv_url_input)
                                            .small()
                                            .suffix(wv_paste_btn),
                                    )
                                    .child(field_label("Widevine Device (.wvd)", cx))
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(
                                                div().flex_1().child(
                                                    Input::new(&self.wv_device_input)
                                                        .cleanable(true)
                                                        .small(),
                                                ),
                                            )
                                            .child(
                                                Button::new("lic-browse-wvd")
                                                    .outline()
                                                    .small()
                                                    .label("Browse\u{2026}")
                                                    .on_click(cx.listener(move |_, _, window, cx| {
                                                        LicenseView::browse_path_into(
                                                            wv_dev.clone(),
                                                            "Select Widevine .wvd device",
                                                            window,
                                                            cx,
                                                        );
                                                    })),
                                            ),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2()
                                    .p_3()
                                    .rounded(cx.theme().radius)
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(div().text_sm().font_semibold().child("PlayReady"))
                                            .child(
                                                Switch::new("lic-enable-pr")
                                                    .checked(self.enable_playready)
                                                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                                                        this.enable_playready = *v;
                                                        cx.notify();
                                                    })),
                                            ),
                                    )
                                    .child(field_label("PlayReady License URL", cx))
                                    .child(
                                        Input::new(&self.pr_url_input)
                                            .small()
                                            .suffix(pr_paste_btn),
                                    )
                                    .child(field_label("PlayReady Device (.prd)", cx))
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(
                                                div().flex_1().child(
                                                    Input::new(&self.pr_device_input)
                                                        .cleanable(true)
                                                        .small(),
                                                ),
                                            )
                                            .child(
                                                Button::new("lic-browse-prd")
                                                    .outline()
                                                    .small()
                                                    .label("Browse\u{2026}")
                                                    .on_click(cx.listener(move |_, _, window, cx| {
                                                        LicenseView::browse_path_into(
                                                            pr_dev.clone(),
                                                            "Select PlayReady .prd device",
                                                            window,
                                                            cx,
                                                        );
                                                    })),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1()
                            .child(field_label("HTTP Headers", cx))
                            .child(super::headers_textarea(
                                &self.headers_input,
                                false,
                                window,
                                cx,
                            )),
                    )
                    .when_some(self.error_message.as_ref(), |el, err| {
                        el.child(
                            Alert::error("lic-error-alert", err.clone())
                                .with_size(gpui_kit::component::Size::Small),
                        )
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .child(
                                Button::new("lic-submit-btn")
                                    .primary()
                                    .icon(Icon::new(LucideIcon::KeyRound))
                                    .label(if self.requesting {
                                        "Requesting Keys..."
                                    } else {
                                        "Request License Keys"
                                    })
                                    .loading(self.requesting)
                                    .disabled(self.requesting)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_license_request(window, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(resp) = &self.last_response else {
            return div().into_any_element();
        };

        let mut map = HashMap::new();
        for entry in &resp.keys {
            map.insert(entry.kid.clone(), entry.key.clone());
        }
        let all_keys_text = format_keys_str(&map);

        let key_rows: Vec<AnyElement> = resp
            .keys
            .iter()
            .enumerate()
            .map(|(ix, k)| {
                render_response_entry_row(
                    SharedString::from(format!("copy-key-{ix}")),
                    k.system.label(),
                    format!("{}:{}", k.kid, k.key),
                    "Copy KID:KEY",
                    "Copied key pair.",
                    true,
                    cx,
                )
            })
            .collect();

        let pssh_rows: Vec<AnyElement> = resp
            .pssh_boxes
            .iter()
            .enumerate()
            .map(|(ix, (sys, b64))| {
                render_response_entry_row(
                    SharedString::from(format!("copy-pssh-{ix}")),
                    sys.label(),
                    b64.clone(),
                    "Copy PSSH",
                    "Copied PSSH to clipboard.",
                    false,
                    cx,
                )
            })
            .collect();

        let copy_all = all_keys_text.clone();

        let box_el = GroupBox::new()
            .fill()
            .title("License Response")
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(cx.theme().foreground)
                                    .child("Decryption Keys"),
                            )
                            .when(!key_rows.is_empty(), |el| {
                                el.child(
                                    div().flex_shrink_0().child(
                                        Button::new("lic-copy-all")
                                            .primary()
                                            .small()
                                            .icon(Icon::new(LucideIcon::Copy))
                                            .label("Copy All Keys")
                                            .on_click(move |_, window, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    copy_all.clone(),
                                                ));
                                                window.push_notification(
                                                    Notification::success(
                                                        "Copied all KID:KEY pairs.",
                                                    ),
                                                    cx,
                                                );
                                            }),
                                    ),
                                )
                            }),
                    )
                    .when(key_rows.is_empty(), |el| {
                        el.child(
                            v_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("No content decryption keys were returned."),
                                )
                                .when(!resp.warnings.is_empty(), |el| {
                                    el.child(
                                        Alert::warning("lic-warn-alert", resp.warnings.join("\n"))
                                            .with_size(gpui_kit::component::Size::Small),
                                    )
                                }),
                        )
                    })
                    .when(!key_rows.is_empty(), |el| {
                        el.child(v_flex().w_full().min_w_0().gap_2().children(key_rows))
                    })
                    .when(!pssh_rows.is_empty(), |el| {
                        el.child(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap_2()
                                .pt_2()
                                .border_t_1()
                                .border_color(cx.theme().border)
                                .child(
                                    div()
                                        .text_sm()
                                        .font_medium()
                                        .text_color(cx.theme().foreground)
                                        .child("Raw PSSH Boxes"),
                                )
                                .child(v_flex().w_full().min_w_0().gap_2().children(pssh_rows)),
                        )
                    }),
            );

        card_enter(box_el, "lic-results-card", cx)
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

/// Shared monospace key / PSSH row with secondary system tag, truncated value, and copy action.
fn render_response_entry_row(
    btn_id: SharedString,
    system_label: &'static str,
    value: String,
    copy_label: &'static str,
    copy_toast: &'static str,
    primary_text: bool,
    cx: &App,
) -> AnyElement {
    let copy_value = value.clone();
    let text_el = div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .font_family(cx.theme().mono_font_family.clone())
        .map(|el| if primary_text { el.text_sm() } else { el.text_xs() })
        .text_color(if primary_text {
            cx.theme().foreground
        } else {
            cx.theme().muted_foreground
        })
        .child(value);

    h_flex()
        .w_full()
        .min_w_0()
        .gap_2()
        .items_center()
        .justify_between()
        .px_3()
        .py_2()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex_shrink_0()
                        .child(Tag::secondary().small().child(system_label)),
                )
                .child(text_el),
        )
        .child(
            div().flex_shrink_0().child(
                Button::new(btn_id)
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(LucideIcon::Copy))
                    .accessibility_label(copy_label)
                    .on_click(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_value.clone()));
                        window.push_notification(Notification::info(copy_toast), cx);
                    }),
            ),
        )
        .into_any_element()
}
