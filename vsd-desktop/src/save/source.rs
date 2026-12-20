use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        Disableable as _, Icon, Sizable as _, Size,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        input::Input,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use super::SaveView;
use crate::{
    core::{
        http::{format_headers_lines, parse_headers_lines},
        settings::{SettingsGlobal, active_language},
    },
    i18n,
    ui::widgets::{collapsible_section, headers_field, input_paste_button, labeled_field},
};

impl SaveView {
    pub(super) fn render_source_card(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let l = active_language(cx);
        let has_capture_cookies = self.attached_cookies_netscape.is_some();
        let has_capture_headers = self.attached_headers_count > 0;
        let attached_badge = (has_capture_cookies || has_capture_headers).then(|| {
            h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .when(has_capture_headers, |el| {
                    el.child(
                        Tag::primary()
                            .small()
                            .child(i18n::save::attached_headers(l, self.attached_headers_count)),
                    )
                })
                .when_some(self.attached_cookies_netscape.as_ref(), |el, (_, count)| {
                    el.child(
                        Tag::primary()
                            .small()
                            .child(i18n::save::attached_browser_cookies(l, *count)),
                    )
                })
                .child(
                    Button::new("clear-attached-capture")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(LucideIcon::Trash))
                        .accessibility_label(i18n::save::clear_attached_a11y(l))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.attached_headers_count = 0;
                            this.attached_cookies_netscape = None;
                            let default_headers =
                                format_headers_lines(&cx.global::<SettingsGlobal>().0.headers);
                            this.headers_error = parse_headers_lines(&default_headers).err();
                            this.headers_input
                                .update(cx, |s, cx| s.set_value(default_headers, window, cx));
                            cx.notify();
                        })),
                )
        });

        let headers_error = self.headers_error.clone();
        let paste_btn = input_paste_button(
            "paste-save-url-btn",
            false,
            cx,
            cx.listener(|this, _, window, cx| {
                this.paste_url_from_clipboard(window, cx);
            }),
        );

        let options_fields = v_flex()
            .w_full()
            .min_w_0()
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
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse_cookies_file(window, cx);
                                    })),
                            ),
                        cx,
                    )),
            )
            .child(headers_field(
                &self.headers_input,
                "save-headers-error",
                headers_error.clone(),
                window,
                cx,
            ))
            .into_any_element();

        let options_section = collapsible_section(
            i18n::common::extra_options(l),
            "save-options-toggle",
            "save-options-collapsible",
            self.options_open,
            cx.listener(|this, _, _, cx| {
                this.options_open = !this.options_open;
                cx.notify();
            }),
            options_fields,
            cx,
        );

        GroupBox::new()
            .fill()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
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
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse_playlist_file(window, cx);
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
                                    .disabled(self.loading_playlist || headers_error.is_some())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.load_playlist(window, cx);
                                    })),
                            ),
                    )
                    .when_some(attached_badge, |this, badge| this.child(badge))
                    .when_some(self.load_error.as_ref(), |this, err| {
                        this.child(
                            Alert::error("save-load-error", err.clone()).with_size(Size::Small),
                        )
                    })
                    .child(options_section),
            )
            .into_any_element()
    }
}
