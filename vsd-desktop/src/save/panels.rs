use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement, SharedString, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        input::Input,
        switch::Switch,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use super::{SaveToLicenseEvent, SaveView};
use crate::{
    core::{
        drm::{DrmSystem, can_start_decrypted_download},
        http::{format_headers_lines, parse_headers_lines},
        muxer::{
            MuxPlan, compute_selection_hash, default_container_ext, evaluate_mux_plan,
            format_download_target, validate_custom_output_filename,
        },
        settings::{SettingsGlobal, active_language},
    },
    i18n,
    ui::{
        bordered_list, card_enter, card_title, col, collapsible_section, copy_button, ellipsis_div,
        error_alert, headers_field, icon_button, input_paste_button, labeled_field,
        multiline_textarea, row, warn_alert,
    },
};

#[derive(Default)]
pub(super) struct OutputState {
    mux_possible: bool,
    mux_plan: Option<MuxPlan>,
    ext_error: Option<String>,
    decrypt_conflict: Option<String>,
    encrypted_conflict: Option<String>,
}

impl SaveView {
    pub(super) fn sync_default_output_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loaded.is_none() {
            self.output_state = OutputState::default();
            return;
        }
        let selected = self.selected_stream_refs();
        let dir = cx.global::<SettingsGlobal>().0.effective_download_dir();
        let plan = (!selected.is_empty()).then(|| {
            evaluate_mux_plan(
                &selected,
                true,
                self.merge && self.ffmpeg_available,
                &dir,
                "",
            )
        });
        match plan {
            Some(MuxPlan::Mux {
                output_filename, ..
            }) => {
                if self.output_user_edited {
                    let restored = self.stashed_output_name.take();
                    self.output_input.update(cx, |s, cx| {
                        s.set_placeholder(output_filename, window, cx);
                        if let Some(val) = restored {
                            s.set_value(val, window, cx);
                        }
                    });
                } else {
                    self.stashed_output_name = None;
                    self.output_input.update(cx, |s, cx| {
                        s.set_placeholder(output_filename.clone(), window, cx);
                        s.set_value(output_filename, window, cx);
                    });
                    self.output_user_edited = false;
                }
            }
            other => {
                let ph = match &other {
                    Some(p @ MuxPlan::NoMux) => {
                        format_download_target(p, &dir.join(compute_selection_hash(&selected)))
                    }
                    _ => i18n::save::select_stream_hint(active_language(cx)).to_owned(),
                };
                let cur = self.output_input.read(cx).value().to_string();
                if self.output_user_edited && self.stashed_output_name.is_none() && !cur.is_empty()
                {
                    self.stashed_output_name = Some(cur);
                }
                self.output_input.update(cx, |s, cx| {
                    s.set_placeholder(ph, window, cx);
                    if !s.value().is_empty() {
                        s.set_value("", window, cx);
                    }
                });
            }
        }
        self.refresh_output_state(cx);
    }

    pub(super) fn refresh_output_state(&mut self, cx: &App) {
        let selected = self.selected_stream_refs();
        if self.loaded.is_none() || selected.is_empty() {
            self.output_state = OutputState::default();
            return;
        }
        let dir = cx.global::<SettingsGlobal>().0.effective_download_dir();
        let mux_possible = self.ffmpeg_available && default_container_ext(&selected).is_ok();
        let merge = self.merge && self.ffmpeg_available;
        let user_out = if merge {
            self.output_input.read(cx).value().to_string()
        } else {
            String::new()
        };
        let mux_plan = evaluate_mux_plan(&selected, true, merge, &dir, &user_out);
        let will_mux = mux_plan.will_mux();
        let ext_error = will_mux
            .then(|| validate_custom_output_filename(&user_out).err())
            .flatten();
        let decrypt_conflict = ext_error
            .is_none()
            .then(|| {
                self.download_manager
                    .check_download_conflict(&selected, &mux_plan, &dir)
            })
            .flatten();
        let encrypted_conflict = if will_mux {
            self.download_manager
                .check_download_conflict(&selected, &MuxPlan::NoMux, &dir)
        } else {
            decrypt_conflict.clone()
        };
        self.output_state = OutputState {
            mux_possible,
            mux_plan: Some(mux_plan),
            ext_error,
            decrypt_conflict,
            encrypted_conflict,
        };
    }

    pub(super) fn render_source_card(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let l = active_language(cx);
        let has_headers = self.attached_headers_count > 0;
        let attached = (self.attached_cookies_netscape.is_some() || has_headers).then(|| {
            h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .when(has_headers, |el| {
                    el.child(
                        Tag::primary()
                            .small()
                            .child(i18n::save::attached_headers(l, self.attached_headers_count)),
                    )
                })
                .when_some(self.attached_cookies_netscape.as_ref(), |el, (_, cnt)| {
                    el.child(
                        Tag::primary()
                            .small()
                            .child(i18n::save::attached_browser_cookies(l, *cnt)),
                    )
                })
                .child(
                    Button::new("clear-attached-capture")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(LucideIcon::Trash))
                        .accessibility_label(i18n::save::clear_attached_a11y(l))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.attached_headers_count = 0;
                            this.attached_cookies_netscape = None;
                            let def =
                                format_headers_lines(&cx.global::<SettingsGlobal>().0.headers);
                            this.headers_error = parse_headers_lines(&def).err();
                            this.headers_input
                                .update(cx, |s, cx| s.set_value(def, w, cx));
                            cx.notify();
                        })),
                )
        });
        let paste_btn = input_paste_button(
            "paste-save-url-btn",
            false,
            cx,
            cx.listener(|this, _, w, cx| this.paste_url_from_clipboard(w, cx)),
        );
        let opts = col()
            .gap_3()
            .pt_3()
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(labeled_field(
                        i18n::save::base_url_label(l),
                        Input::new(&self.base_url_input).cleanable(true).small(),
                        cx,
                    ))
                    .child(labeled_field(
                        i18n::save::clip_range_label(l),
                        Input::new(&self.clip_input).cleanable(true).small(),
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(labeled_field(
                        i18n::save::query_params_label(l),
                        Input::new(&self.query_input).cleanable(true).small(),
                        cx,
                    ))
                    .child(labeled_field(
                        i18n::common::cookies_file(l),
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(
                                Input::new(&self.cookies_file_input).cleanable(true).small(),
                            ))
                            .child(
                                Button::new("save-browse-cookies")
                                    .outline()
                                    .small()
                                    .label(i18n::common::browse(l))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.browse_cookies_file(w, cx)
                                    })),
                            ),
                        cx,
                    )),
            )
            .child(headers_field(
                &self.headers_input,
                "save-headers-error",
                self.headers_error.clone(),
                window,
                cx,
            ))
            .into_any_element();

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
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.url_input).suffix(paste_btn)),
                            )
                            .child(
                                Button::new("browse-playlist")
                                    .outline()
                                    .icon(Icon::new(LucideIcon::FolderOpen))
                                    .label(i18n::common::browse(l))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.browse_playlist_file(w, cx)
                                    })),
                            )
                            .child(
                                Button::new("load-playlist")
                                    .primary()
                                    .icon(Icon::new(LucideIcon::Search))
                                    .label(if self.loading_playlist {
                                        i18n::save::loading_streams(l)
                                    } else {
                                        i18n::save::load_streams(l)
                                    })
                                    .loading(self.loading_playlist)
                                    .disabled(self.loading_playlist || self.headers_error.is_some())
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.load_playlist(w, cx)),
                                    ),
                            ),
                    )
                    .when_some(attached, |el, b| el.child(b))
                    .when_some(self.load_error.as_ref(), |el, e| {
                        el.child(error_alert("save-load-error", e.clone()))
                    })
                    .child(collapsible_section(
                        i18n::common::extra_options(l),
                        "save-options-toggle",
                        "save-options-collapsible",
                        self.options_open,
                        cx.listener(|this, _, _, cx| {
                            this.options_open = !this.options_open;
                            cx.notify();
                        }),
                        opts,
                        cx,
                    )),
            )
            .into_any_element()
    }

    pub(super) fn render_decryption_section(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.loaded.as_ref()?;
        let enc = &self.encryption_summary;
        if !enc.any_encrypted {
            return None;
        }
        let l = active_language(cx);
        let s = &cx.global::<SettingsGlobal>().0;
        let (wv_ready, pr_ready) = (s.has_widevine_device(), s.has_playready_device());
        let manual_err = self
            .manual_keys_result
            .as_ref()
            .and_then(|r| r.as_ref().err().cloned());
        let key_map = self
            .manual_keys_result
            .as_ref()
            .and_then(|r| r.as_ref().ok());

        let kid_rows: Vec<AnyElement> = enc
            .required_kids
            .iter()
            .enumerate()
            .map(|(ix, k)| {
                let sys_labels: Vec<&str> = k.systems.iter().map(|sys| sys.label(l)).collect();
                let ready = key_map.is_some_and(|m| m.contains_key(&k.kid));
                let preferred = if k.pssh_boxes.len() <= 1 {
                    k.pssh_boxes.first().cloned()
                } else if pr_ready && !wv_ready {
                    k.pssh_boxes
                        .iter()
                        .find(|(sys, _)| *sys == DrmSystem::PlayReady)
                        .or_else(|| k.pssh_boxes.first())
                        .cloned()
                } else if wv_ready && !pr_ready {
                    k.pssh_boxes
                        .iter()
                        .find(|(sys, _)| *sys == DrmSystem::Widevine)
                        .or_else(|| k.pssh_boxes.first())
                        .cloned()
                } else {
                    k.pssh_boxes.first().cloned()
                };
                row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .when(ix > 0, |el| el.border_t_1().border_color(cx.theme().border))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .when(!sys_labels.is_empty(), |el| {
                                let lbl = sys_labels.join(" + ");
                                el.child(
                                    div().flex_shrink_0().child(
                                        if ready {
                                            Tag::primary()
                                        } else {
                                            Tag::secondary()
                                        }
                                        .small()
                                        .child(lbl),
                                    ),
                                )
                            })
                            .child(
                                ellipsis_div(k.kid.clone())
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_sm()
                                    .text_color(cx.theme().foreground),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .when_some(preferred, |el, (sys, b64)| {
                                el.child(
                                    icon_button(
                                        SharedString::from(format!("req-kid-{}", k.kid)),
                                        LucideIcon::KeyRound,
                                        i18n::save::request_keys_in_license_a11y(l, sys.label(l)),
                                    )
                                    .on_click(cx.listener(
                                        move |_, _, _, cx| {
                                            cx.emit(SaveToLicenseEvent {
                                                pssh_base64: b64.clone(),
                                                system: sys,
                                            })
                                        },
                                    )),
                                )
                            })
                            .child(copy_button(
                                SharedString::from(format!("copy-req-kid-{}", k.kid)),
                                k.kid.clone(),
                                i18n::save::copy_kid_a11y(l),
                                i18n::save::copied_kid,
                                false,
                            )),
                    )
                    .into_any_element()
            })
            .collect();

        let show_keys = enc.has_unsupported.is_none()
            && (enc.has_cenc || !enc.required_kids.is_empty() || self.manual_keys_result.is_some());
        let box_el = GroupBox::new().fill().child(
            col()
                .gap_3()
                .child(card_title(i18n::save::decryption_title(l), cx))
                .when_some(enc.has_unsupported.as_ref(), |el, u| {
                    el.child(warn_alert(
                        "encrypted-unsupported-alert",
                        i18n::save::unsupported_encryption_alert(l, u),
                    ))
                })
                .when(
                    enc.has_hls_aes && !enc.has_cenc && enc.has_unsupported.is_none(),
                    |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(i18n::save::hls_auto_decrypt(l)),
                        )
                    },
                )
                .when(!kid_rows.is_empty(), |el| {
                    el.child(labeled_field(
                        i18n::save::required_kids(l, kid_rows.len()),
                        bordered_list(kid_rows, cx),
                        cx,
                    ))
                })
                .when(!enc.probe_errors.is_empty(), |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(i18n::save::probe_note(l, &enc.probe_errors.join("; "))),
                    )
                })
                .when(show_keys, |el| {
                    el.child(labeled_field(
                        i18n::save::decryption_keys(l, key_map.map_or(0, |m| m.len())),
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .child(multiline_textarea(
                                &self.manual_keys_input,
                                false,
                                window,
                                cx,
                            ))
                            .when_some(manual_err, |el, e| {
                                el.child(div().pt_1p5().child(error_alert("manual-keys-error", e)))
                            }),
                        cx,
                    ))
                }),
        );
        Some(card_enter(box_el, "save-decryption-card", cx))
    }

    pub(super) fn render_output_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.loaded.as_ref()?;
        let l = active_language(cx);
        let has_sel = !self.selected_indices.is_empty();
        let show_enc = self.encryption_summary.any_encrypted && has_sel;
        let can_dl = has_sel
            && can_start_decrypted_download(
                &self.encryption_summary,
                self.manual_keys_result.as_ref(),
            );
        let st = &self.output_state;
        let will_mux = st.mux_plan.as_ref().is_some_and(MuxPlan::will_mux);
        let bad_headers = self.headers_error.is_some();
        let can_start =
            !bad_headers && can_dl && st.ext_error.is_none() && st.decrypt_conflict.is_none();

        let mode_tag = st.mux_plan.as_ref().map(|p| match p {
            MuxPlan::Mux { container_ext, .. } => container_ext.to_ascii_uppercase(),
            MuxPlan::NoMux => i18n::common::unmuxed(l).to_owned(),
        });
        let mut filename_input = Input::new(&self.output_input)
            .cleanable(will_mux)
            .disabled(!will_mux);
        if will_mux && self.output_user_edited {
            filename_input = filename_input.suffix(
                Button::new("reset-output-hash")
                    .ghost()
                    .xsmall()
                    .tab_stop(false)
                    .icon(Icon::new(LucideIcon::RotateCcw))
                    .accessibility_label(i18n::save::reset_filename_a11y(l))
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.output_user_edited = false;
                        this.stashed_output_name = None;
                        this.sync_default_output_name(w, cx);
                        cx.notify();
                    })),
            );
        }
        let box_el = GroupBox::new().fill().child(
            col()
                .gap_3()
                .child(
                    row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(card_title(i18n::save::output_title(l), cx))
                                .when_some(mode_tag, |el, t| {
                                    el.child(Tag::secondary().small().child(t))
                                }),
                        )
                        .child(
                            div().flex_shrink_0().child(
                                Switch::new("opt-merge")
                                    .checked(self.merge && st.mux_possible)
                                    .disabled(!st.mux_possible)
                                    .accessibility_label(i18n::save::mux_streams_a11y(l))
                                    .on_change(cx.listener(|this, checked: &bool, w, cx| {
                                        this.merge = *checked;
                                        this.sync_default_output_name(w, cx);
                                        cx.notify();
                                    })),
                            ),
                        ),
                )
                .child(col().child(filename_input))
                .when_some(st.ext_error.as_ref(), |el, e| {
                    el.child(error_alert("output-ext-error", e.clone()))
                })
                .when(!self.ffmpeg_available, |el| {
                    el.child(warn_alert(
                        "output-ffmpeg-warning",
                        i18n::save::ffmpeg_unavailable(l),
                    ))
                })
                .when_some(st.decrypt_conflict.as_ref(), |el, c| {
                    el.child(warn_alert("output-conflict-alert", c.clone()))
                })
                .child(
                    row()
                        .items_center()
                        .justify_end()
                        .flex_wrap()
                        .gap_2()
                        .when(show_enc, |el| {
                            el.child(
                                Button::new("dl-encrypted")
                                    .outline()
                                    .icon(Icon::new(LucideIcon::Lock))
                                    .label(i18n::save::download_encrypted(l))
                                    .disabled(bad_headers || st.encrypted_conflict.is_some())
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.start_download_clicked(false, w, cx)
                                    })),
                            )
                        })
                        .child(
                            Button::new("start-download-btn")
                                .primary()
                                .icon(Icon::new(LucideIcon::Download))
                                .label(i18n::save::start_download(l))
                                .disabled(!can_start)
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.start_download_clicked(true, w, cx)
                                })),
                        ),
                ),
        );
        Some(card_enter(box_el, "save-output-card", cx))
    }
}
