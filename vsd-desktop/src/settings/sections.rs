use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Side, Sizable as _, Size, StyledExt as _,
        alert::Alert,
        button::Button,
        h_flex,
        input::{Input, NumberInput},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use super::{
    SettingsGlobal, SettingsView,
    controls::{
        BrowseSpec, render_browse_control, render_browse_control_with_after,
        render_open_dir_button, render_setting_control, setting_row,
    },
    data_dir_path, update_and_save_settings,
};
use crate::{
    i18n::{self, Language, lang},
    widgets::{grouped_card, multiline_textarea},
};

impl SettingsView {
    pub(super) fn render_general_group(&self, cx: &App) -> AnyElement {
        let l = lang(cx);
        let control = div()
            .w(px(160.))
            .child(
                Button::new("settings-language-select")
                    .outline()
                    .small()
                    .w_full()
                    .label(l.display_name())
                    .dropdown_caret(true)
                    .accessibility_label(i18n::settings_language_title(l))
                    .dropdown_menu(move |mut menu, _, _| {
                        menu = menu.min_w(px(160.)).check_side(Side::Right);
                        for option in Language::ALL {
                            menu = menu.item(
                                PopupMenuItem::new(option.display_name())
                                    .checked(option == l)
                                    .on_click(move |_, _, cx| {
                                        let _ = update_and_save_settings(cx, |s| {
                                            s.language = option;
                                        });
                                    }),
                            );
                        }
                        menu
                    }),
            )
            .into_any_element();

        grouped_card(
            Some(i18n::settings_group_general(l)),
            vec![setting_row(
                LucideIcon::Languages,
                i18n::settings_language_title(l),
                Some(i18n::settings_language_desc(l)),
                control,
                cx,
            )],
            cx,
        )
    }

    pub(super) fn render_storage_group(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = lang(cx);
        let ffmpeg_desc = if self.custom_ffmpeg_missing {
            if self.auto_ffmpeg_path.is_some() {
                i18n::settings_ffmpeg_desc_fallback(l)
            } else {
                i18n::settings_ffmpeg_desc_missing(l)
            }
        } else {
            i18n::settings_ffmpeg_desc_default(l)
        };

        grouped_card(
            Some(i18n::settings_group_storage(l)),
            vec![
                setting_row(
                    LucideIcon::Database,
                    i18n::settings_data_dir_title(l),
                    Some(i18n::settings_data_dir_desc(l)),
                    render_setting_control(
                        Input::new(&self.data_dir_input)
                            .readonly(true)
                            .small()
                            .suffix(render_open_dir_button(
                                "settings-open-data-dir",
                                i18n::settings_open_data_dir_a11y(l),
                                |_| data_dir_path(),
                            )),
                        None,
                    ),
                    cx,
                ),
                setting_row(
                    LucideIcon::HardDrive,
                    i18n::settings_download_dir_title(l),
                    Some(i18n::settings_download_dir_desc(l)),
                    render_browse_control(
                        BrowseSpec {
                            id: "download-dir",
                            title: i18n::settings_pick_download_dir(l),
                            pick_directories: true,
                        },
                        &self.download_dir_input,
                        |s, p| s.download_dir = p,
                        Some(render_open_dir_button(
                            "settings-open-download-dir",
                            i18n::settings_open_download_dir_a11y(l),
                            |cx| cx.global::<SettingsGlobal>().0.effective_download_dir(),
                        )),
                        cx,
                    ),
                    cx,
                ),
                setting_row(
                    LucideIcon::Clapperboard,
                    i18n::settings_ffmpeg_title(l),
                    Some(ffmpeg_desc),
                    render_browse_control_with_after(
                        BrowseSpec {
                            id: "ffmpeg-path",
                            title: i18n::settings_pick_ffmpeg(l),
                            pick_directories: false,
                        },
                        &self.ffmpeg_path_input,
                        |s, p| s.ffmpeg_path = Some(p),
                        None,
                        Some({
                            let entity = cx.entity().downgrade();
                            move |cx: &mut App| {
                                let _ = entity.update(cx, |this, cx| {
                                    this.refresh_ffmpeg_status(cx);
                                    cx.notify();
                                });
                            }
                        }),
                        cx,
                    ),
                    cx,
                ),
            ],
            cx,
        )
    }

    pub(super) fn render_engine_group(&self, cx: &App) -> AnyElement {
        let l = lang(cx);
        grouped_card(
            Some(i18n::settings_group_engine(l)),
            vec![
                setting_row(
                    LucideIcon::Layers,
                    i18n::settings_concurrent_title(l),
                    Some(i18n::settings_concurrent_desc(l)),
                    div()
                        .w(px(140.))
                        .child(NumberInput::new(&self.max_concurrent_input).small())
                        .into_any_element(),
                    cx,
                ),
                setting_row(
                    LucideIcon::Gauge,
                    i18n::settings_threads_title(l),
                    Some(i18n::settings_threads_desc(l)),
                    div()
                        .w(px(140.))
                        .child(NumberInput::new(&self.threads_input).small())
                        .into_any_element(),
                    cx,
                ),
                setting_row(
                    LucideIcon::RefreshCw,
                    i18n::settings_retries_title(l),
                    Some(i18n::settings_retries_desc(l)),
                    div()
                        .w(px(140.))
                        .child(NumberInput::new(&self.retries_input).small())
                        .into_any_element(),
                    cx,
                ),
            ],
            cx,
        )
    }

    pub(super) fn render_network_group(&self, window: &Window, cx: &App) -> AnyElement {
        let l = lang(cx);
        grouped_card(
            Some(i18n::settings_group_network(l)),
            vec![
                setting_row(
                    LucideIcon::Globe,
                    i18n::settings_proxy_title(l),
                    Some(i18n::settings_proxy_desc(l)),
                    render_setting_control(
                        Input::new(&self.proxy_input).cleanable(true).small(),
                        None,
                    ),
                    cx,
                ),
                setting_row(
                    LucideIcon::Cookie,
                    i18n::cookies_file(l),
                    Some(i18n::settings_cookies_desc(l)),
                    render_browse_control(
                        BrowseSpec {
                            id: "default-cookies",
                            title: i18n::pick_cookies_prompt(l),
                            pick_directories: false,
                        },
                        &self.default_cookies_input,
                        |s, p| s.cookies_path = Some(p),
                        None,
                        cx,
                    ),
                    cx,
                ),
                h_flex()
                    .w_full()
                    .items_start()
                    .justify_between()
                    .gap_6()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(LucideIcon::List)
                                            .small()
                                            .text_color(cx.theme().muted_foreground),
                                    )
                                    .child(
                                        div().text_sm().font_medium().child(i18n::http_headers(l)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(i18n::settings_headers_desc(l)),
                            )
                            .when_some(self.headers_error.as_ref(), |el, err| {
                                el.child(
                                    div().pt_1p5().child(
                                        Alert::error("settings-headers-error", err.clone())
                                            .with_size(Size::Small),
                                    ),
                                )
                            }),
                    )
                    .child(render_setting_control(
                        multiline_textarea(&self.default_headers_input, false, window, cx),
                        None,
                    ))
                    .into_any_element(),
            ],
            cx,
        )
    }

    pub(super) fn render_drm_group(&self, cx: &App) -> AnyElement {
        let l = lang(cx);
        grouped_card(
            Some(i18n::settings_group_drm(l)),
            vec![
                setting_row(
                    LucideIcon::KeyRound,
                    i18n::settings_wvd_title(l),
                    Some(i18n::settings_wvd_desc(l)),
                    render_browse_control(
                        BrowseSpec {
                            id: "wvd-device",
                            title: i18n::settings_pick_wvd(l),
                            pick_directories: false,
                        },
                        &self.widevine_device_input,
                        |s, p| s.widevine_device = Some(p),
                        None,
                        cx,
                    ),
                    cx,
                ),
                setting_row(
                    LucideIcon::KeyRound,
                    i18n::settings_prd_title(l),
                    Some(i18n::settings_prd_desc(l)),
                    render_browse_control(
                        BrowseSpec {
                            id: "prd-device",
                            title: i18n::settings_pick_prd(l),
                            pick_directories: false,
                        },
                        &self.playready_device_input,
                        |s, p| s.playready_device = Some(p),
                        None,
                        cx,
                    ),
                    cx,
                ),
            ],
            cx,
        )
    }
}
