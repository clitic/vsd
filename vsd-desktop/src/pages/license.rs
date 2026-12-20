use std::{
    collections::HashSet,
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
};

use base64::Engine;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _,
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
use vsd::{
    PlaylistDownloader,
    reqwest::{Client, Url, header::CONTENT_TYPE},
    tokio::{fs, runtime::Runtime, sync::oneshot, task},
    vsd_mp4::pssh::{PsshBox, SystemId},
};

use crate::{
    core::{
        drm::{DrmSystem, format_key_pairs},
        http::{build_http_client, format_headers_lines, parse_headers_lines},
        non_empty_path, non_empty_str, non_empty_string, opt_path_string,
        settings::{SettingsGlobal, active_language},
    },
    i18n::{self, Language},
    ui::{
        bordered_list, card_enter, card_title, col, collapsible_section, copy_button, ellipsis_div,
        error_alert, headers_field, input_paste_button, labeled_field, new_input, page_header,
        paste_clipboard_into_input, pick_into_input, row, warn_alert,
    },
};

const PLAYREADY_SYSTEM_ID_HEX: &str = "9a04f07998404286ab92e65be0885f95";
const WIDEVINE_SYSTEM_ID_HEX: &str = "edef8ba979d64acea3c827dcd51d21ed";

pub struct LicenseView {
    runtime: Arc<Runtime>,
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
    _subscriptions: Vec<Subscription>,
}

impl LicenseView {
    pub fn new(runtime: Arc<Runtime>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (l, wv_dev, pr_dev, default_headers) = {
            let s = &cx.global::<SettingsGlobal>().0;
            (
                s.language,
                opt_path_string(s.widevine_device.as_deref()),
                opt_path_string(s.playready_device.as_deref()),
                format_headers_lines(&s.headers),
            )
        };
        let headers_error = parse_headers_lines(&default_headers).err();

        let input_source = new_input(window, cx, i18n::license::source_placeholder(l), None);
        let wv_url_input = new_input(window, cx, "https://license.example.com/widevine", None);
        let wv_device_input = new_input(
            window,
            cx,
            i18n::license::wv_device_placeholder(l),
            Some(wv_dev),
        );
        let pr_url_input = new_input(window, cx, "https://license.example.com/playready", None);
        let pr_device_input = new_input(
            window,
            cx,
            i18n::license::pr_device_placeholder(l),
            Some(pr_dev),
        );
        let headers_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder(i18n::common::headers_placeholder(l))
                .default_value(default_headers)
        });

        let sub_input =
            cx.subscribe_in(&input_source, window, |this, _, ev: &InputEvent, w, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) && !this.requesting {
                    this.submit_license_request(w, cx);
                }
            });
        let sub_headers = cx.subscribe_in(
            &headers_input,
            window,
            |this, inp, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.headers_error = parse_headers_lines(&inp.read(cx).value()).err();
                    cx.notify();
                }
            },
        );
        let sub_settings = cx.observe_global_in::<SettingsGlobal>(window, |this, w, cx| {
            let l = cx.global::<SettingsGlobal>().0.language;
            if this.last_lang == l {
                return;
            }
            this.last_lang = l;
            for (inp, ph) in [
                (&this.input_source, i18n::license::source_placeholder(l)),
                (
                    &this.wv_device_input,
                    i18n::license::wv_device_placeholder(l),
                ),
                (
                    &this.pr_device_input,
                    i18n::license::pr_device_placeholder(l),
                ),
            ] {
                inp.update(cx, |s, cx| s.set_placeholder(ph, w, cx));
            }
            this.headers_input.update(cx, |s, cx| {
                s.set_placeholder(i18n::common::headers_placeholder(l), w, cx)
            });
            cx.notify();
        });

        Self {
            runtime,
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

    pub fn apply_pssh_payload(
        &mut self,
        pssh: String,
        system: DrmSystem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input_source
            .update(cx, |s, cx| s.set_value(pssh, window, cx));
        self.enable_widevine = system != DrmSystem::PlayReady;
        self.enable_playready = system != DrmSystem::Widevine;
        self.error_message = None;
        self.last_response = None;
        cx.notify();

        let ready = match system {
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
        if ready && !self.requesting {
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
        let input = self.input_source.read(cx).value().trim().to_string();
        if input.is_empty() {
            self.error_message =
                Some(i18n::license::err_empty_input(active_language(cx)).to_string());
            return cx.notify();
        }
        let headers = match parse_headers_lines(&self.headers_input.read(cx).value()) {
            Ok(h) => {
                self.headers_error = None;
                h
            }
            Err(err) => {
                self.headers_error = Some(err);
                self.options_open = true;
                self.headers_input.focus_handle(cx).focus(window, cx);
                return cx.notify();
            }
        };
        let proxy = match cx.global::<SettingsGlobal>().0.validated_proxy() {
            Ok(p) => p,
            Err(e) => {
                self.error_message = Some(e);
                return cx.notify();
            }
        };
        let req = LicenseRequest {
            input,
            headers,
            cookies_file: cx
                .global::<SettingsGlobal>()
                .0
                .cookies_path
                .clone()
                .filter(|p| !p.as_os_str().is_empty()),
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

        let (tx, rx) = oneshot::channel();
        self.runtime.spawn(async move {
            let _ = tx.send(request_license_keys(req).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(res) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |this, _, cx| {
                this.requesting = false;
                match res {
                    Ok(resp) => this.last_response = Some(resp),
                    Err(e) => this.error_message = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_provider_card(&self, system: DrmSystem, cx: &mut Context<Self>) -> AnyElement {
        let l = active_language(cx);
        let is_wv = system == DrmSystem::Widevine;
        let (
            card_id,
            title,
            switch_id,
            paste_id,
            browse_id,
            url_label,
            dev_label,
            prompt,
            enabled,
            url_inp,
            dev_inp,
        ) = if is_wv {
            (
                "lic-wv-card",
                "Widevine",
                "lic-enable-wv",
                "paste-license-wv-url-btn",
                "lic-browse-wvd",
                i18n::license::wv_url_label(l),
                i18n::license::wv_device_label(l),
                i18n::license::pick_wvd(l),
                self.enable_widevine,
                &self.wv_url_input,
                &self.wv_device_input,
            )
        } else {
            (
                "lic-pr-card",
                "PlayReady",
                "lic-enable-pr",
                "paste-license-pr-url-btn",
                "lic-browse-prd",
                i18n::license::pr_url_label(l),
                i18n::license::pr_device_label(l),
                i18n::license::pick_prd(l),
                self.enable_playready,
                &self.pr_url_input,
                &self.pr_device_input,
            )
        };
        let (url_t, dev_t) = (url_inp.clone(), dev_inp.clone());
        let paste_btn = input_paste_button(
            paste_id,
            !enabled,
            cx,
            cx.listener(move |this, _, w, cx| this.paste_into(&url_t, w, cx)),
        );

        GroupBox::new()
            .id(card_id)
            .fill()
            .child(
                col()
                    .gap_3()
                    .child(
                        row()
                            .justify_between()
                            .items_center()
                            .child(card_title(title, cx))
                            .child(
                                Switch::new(switch_id)
                                    .checked(enabled)
                                    .accessibility_label(i18n::license::enable_a11y(l, title))
                                    .on_change(cx.listener(move |this, v: &bool, _, cx| {
                                        if is_wv {
                                            this.enable_widevine = *v;
                                        } else {
                                            this.enable_playready = *v;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(labeled_field(
                        url_label,
                        Input::new(url_inp)
                            .small()
                            .disabled(!enabled)
                            .suffix(paste_btn),
                        cx,
                    ))
                    .child(labeled_field(
                        dev_label,
                        h_flex()
                            .gap_2()
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(dev_inp)
                                        .cleanable(enabled)
                                        .disabled(!enabled)
                                        .small(),
                                ),
                            )
                            .child(
                                Button::new(browse_id)
                                    .outline()
                                    .small()
                                    .label(i18n::common::browse(l))
                                    .disabled(!enabled)
                                    .on_click(cx.listener(move |_, _, w, cx| {
                                        pick_into_input(prompt, dev_t.clone(), w, cx)
                                    })),
                            ),
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_form(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let l = active_language(cx);
        let (src_pick, src_paste) = (self.input_source.clone(), self.input_source.clone());
        let paste_btn = input_paste_button(
            "paste-license-source-btn",
            false,
            cx,
            cx.listener(move |this, _, w, cx| this.paste_into(&src_paste, w, cx)),
        );
        let opts = col()
            .pt_3()
            .child(headers_field(
                &self.headers_input,
                "lic-headers-error",
                self.headers_error.clone(),
                window,
                cx,
            ))
            .into_any_element();
        let source_card =
            GroupBox::new().id("lic-source-card").fill().child(
                col()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.input_source).suffix(paste_btn)),
                            )
                            .child(
                                Button::new("lic-browse-input")
                                    .outline()
                                    .icon(Icon::new(LucideIcon::FolderOpen))
                                    .label(i18n::common::browse(l))
                                    .on_click(cx.listener(move |_, _, w, cx| {
                                        pick_into_input(
                                            i18n::license::pick_input(active_language(cx)),
                                            src_pick.clone(),
                                            w,
                                            cx,
                                        )
                                    })),
                            )
                            .child(
                                Button::new("lic-submit-btn")
                                    .primary()
                                    .icon(Icon::new(LucideIcon::KeyRound))
                                    .label(if self.requesting {
                                        i18n::license::requesting_keys(l)
                                    } else {
                                        i18n::license::request_keys(l)
                                    })
                                    .loading(self.requesting)
                                    .disabled(self.requesting || self.headers_error.is_some())
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.submit_license_request(w, cx)
                                    })),
                            ),
                    )
                    .when_some(self.error_message.as_ref(), |el, e| {
                        el.child(error_alert("lic-error-alert", e.clone()))
                    })
                    .child(collapsible_section(
                        i18n::common::extra_options(l),
                        "lic-options-toggle",
                        "lic-options-collapsible",
                        self.options_open,
                        cx.listener(|this, _, _, cx| {
                            this.options_open = !this.options_open;
                            cx.notify();
                        }),
                        opts,
                        cx,
                    )),
            );
        col()
            .gap_5()
            .child(source_card)
            .child(
                row()
                    .gap_5()
                    .items_start()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.render_provider_card(DrmSystem::Widevine, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.render_provider_card(DrmSystem::PlayReady, cx)),
                    ),
            )
            .into_any_element()
    }

    fn render_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(resp) = &self.last_response else {
            return div().into_any_element();
        };
        let l = active_language(cx);
        let all_keys = format_key_pairs(resp.keys.iter().map(|e| (e.kid.as_str(), e.key.as_str())));
        let key_rows: Vec<AnyElement> = resp
            .keys
            .iter()
            .enumerate()
            .map(|(ix, k)| {
                render_entry_row(
                    ix,
                    k.system.label(l),
                    format!("{}:{}", k.kid, k.key),
                    true,
                    cx,
                )
            })
            .collect();
        let pssh_rows: Vec<AnyElement> = resp
            .pssh_boxes
            .iter()
            .enumerate()
            .map(|(ix, (sys, b64))| render_entry_row(ix, sys.label(l), b64.clone(), false, cx))
            .collect();

        let box_el = GroupBox::new().id("lic-results-group").fill().child(
            col()
                .gap_3()
                .child(
                    row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .flex_wrap()
                        .child(card_title(i18n::license::response_title(l), cx))
                        .when(!key_rows.is_empty(), |el| {
                            el.child(
                                Button::new("lic-copy-all")
                                    .primary()
                                    .small()
                                    .icon(Icon::new(LucideIcon::Copy))
                                    .label(i18n::common::copy_all(l))
                                    .on_click(move |_, w, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            all_keys.clone(),
                                        ));
                                        w.push_notification(
                                            Notification::success(i18n::license::copied_all(
                                                active_language(cx),
                                            )),
                                            cx,
                                        );
                                    }),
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
                                    .child(i18n::license::no_keys(l)),
                            )
                            .when(!resp.warnings.is_empty(), |el| {
                                el.child(warn_alert("lic-warn-alert", resp.warnings.join("\n")))
                            }),
                    )
                })
                .when(!key_rows.is_empty(), |el| {
                    el.child(labeled_field(
                        i18n::license::keys_count(l, key_rows.len()),
                        bordered_list(key_rows, cx),
                        cx,
                    ))
                })
                .when(!pssh_rows.is_empty(), |el| {
                    el.child(labeled_field(
                        i18n::license::pssh_count(l, pssh_rows.len()),
                        bordered_list(pssh_rows, cx),
                        cx,
                    ))
                }),
        );
        card_enter(box_el, "lic-results-card", cx)
    }
}

fn render_entry_row(
    row_ix: usize,
    sys: &'static str,
    value: String,
    is_key: bool,
    cx: &App,
) -> AnyElement {
    let l = active_language(cx);
    let (prefix, a11y, notice): (&str, &str, fn(Language) -> &'static str) = if is_key {
        (
            "copy-key",
            i18n::license::copy_key_a11y(l),
            i18n::license::copied_key,
        )
    } else {
        (
            "copy-pssh",
            i18n::license::copy_pssh_a11y(l),
            i18n::license::copied_pssh,
        )
    };
    let hash = blake3::hash(value.as_bytes()).to_hex();
    let btn_id = SharedString::from(format!("{prefix}-{sys}-{}", &hash[..12]));
    row()
        .gap_2()
        .items_center()
        .justify_between()
        .px_3()
        .py_2()
        .when(row_ix > 0, |el| {
            el.border_t_1().border_color(cx.theme().border)
        })
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex_shrink_0()
                        .child(Tag::secondary().small().child(sys)),
                )
                .child(
                    ellipsis_div(value.clone())
                        .font_family(cx.theme().mono_font_family.clone())
                        .map(|el| if is_key { el.text_sm() } else { el.text_xs() })
                        .text_color(cx.theme().foreground),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .child(copy_button(btn_id, value, a11y, notice, false)),
        )
        .into_any_element()
}

impl Render for LicenseView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = active_language(cx);
        v_flex().size_full().flex_1().min_h_0().child(
            v_flex()
                .id("license-view-scroll")
                .size_full()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_6()
                .gap_5()
                .child(page_header(
                    i18n::license::title(l),
                    i18n::license::subtitle(l),
                    None,
                    cx,
                ))
                .child(self.render_form(window, cx))
                .child(self.render_results(cx)),
        )
    }
}

#[derive(Clone, Debug)]
struct LicenseRequest {
    input: String,
    headers: Vec<(String, String)>,
    cookies_file: Option<PathBuf>,
    proxy: Option<String>,
    widevine_device: Option<PathBuf>,
    widevine_url: Option<String>,
    skip_widevine: bool,
    playready_device: Option<PathBuf>,
    playready_url: Option<String>,
    skip_playready: bool,
}

#[derive(Clone, Debug)]
struct LicenseKeyResult {
    system: DrmSystem,
    kid: String,
    key: String,
}

#[derive(Clone, Debug)]
struct LicenseResponse {
    pssh_boxes: Vec<(DrmSystem, String)>,
    keys: Vec<LicenseKeyResult>,
    warnings: Vec<String>,
}

fn detect_pssh_system_id(bytes: &[u8]) -> Result<SystemId, String> {
    if bytes.len() < 28 {
        return Err("Data too short to be a valid PSSH box.".to_owned());
    }
    if &bytes[4..8] != b"pssh" {
        return Err(format!(
            "Expected 'pssh' box type, found '{}'.",
            String::from_utf8_lossy(&bytes[4..8])
        ));
    }
    match hex::encode(&bytes[12..28]).as_str() {
        PLAYREADY_SYSTEM_ID_HEX => Ok(SystemId::PlayReady),
        WIDEVINE_SYSTEM_ID_HEX => Ok(SystemId::WideVine),
        id => Err(format!("System ID '{id}' is not supported.")),
    }
}

fn decode_pssh_base64(raw: &str) -> Result<Vec<u8>, base64::DecodeError> {
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD
        .decode(&compact)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&compact))
}

async fn collect_pssh_boxes(client: &Client, input: &str) -> Result<Vec<Vec<u8>>, String> {
    let raw_input = input.trim();
    if raw_input.is_empty() {
        return Err("Provide a playlist URL, local init.mp4 path, or Base64 PSSH.".to_owned());
    }
    let unquoted = raw_input
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw_input);
    let path = Path::new(unquoted);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |bytes: Vec<u8>| {
        if seen.insert(bytes.clone()) {
            out.push(bytes);
        }
    };

    if path.exists() {
        let bytes = fs::read(path)
            .await
            .map_err(|e| format!("Failed to read init file '{}': {e}", path.display()))?;
        for b in PsshBox::from_init(&bytes)
            .map_err(|e| format!("Failed to parse MP4 PSSH boxes: {e}"))?
            .boxes
        {
            push(b.data);
        }
    } else if let Ok(url) = unquoted.parse::<Url>()
        && matches!(url.scheme(), "http" | "https" | "file")
    {
        let dl = PlaylistDownloader::new(client);
        let mp = dl
            .parse(url.as_str(), false)
            .await
            .map_err(|e| format!("Failed to parse playlist: {e}"))?;
        for b64 in mp
            .metadata(dl.get_config())
            .await
            .map_err(|e| format!("Failed to extract stream PSSH metadata: {e}"))?
            .into_iter()
            .flat_map(|m| m.pssh)
        {
            push(
                base64::engine::general_purpose::STANDARD
                    .decode(&b64)
                    .map_err(|e| format!("Invalid PSSH base64 from manifest: {e}"))?,
            );
        }
    } else if let Ok(raw) = decode_pssh_base64(unquoted) {
        push(raw);
    } else if unquoted.contains('\\') || unquoted.contains('/') || unquoted.ends_with(".mp4") {
        return Err(format!("Init or playlist file not found: '{unquoted}'."));
    } else {
        return Err("Unable to determine input type (expected playlist URL, local init.mp4 path, or Base64 PSSH).".to_owned());
    }

    if out.is_empty() {
        return Err("No PSSH boxes found in the provided input.".to_owned());
    }
    Ok(out)
}

async fn load_cdm<T: Send + 'static>(
    system: &'static str,
    ext: &'static str,
    device: Option<&Path>,
    url: Option<&str>,
    loader: impl FnOnce(PathBuf) -> Result<T, String> + Send + 'static,
) -> Result<(T, Url), String> {
    let dev = non_empty_path(device)
        .ok_or_else(|| format!("{system} device ({ext}) path is required."))?
        .to_path_buf();
    let url_s =
        non_empty_str(url).ok_or_else(|| format!("{system} license server URL is required."))?;
    let license_url: Url = url_s
        .parse()
        .map_err(|e| format!("Invalid {system} URL '{url_s}': {e}"))?;
    let cdm = task::spawn_blocking(move || loader(dev))
        .await
        .map_err(|e| format!("{system} device loader task failed: {e}"))??;
    Ok((cdm, license_url))
}

async fn post_license(
    client: &Client,
    system: &'static str,
    url: &Url,
    content_type: Option<&'static str>,
    body: Vec<u8>,
) -> Result<vsd::reqwest::Response, String> {
    let mut req = client.post(url.clone()).body(body);
    if let Some(ct) = content_type {
        req = req.header(CONTENT_TYPE, ct);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("{system} license request failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!(
            "{system} license server returned {status} for {url}: {}",
            resp.text().await.unwrap_or_default()
        ));
    }
    Ok(resp)
}

async fn fetch_playready_keys(
    client: &Client,
    cdm: &playready::Cdm,
    url: &Url,
    pssh: &[u8],
) -> Result<Vec<LicenseKeyResult>, String> {
    let wrm = playready::Pssh::from_bytes(pssh)
        .map_err(|e| format!("Failed to parse PlayReady PSSH: {e}"))?
        .wrm_headers()
        .first()
        .cloned()
        .ok_or_else(|| "PlayReady PSSH contains no WRM headers.".to_owned())?;
    let challenge = cdm
        .get_license_challenge(wrm, None)
        .map_err(|e| format!("Failed to create PlayReady challenge: {e}"))?;
    let data = post_license(
        client,
        "PlayReady",
        url,
        Some("text/xml; charset=utf-8"),
        challenge.into_bytes(),
    )
    .await?
    .text()
    .await
    .map_err(|e| format!("Failed to read PlayReady response: {e}"))?;
    Ok(cdm
        .get_keys_from_challenge_response(&data)
        .map_err(|e| format!("Failed to decrypt PlayReady license keys: {e}"))?
        .into_iter()
        .map(|(kid, key)| LicenseKeyResult {
            system: DrmSystem::PlayReady,
            kid: kid.to_string(),
            key: key.to_string(),
        })
        .collect())
}

async fn fetch_widevine_keys(
    client: &Client,
    cdm: &widevine::Cdm,
    url: &Url,
    pssh: &[u8],
) -> Result<Vec<LicenseKeyResult>, String> {
    let parsed = widevine::Pssh::from_bytes(pssh)
        .map_err(|e| format!("Failed to parse Widevine PSSH: {e}"))?;
    let session = cdm
        .open()
        .get_license_request(parsed, widevine::LicenseType::STREAMING)
        .map_err(|e| format!("Failed to create Widevine challenge: {e}"))?;
    let challenge = session
        .challenge()
        .map_err(|e| format!("Failed to serialize Widevine challenge: {e}"))?;
    let data = post_license(client, "Widevine", url, None, challenge)
        .await?
        .bytes()
        .await
        .map_err(|e| format!("Failed to read Widevine response: {e}"))?;
    Ok(session
        .get_keys(&data)
        .map_err(|e| format!("Failed to decrypt Widevine license keys: {e}"))?
        .of_type(widevine::KeyType::CONTENT)
        .map(|k| LicenseKeyResult {
            system: DrmSystem::Widevine,
            kid: hex::encode(k.kid),
            key: hex::encode(&k.key),
        })
        .collect())
}

async fn request_license_keys(req: LicenseRequest) -> Result<LicenseResponse, String> {
    let client = build_http_client(
        &req.headers,
        None,
        req.cookies_file.as_deref(),
        req.proxy.as_deref(),
    )?;
    let pssh_data = collect_pssh_boxes(&client, &req.input).await?;
    let (mut pssh_boxes, mut keys, mut warnings) = (Vec::new(), Vec::new(), Vec::new());
    let mut pr: Option<(playready::Cdm, Url)> = None;
    let mut wv: Option<(widevine::Cdm, Url)> = None;

    for bytes in pssh_data {
        let sys_id = match detect_pssh_system_id(&bytes) {
            Ok(id) => id,
            Err(err) => {
                warnings.push(err);
                continue;
            }
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let fetched = match sys_id {
            SystemId::PlayReady => {
                pssh_boxes.push((DrmSystem::PlayReady, b64));
                if req.skip_playready {
                    continue;
                }
                let (cdm, url) = match &pr {
                    Some(c) => c,
                    None => pr.insert(
                        load_cdm(
                            "PlayReady",
                            ".prd",
                            req.playready_device.as_deref(),
                            req.playready_url.as_deref(),
                            |p| {
                                playready::Device::from_prd(&p)
                                    .map(playready::Cdm::from_device)
                                    .map_err(|e| {
                                        format!("Failed to load PlayReady device (.prd): {e}")
                                    })
                            },
                        )
                        .await?,
                    ),
                };
                fetch_playready_keys(&client, cdm, url, &bytes).await?
            }
            SystemId::WideVine => {
                pssh_boxes.push((DrmSystem::Widevine, b64));
                if req.skip_widevine {
                    continue;
                }
                let (cdm, url) = match &wv {
                    Some(c) => c,
                    None => wv.insert(
                        load_cdm(
                            "Widevine",
                            ".wvd",
                            req.widevine_device.as_deref(),
                            req.widevine_url.as_deref(),
                            |p| {
                                let f = File::open(&p).map_err(|e| {
                                    format!("Failed to open Widevine device (.wvd): {e}")
                                })?;
                                widevine::Device::read_wvd(f)
                                    .map(widevine::Cdm::new)
                                    .map_err(|e| {
                                        format!("Failed to load Widevine device (.wvd): {e}")
                                    })
                            },
                        )
                        .await?,
                    ),
                };
                fetch_widevine_keys(&client, cdm, url, &bytes).await?
            }
            _ => continue,
        };
        for entry in fetched {
            if !keys.iter().any(|k: &LicenseKeyResult| {
                k.system == entry.system && k.kid == entry.kid && k.key == entry.key
            }) {
                keys.push(entry);
            }
        }
    }
    Ok(LicenseResponse {
        pssh_boxes,
        keys,
        warnings,
    })
}
