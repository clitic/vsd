use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, IntoElement, ParentElement, Styled,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, Size, WindowExt as _,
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
use crate::{
    drm::format_key_pairs,
    i18n::{self, lang},
    motion::card_enter,
    widgets::{bordered_list, card_title, field_label},
};

impl LicenseView {
    pub(super) fn render_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(resp) = &self.last_response else {
            return div().into_any_element();
        };
        let l = lang(cx);

        let all_keys_text =
            format_key_pairs(resp.keys.iter().map(|e| (e.kid.as_str(), e.key.as_str())));

        let key_rows: Vec<AnyElement> = resp
            .keys
            .iter()
            .enumerate()
            .map(|(ix, k)| {
                render_response_entry_row(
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
            .map(|(ix, (sys, b64))| {
                render_response_entry_row(ix, sys.label(l), b64.clone(), false, cx)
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
                        .child(card_title(i18n::license_response_title(l), cx))
                        .when(!key_rows.is_empty(), |el| {
                            el.child(
                                div().flex_shrink_0().child(
                                    Button::new("lic-copy-all")
                                        .primary()
                                        .small()
                                        .icon(Icon::new(LucideIcon::Copy))
                                        .label(i18n::copy_all(l))
                                        .on_click(move |_, window, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                copy_all.clone(),
                                            ));
                                            window.push_notification(
                                                Notification::success(i18n::license_copied_all(
                                                    lang(cx),
                                                )),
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
                                    .child(i18n::license_no_keys(l)),
                            )
                            .when(!resp.warnings.is_empty(), |el| {
                                el.child(
                                    Alert::warning("lic-warn-alert", resp.warnings.join("\n"))
                                        .with_size(Size::Small),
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
                            .child(field_label(i18n::license_keys_count(l, key_count), cx))
                            .child(bordered_list(key_rows, cx)),
                    )
                })
                .when(!pssh_rows.is_empty(), |el| {
                    let pssh_count = pssh_rows.len();
                    el.child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1p5()
                            .child(field_label(i18n::license_pssh_count(l, pssh_count), cx))
                            .child(bordered_list(pssh_rows, cx)),
                    )
                }),
        );

        card_enter(box_el, "lic-results-card", cx)
    }
}

/// Shared monospace key / PSSH row with secondary system tag, truncated value, and copy action.
fn render_response_entry_row(
    row_ix: usize,
    system_label: &'static str,
    value: String,
    is_key: bool,
    cx: &App,
) -> AnyElement {
    let l = lang(cx);
    let (id_prefix, copy_label, copy_toast) = if is_key {
        (
            "copy-key",
            i18n::license_copy_key_a11y(l),
            i18n::license_copied_key(l),
        )
    } else {
        (
            "copy-pssh",
            i18n::license_copy_pssh_a11y(l),
            i18n::license_copied_pssh(l),
        )
    };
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
                        .child(Tag::secondary().small().child(system_label)),
                )
                .child(text_el),
        )
        .child(
            div().flex_shrink_0().child(
                Button::new((id_prefix, row_ix))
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
