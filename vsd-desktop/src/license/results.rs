use std::collections::HashMap;

use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, IntoElement, ParentElement, SharedString, Styled,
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

use super::LicenseView;
use crate::{drm::format_keys_str, motion::card_enter, widgets::field_label};

impl LicenseView {
    pub(super) fn render_results(&self, cx: &mut Context<Self>) -> AnyElement {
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
                    ix,
                    k.system.label(),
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
            .map(|(ix, (sys, b64))| {
                render_response_entry_row(ix, sys.label(), b64.clone(), false, cx)
            })
            .collect();

        let copy_all = all_keys_text.clone();
        let key_count = key_rows.len();

        let box_el = GroupBox::new().id("lic-results-group").fill().child(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .flex_wrap()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .child("License Response"),
                        )
                        .when(!key_rows.is_empty(), |el| {
                            el.child(
                                div().flex_shrink_0().child(
                                    Button::new("lic-copy-all")
                                        .primary()
                                        .small()
                                        .icon(Icon::new(LucideIcon::Copy))
                                        .label("Copy All")
                                        .on_click(move |_, window, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                copy_all.clone(),
                                            ));
                                            window.push_notification(
                                                Notification::success(
                                                    "Copied all KID:KEY pairs to clipboard.",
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
                    el.child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1p5()
                            .child(field_label(format!("Decryption Keys ({key_count})"), cx))
                            .child(
                                v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .rounded(cx.theme().radius)
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .bg(cx.theme().background)
                                    .children(key_rows),
                            ),
                    )
                })
                .when(!pssh_rows.is_empty(), |el| {
                    let pssh_count = pssh_rows.len();
                    el.child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1p5()
                            .child(field_label(format!("Raw PSSH Boxes ({pssh_count})"), cx))
                            .child(
                                v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .rounded(cx.theme().radius)
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .bg(cx.theme().background)
                                    .children(pssh_rows),
                            ),
                    )
                }),
        );

        card_enter(box_el, "lic-results-card", cx)
    }
}

/// Shared monospace key / PSSH row with secondary system tag, truncated value, and copy action.
fn render_response_entry_row(
    row_idx: usize,
    system_label: &'static str,
    value: String,
    is_key: bool,
    cx: &App,
) -> AnyElement {
    let (id_prefix, copy_label, copy_toast) = if is_key {
        (
            "copy-key",
            "Copy KID:KEY",
            "Copied KID:KEY pair to clipboard.",
        )
    } else {
        ("copy-pssh", "Copy PSSH", "Copied PSSH to clipboard.")
    };
    let btn_id = SharedString::from(format!("{id_prefix}-{row_idx}"));
    let copy_value = value.clone();
    let text_el = div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .font_family(cx.theme().mono_font_family.clone())
        .map(|el| if is_key { el.text_sm() } else { el.text_xs() })
        .text_color(cx.theme().foreground)
        .child(value);

    h_flex()
        .w_full()
        .min_w_0()
        .gap_2()
        .items_center()
        .justify_between()
        .px_3()
        .py_2()
        .when(row_idx > 0, |el| {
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
                        .child(Tag::secondary().small().child(system_label)),
                )
                .child(text_el),
        )
        .child(
            div().flex_shrink_0().child(
                Button::new(btn_id)
                    .ghost()
                    .small()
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
