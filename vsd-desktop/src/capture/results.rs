use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement,
    StatefulInteractiveElement as _, Styled,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        scroll::ScrollableElement as _,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use super::{CaptureToSaveEvent, CaptureView};
use crate::{
    core::settings::active_language,
    i18n,
    ui::widgets::{bordered_list, card_enter, card_title, copy_button, icon_button},
};

impl CaptureView {
    pub(super) fn render_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = active_language(cx);
        let cookies_file_fwd = self.cookies.valid_path();
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .flex_wrap()
            .child(card_title(i18n::capture::results_title(l), cx))
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(i18n::capture::count(l, self.captured_requests.len())),
                    )
                    .child(
                        Button::new("clear-captured-btn")
                            .ghost()
                            .small()
                            .icon(Icon::new(LucideIcon::Trash))
                            .label(i18n::common::clear_all(l))
                            .disabled(self.captured_requests.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.captured_requests.clear();
                                cx.notify();
                            })),
                    ),
            );

        let rows: Vec<AnyElement> =
            self.captured_requests
                .iter()
                .rev()
                .enumerate()
                .map(|(row_ix, req)| {
                    let id = req.id;
                    let url_href = req.url.clone();
                    let fwd_url = req.url.clone();
                    let fwd_headers = req.headers.clone();
                    let fwd_cookies = req.captured_cookies_netscape.clone();
                    let fwd_cookies_file = cookies_file_fwd.clone();

                    h_flex()
                        .id(("cap-row", id))
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .when(row_ix > 0, |el| {
                            el.border_t_1().border_color(cx.theme().border)
                        })
                        .bg(cx.theme().background)
                        .hover(|s| s.bg(cx.theme().list_hover))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    div()
                                        .id(("cap-link", id))
                                        .w_full()
                                        .min_w_0()
                                        .text_sm()
                                        .font_medium()
                                        .text_color(cx.theme().foreground)
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(cx.theme().link))
                                        .on_click(move |_, _, cx| cx.open_url(&url_href))
                                        .child(req.url.clone()),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .flex_wrap()
                                        .child(Tag::secondary().small().child(req.method.clone()))
                                        .child(
                                            Tag::secondary()
                                                .small()
                                                .child(req.resource_type.clone()),
                                        )
                                        .child(Tag::secondary().small().child(
                                            i18n::capture::headers_tag(l, req.headers.len()),
                                        ))
                                        .when(req.post_data.is_some(), |el| {
                                            el.child(
                                                Tag::secondary()
                                                    .small()
                                                    .child(i18n::capture::post_body(l)),
                                            )
                                        })
                                        .when(req.cookie_count > 0, |el| {
                                            el.child(Tag::secondary().small().child(
                                                i18n::capture::cookies_tag(l, req.cookie_count),
                                            ))
                                        }),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1()
                                .child(
                                    icon_button(
                                        ("cap-dl", id),
                                        LucideIcon::Download,
                                        i18n::capture::send_to_save_a11y(l),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.stop_capture(cx);
                                            cx.emit(CaptureToSaveEvent {
                                                url: fwd_url.clone(),
                                                headers: fwd_headers.clone(),
                                                cookies_netscape: (!fwd_cookies.is_empty())
                                                    .then(|| fwd_cookies.clone()),
                                                cookies_file: fwd_cookies_file.clone(),
                                            });
                                        },
                                    )),
                                )
                                .child(copy_button(
                                    ("cap-copy-curl", id),
                                    req.curl_command.clone(),
                                    i18n::capture::copy_curl_a11y(l),
                                    i18n::capture::copied_curl,
                                    true,
                                )),
                        )
                        .into_any_element()
                })
                .collect();

        let card = if rows.is_empty() {
            GroupBox::new()
                .fill()
                .child(
                    v_flex().w_full().min_w_0().gap_3().child(header).child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(i18n::capture::empty(l)),
                    ),
                )
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .p_4()
                .gap_3()
                .rounded(cx.theme().radius)
                .bg(cx.theme().group_box)
                .text_color(cx.theme().group_box_foreground)
                .child(div().flex_shrink_0().child(header))
                .child(
                    v_flex()
                        .id("capture-results-list-scroll")
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .overflow_y_scrollbar()
                        .child(bordered_list(rows, cx)),
                )
                .into_any_element()
        };

        card_enter(
            div()
                .w_full()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(card),
            "capture-links-card",
            cx,
        )
    }
}
