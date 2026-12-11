use std::collections::HashMap;

use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, IntoElement, ParentElement, SharedString, Styled,
    Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        notification::Notification,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use super::SaveView;
use crate::{
    app::SaveToLicenseEvent,
    drm::{DrmSystem, parse_keys_str},
    motion::card_enter,
    settings::SettingsGlobal,
    widgets::{field_label, multiline_textarea},
};

impl SaveView {
    fn preferred_pssh_box(
        boxes: &[(DrmSystem, String)],
        wv_ready: bool,
        pr_ready: bool,
    ) -> Option<(DrmSystem, String)> {
        if boxes.len() <= 1 {
            return boxes.first().cloned();
        }
        if pr_ready
            && !wv_ready
            && let Some(found) = boxes.iter().find(|(s, _)| *s == DrmSystem::PlayReady)
        {
            return Some(found.clone());
        }
        if wv_ready
            && !pr_ready
            && let Some(found) = boxes.iter().find(|(s, _)| *s == DrmSystem::Widevine)
        {
            return Some(found.clone());
        }
        boxes.first().cloned()
    }

    pub(super) fn manual_keys_status(
        &self,
        cx: &App,
    ) -> Option<Result<HashMap<String, String>, String>> {
        let manual_raw = self.manual_keys_input.read(cx).value().to_string();
        if manual_raw.trim().is_empty() {
            None
        } else {
            Some(parse_keys_str(&manual_raw))
        }
    }

    pub(super) fn render_decryption_section(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.loaded.as_ref()?;
        let enc = self.encryption_summary();
        if !enc.any_encrypted {
            return None;
        }

        let settings = &cx.global::<SettingsGlobal>().0;
        let wv_ready = settings
            .widevine_url
            .as_deref()
            .is_some_and(|u| !u.trim().is_empty())
            && settings
                .widevine_device
                .as_ref()
                .is_some_and(|p| !p.as_os_str().is_empty());
        let pr_ready = settings
            .playready_url
            .as_deref()
            .is_some_and(|u| !u.trim().is_empty())
            && settings
                .playready_device
                .as_ref()
                .is_some_and(|p| !p.as_os_str().is_empty());

        let manual_status = self.manual_keys_status(cx);
        let manual_error = manual_status
            .as_ref()
            .and_then(|r| r.as_ref().err().cloned());
        let ready_key_map = manual_status.as_ref().and_then(|r| r.as_ref().ok());

        let kid_rows: Vec<AnyElement> = enc
            .required_kids
            .iter()
            .enumerate()
            .map(|(row_idx, k)| {
                let sys_labels: Vec<&str> = k.systems.iter().map(|s| s.label()).collect();
                let key_ready = ready_key_map.is_some_and(|m| m.contains_key(&k.kid));
                let copy_kid = k.kid.clone();
                let preferred_pssh = Self::preferred_pssh_box(&k.pssh_boxes, wv_ready, pr_ready);

                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .when(row_idx > 0, |el| {
                        el.border_t_1().border_color(cx.theme().border)
                    })
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .when(!sys_labels.is_empty(), |el| {
                                let label = sys_labels.join(" + ");
                                el.child(div().flex_shrink_0().child(if key_ready {
                                    Tag::primary().small().child(label)
                                } else {
                                    Tag::secondary().small().child(label)
                                }))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_sm()
                                    .text_color(cx.theme().foreground)
                                    .child(k.kid.clone()),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .when_some(preferred_pssh, |el, (sys, b64)| {
                                el.child(
                                    Button::new(SharedString::from(format!("req-kid-{}", k.kid)))
                                        .ghost()
                                        .small()
                                        .icon(Icon::new(LucideIcon::KeyRound))
                                        .accessibility_label(format!(
                                            "Request {} keys in License page",
                                            sys.label()
                                        ))
                                        .on_click(cx.listener(move |_this, _, _window, cx| {
                                            cx.emit(SaveToLicenseEvent {
                                                pssh_base64: b64.clone(),
                                                system: sys,
                                            });
                                        })),
                                )
                            })
                            .child(
                                Button::new(SharedString::from(format!("copy-req-kid-{}", k.kid)))
                                    .ghost()
                                    .small()
                                    .icon(Icon::new(LucideIcon::Copy))
                                    .accessibility_label("Copy KID")
                                    .on_click(move |_, window, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copy_kid.clone(),
                                        ));
                                        window.push_notification(
                                            Notification::info("Copied KID to clipboard."),
                                            cx,
                                        );
                                    }),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        let show_manual_keys = enc.has_unsupported.is_none()
            && (enc.has_cenc || !enc.required_kids.is_empty() || manual_status.is_some());
        let kid_count = kid_rows.len();
        let manual_key_count = ready_key_map.map_or(0, |m| m.len());

        let box_el = GroupBox::new().fill().child(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("Decryption"),
                )
                .when_some(enc.has_unsupported.as_ref(), |el, unsupported| {
                    el.child(
                        Alert::warning(
                            "encrypted-unsupported-alert",
                            format!(
                                "Unsupported encryption ({unsupported}). Use 'Download Encrypted' to save raw segments."
                            ),
                        )
                        .with_size(gpui_kit::component::Size::Small),
                    )
                })
                .when(
                    enc.has_hls_aes && !enc.has_cenc && enc.has_unsupported.is_none(),
                    |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("HLS encryption will be decrypted automatically during download."),
                        )
                    },
                )
                .when(!kid_rows.is_empty(), |el| {
                    el.child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1p5()
                            .child(field_label(format!("Required Key IDs ({kid_count})"), cx))
                            .child(
                                v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .rounded(cx.theme().radius)
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .bg(cx.theme().background)
                                    .children(kid_rows),
                            ),
                    )
                })
                .when(!enc.probe_errors.is_empty(), |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("Note: {}", enc.probe_errors.join("; "))),
                    )
                })
                .when(show_manual_keys, |el| {
                    el.child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1()
                            .child(field_label(
                                format!("Decryption Keys ({manual_key_count})"),
                                cx,
                            ))
                            .child(multiline_textarea(
                                &self.manual_keys_input,
                                false,
                                window,
                                cx,
                            ))
                            .when_some(manual_error, |el, err| {
                                el.child(
                                    div().pt_1p5().child(
                                        Alert::error("manual-keys-error", err)
                                            .with_size(gpui_kit::component::Size::Small),
                                    ),
                                )
                            }),
                    )
                }),
        );

        Some(card_enter(box_el, "save-decryption-card", cx))
    }
}
