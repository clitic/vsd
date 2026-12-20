use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, IntoElement, ParentElement, SharedString, Styled,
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
    core::{drm::format_key_pairs, settings::active_language},
    i18n,
    ui::widgets::{
        bordered_list, card_enter, card_title, copy_button, ellipsis_div, labeled_field,
    },
};

impl LicenseView {
    pub(super) fn render_results(&self, cx: &mut Context<Self>) -> AnyElement {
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
                        .child(card_title(i18n::license::response_title(l), cx))
                        .when(!key_rows.is_empty(), |el| {
                            el.child(
                                Button::new("lic-copy-all")
                                    .primary()
                                    .small()
                                    .icon(Icon::new(LucideIcon::Copy))
                                    .label(i18n::common::copy_all(l))
                                    .on_click(move |_, window, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            all_keys.clone(),
                                        ));
                                        window.push_notification(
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
                                el.child(
                                    Alert::warning("lic-warn-alert", resp.warnings.join("\n"))
                                        .with_size(Size::Small),
                                )
                            }),
                    )
                })
                .when(!key_rows.is_empty(), |el| {
                    let count = key_rows.len();
                    el.child(labeled_field(
                        i18n::license::keys_count(l, count),
                        bordered_list(key_rows, cx),
                        cx,
                    ))
                })
                .when(!pssh_rows.is_empty(), |el| {
                    let count = pssh_rows.len();
                    el.child(labeled_field(
                        i18n::license::pssh_count(l, count),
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
    system_label: &'static str,
    value: String,
    is_key: bool,
    cx: &App,
) -> AnyElement {
    let l = active_language(cx);
    let (prefix, a11y, notice) = if is_key {
        (
            "copy-key",
            i18n::license::copy_key_a11y(l),
            i18n::license::copied_key as fn(_) -> _,
        )
    } else {
        (
            "copy-pssh",
            i18n::license::copy_pssh_a11y(l),
            i18n::license::copied_pssh as fn(_) -> _,
        )
    };
    let hash = blake3::hash(value.as_bytes()).to_hex();
    let btn_id = SharedString::from(format!("{prefix}-{system_label}-{}", &hash[..12]));
    let text_el = ellipsis_div(value.clone())
        .font_family(cx.theme().mono_font_family.clone())
        .map(|el| if is_key { el.text_sm() } else { el.text_xs() })
        .text_color(cx.theme().foreground);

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
            div()
                .flex_shrink_0()
                .child(copy_button(btn_id, value, a11y, notice, false)),
        )
        .into_any_element()
}
