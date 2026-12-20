use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Sizable as _, Size,
        alert::Alert,
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use super::{SaveToLicenseEvent, SaveView};
use crate::{
    core::{
        drm::DrmSystem,
        settings::{SettingsGlobal, active_language},
    },
    i18n,
    ui::widgets::{
        bordered_list, card_enter, card_title, copy_button, ellipsis_div, icon_button,
        labeled_field, multiline_textarea,
    },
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
        let settings = &cx.global::<SettingsGlobal>().0;
        let wv_ready = settings.has_widevine_device();
        let pr_ready = settings.has_playready_device();

        let manual_status = self.manual_keys_result.as_ref();
        let manual_error = manual_status.and_then(|r| r.as_ref().err().cloned());
        let ready_key_map = manual_status.and_then(|r| r.as_ref().ok());

        let kid_rows: Vec<AnyElement> = enc
            .required_kids
            .iter()
            .enumerate()
            .map(|(row_ix, k)| {
                let sys_labels: Vec<&str> = k.systems.iter().map(|s| s.label(l)).collect();
                let key_ready = ready_key_map.is_some_and(|m| m.contains_key(&k.kid));
                let preferred_pssh = Self::preferred_pssh_box(&k.pssh_boxes, wv_ready, pr_ready);

                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .when(row_ix > 0, |el| {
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
                            .when_some(preferred_pssh, |el, (sys, b64)| {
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
                                            });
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

        let show_manual_keys = enc.has_unsupported.is_none()
            && (enc.has_cenc || !enc.required_kids.is_empty() || manual_status.is_some());
        let kid_count = kid_rows.len();
        let manual_key_count = ready_key_map.map_or(0, |m| m.len());

        let box_el = GroupBox::new().fill().child(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .child(card_title(i18n::save::decryption_title(l), cx))
                .when_some(enc.has_unsupported.as_ref(), |el, unsupported| {
                    el.child(
                        Alert::warning(
                            "encrypted-unsupported-alert",
                            i18n::save::unsupported_encryption_alert(l, unsupported),
                        )
                        .with_size(Size::Small),
                    )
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
                        i18n::save::required_kids(l, kid_count),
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
                .when(show_manual_keys, |el| {
                    el.child(labeled_field(
                        i18n::save::decryption_keys(l, manual_key_count),
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .child(multiline_textarea(
                                &self.manual_keys_input,
                                false,
                                window,
                                cx,
                            ))
                            .when_some(manual_error, |el, err| {
                                el.child(div().pt_1p5().child(
                                    Alert::error("manual-keys-error", err).with_size(Size::Small),
                                ))
                            }),
                        cx,
                    ))
                }),
        );

        Some(card_enter(box_el, "save-decryption-card", cx))
    }
}
