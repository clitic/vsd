use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        notification::Notification,
        scroll::ScrollableElement as _,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use super::CaptureView;
use crate::{app::CaptureToSaveEvent, motion::card_enter};

impl CaptureView {
    pub(super) fn render_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let cookies_file_fwd = self.cookies.path.clone();
        let total_count = self.captured_requests.len();
        let count_label = match total_count {
            1 => "1 captured".to_owned(),
            n => format!("{n} captured"),
        };

        let header = h_flex()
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
                    .child("Captured Playlist Links"),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(count_label),
                    )
                    .child(
                        Button::new("clear-captured-btn")
                            .ghost()
                            .small()
                            .icon(Icon::new(LucideIcon::Trash))
                            .label("Clear All")
                            .disabled(self.captured_requests.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.captured_requests.clear();
                                cx.notify();
                            })),
                    ),
            );

        let rows: Vec<AnyElement> = self
            .captured_requests
            .iter()
            .rev()
            .enumerate()
            .map(|(row_idx, req)| {
                let id = req.id;
                let url_display = req.url.clone();
                let url_href = req.url.clone();
                let curl_copy = req.curl_command.clone();
                let fwd_url = req.url.clone();
                let fwd_headers = req.headers.clone();
                let fwd_cookies = req.captured_cookies_netscape.clone();
                let fwd_cookies_file = cookies_file_fwd.clone();

                h_flex()
                    .id(SharedString::from(format!("cap-row-{id}")))
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .when(row_idx > 0, |el| {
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
                                    .id(SharedString::from(format!("cap-link-{id}")))
                                    .w_full()
                                    .min_w_0()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(cx.theme().foreground)
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(cx.theme().link))
                                    .on_click(move |_, _, cx| {
                                        cx.open_url(&url_href);
                                    })
                                    .child(url_display),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .flex_wrap()
                                    .child(Tag::secondary().small().child(req.method.clone()))
                                    .child(
                                        Tag::secondary().small().child(req.resource_type.clone()),
                                    )
                                    .child(
                                        Tag::secondary()
                                            .small()
                                            .child(format!("{} header(s)", req.headers.len())),
                                    )
                                    .when(req.post_data.is_some(), |el| {
                                        el.child(Tag::secondary().small().child("POST Body"))
                                    })
                                    .when(req.cookie_count > 0, |el| {
                                        el.child(
                                            Tag::secondary()
                                                .small()
                                                .child(format!("{} cookie(s)", req.cookie_count)),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new(SharedString::from(format!("cap-dl-{id}")))
                                    .ghost()
                                    .small()
                                    .icon(Icon::new(LucideIcon::Download))
                                    .accessibility_label("Send playlist to Save Stream")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.stop_capture(cx);
                                        cx.emit(CaptureToSaveEvent {
                                            url: fwd_url.clone(),
                                            headers: fwd_headers.clone(),
                                            cookies_netscape: if fwd_cookies.is_empty() {
                                                None
                                            } else {
                                                Some(fwd_cookies.clone())
                                            },
                                            cookies_file: fwd_cookies_file.clone(),
                                        });
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("cap-copy-curl-{id}")))
                                    .ghost()
                                    .small()
                                    .icon(Icon::new(LucideIcon::Copy))
                                    .accessibility_label("Copy request as cURL command")
                                    .on_click(move |_, window, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            curl_copy.clone(),
                                        ));
                                        window.push_notification(
                                            Notification::success(
                                                "Copied request as cURL command.",
                                            ),
                                            cx,
                                        );
                                    }),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        let card = if rows.is_empty() {
            GroupBox::new()
                .fill()
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_3()
                        .child(header)
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("No playlist requests captured yet. Start Capture and play the video in Chromium."),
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
                        .child(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .overflow_hidden()
                                .rounded(cx.theme().radius)
                                .border_1()
                                .border_color(cx.theme().border)
                                .bg(cx.theme().background)
                                .children(rows),
                        ),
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
