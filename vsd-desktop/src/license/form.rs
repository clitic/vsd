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
        switch::Switch,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use super::LicenseView;
use crate::{
    drm::DrmSystem,
    i18n::{self, lang},
    widgets::{
        card_title, collapsible_section, field_label, headers_field, input_paste_button, pick_path,
    },
};

impl LicenseView {
    fn render_drm_provider_card(&self, system: DrmSystem, cx: &mut Context<Self>) -> AnyElement {
        let l = lang(cx);
        let is_wv = system == DrmSystem::Widevine;
        let (
            card_id,
            title,
            switch_id,
            paste_id,
            browse_id,
            url_label,
            device_label,
            file_prompt,
            enabled,
            url_input,
            device_input,
        ) = if is_wv {
            (
                "lic-wv-card",
                "Widevine",
                "lic-enable-wv",
                "paste-license-wv-url-btn",
                "lic-browse-wvd",
                i18n::license_wv_url_label(l),
                i18n::license_wv_device_label(l),
                i18n::license_pick_wvd(l),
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
                i18n::license_pr_url_label(l),
                i18n::license_pr_device_label(l),
                i18n::license_pick_prd(l),
                self.enable_playready,
                &self.pr_url_input,
                &self.pr_device_input,
            )
        };
        let url_target = url_input.clone();
        let paste_btn = input_paste_button(
            paste_id,
            !enabled,
            cx,
            cx.listener(move |this, _, window, cx| {
                this.paste_into(&url_target, window, cx);
            }),
        );
        let dev_target = device_input.clone();

        GroupBox::new()
            .id(card_id)
            .fill()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .child(card_title(title, cx))
                            .child(
                                Switch::new(switch_id)
                                    .checked(enabled)
                                    .accessibility_label(i18n::license_enable_a11y(l, title))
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
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1()
                            .child(field_label(url_label, cx))
                            .child(
                                Input::new(url_input)
                                    .small()
                                    .disabled(!enabled)
                                    .suffix(paste_btn),
                            ),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1()
                            .child(field_label(device_label, cx))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            Input::new(device_input)
                                                .cleanable(enabled)
                                                .disabled(!enabled)
                                                .small(),
                                        ),
                                    )
                                    .child(
                                        Button::new(browse_id)
                                            .outline()
                                            .small()
                                            .label(i18n::browse(l))
                                            .disabled(!enabled)
                                            .on_click(cx.listener(move |_, _, window, cx| {
                                                let target = dev_target.clone();
                                                pick_path(
                                                    file_prompt,
                                                    false,
                                                    window,
                                                    cx,
                                                    move |path, window, cx| {
                                                        target.update(cx, |s, cx| {
                                                            s.set_value(
                                                                path.display().to_string(),
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                    },
                                                );
                                            })),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_form(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let l = lang(cx);
        let input_source = self.input_source.clone();
        let source_target = self.input_source.clone();
        let source_paste_btn = input_paste_button(
            "paste-license-source-btn",
            false,
            cx,
            cx.listener(move |this, _, window, cx| {
                this.paste_into(&source_target, window, cx);
            }),
        );

        let headers_error = self.headers_error.clone();
        let wv_card = self.render_drm_provider_card(DrmSystem::Widevine, cx);
        let pr_card = self.render_drm_provider_card(DrmSystem::PlayReady, cx);

        let options_content = v_flex()
            .w_full()
            .min_w_0()
            .pt_3()
            .child(headers_field(
                &self.headers_input,
                "lic-headers-error",
                headers_error.clone(),
                window,
                cx,
            ))
            .into_any_element();

        let options_section = collapsible_section(
            i18n::extra_options(l),
            "lic-options-toggle",
            "lic-options-collapsible",
            self.options_open,
            cx.listener(|this, _, _, cx| {
                this.options_open = !this.options_open;
                cx.notify();
            }),
            options_content,
            cx,
        );

        let source_card = GroupBox::new().id("lic-source-card").fill().child(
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
                                .child(Input::new(&self.input_source).suffix(source_paste_btn)),
                        )
                        .child(
                            Button::new("lic-browse-input")
                                .outline()
                                .icon(Icon::new(LucideIcon::FolderOpen))
                                .label(i18n::browse(l))
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    let target = input_source.clone();
                                    pick_path(
                                        i18n::license_pick_input(lang(cx)),
                                        false,
                                        window,
                                        cx,
                                        move |path, window, cx| {
                                            target.update(cx, |s, cx| {
                                                s.set_value(path.display().to_string(), window, cx);
                                            });
                                        },
                                    );
                                })),
                        )
                        .child(
                            Button::new("lic-submit-btn")
                                .primary()
                                .icon(Icon::new(LucideIcon::KeyRound))
                                .label(if self.requesting {
                                    i18n::license_requesting_keys(l)
                                } else {
                                    i18n::license_request_keys(l)
                                })
                                .loading(self.requesting)
                                .disabled(self.requesting || headers_error.is_some())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_license_request(window, cx);
                                })),
                        ),
                )
                .when_some(self.error_message.as_ref(), |el, err| {
                    el.child(Alert::error("lic-error-alert", err.clone()).with_size(Size::Small))
                })
                .child(options_section),
        );

        let drm_cards_row = h_flex()
            .w_full()
            .min_w_0()
            .gap_5()
            .items_start()
            .child(div().flex_1().min_w_0().child(wv_card))
            .child(div().flex_1().min_w_0().child(pr_card));

        v_flex()
            .w_full()
            .min_w_0()
            .gap_5()
            .child(source_card)
            .child(drm_cards_row)
            .into_any_element()
    }
}
