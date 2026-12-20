use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        Side, Sizable as _, Size,
        alert::Alert,
        button::Button,
        input::{Input, NumberInput},
        menu::{DropdownMenu as _, PopupMenuItem},
    },
    div, px,
};

use super::{
    SettingsView,
    controls::{
        render_browse_control, render_open_dir_button, render_setting_control, setting_row,
        setting_row_with_extra,
    },
};
use crate::{
    core::settings::{SettingsGlobal, active_language, data_dir_path, update_and_save_settings},
    i18n::{self, Language},
    ui::widgets::{grouped_card, multiline_textarea},
};

impl SettingsView {
    pub(super) fn render_general_group(&self, cx: &App) -> AnyElement {
        let l = active_language(cx);
        let control = div()
            .w(px(160.))
            .child(
                Button::new("settings-language-select")
                    .outline()
                    .small()
                    .w_full()
                    .label(l.display_name())
                    .dropdown_caret(true)
                    .accessibility_label(i18n::settings::language_title(l))
                    .dropdown_menu(move |mut menu, _, _| {
                        menu = menu.min_w(px(160.)).check_side(Side::Right);
                        for option in Language::ALL {
                            menu = menu.item(
                                PopupMenuItem::new(option.display_name())
                                    .checked(option == l)
                                    .on_click(move |_, _, cx| {
                                        let _ =
                                            update_and_save_settings(cx, |s| s.language = option);
                                    }),
                            );
                        }
                        menu
                    }),
            )
            .into_any_element();

        grouped_card(
            Some(i18n::settings::group_general(l)),
            vec![setting_row(
                LucideIcon::Languages,
                i18n::settings::language_title(l),
                Some(i18n::settings::language_desc(l)),
                control,
                cx,
            )],
            cx,
        )
    }

    pub(super) fn render_storage_group(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = active_language(cx);
        let ffmpeg_desc = if self.custom_ffmpeg_missing {
            if self.auto_ffmpeg_path.is_some() {
                i18n::settings::ffmpeg_desc_fallback(l)
            } else {
                i18n::settings::ffmpeg_desc_missing(l)
            }
        } else {
            i18n::settings::ffmpeg_desc_default(l)
        };
        let entity = cx.entity().downgrade();

        grouped_card(
            Some(i18n::settings::group_storage(l)),
            vec![
                setting_row(
                    LucideIcon::Database,
                    i18n::settings::data_dir_title(l),
                    Some(i18n::settings::data_dir_desc(l)),
                    render_setting_control(
                        Input::new(&self.data_dir_input)
                            .readonly(true)
                            .small()
                            .suffix(render_open_dir_button(
                                "settings-open-data-dir",
                                i18n::settings::open_data_dir_a11y(l),
                                |_| data_dir_path(),
                            )),
                        None,
                    ),
                    cx,
                ),
                setting_row(
                    LucideIcon::HardDrive,
                    i18n::settings::download_dir_title(l),
                    Some(i18n::settings::download_dir_desc(l)),
                    render_browse_control(
                        "download-dir",
                        i18n::settings::pick_download_dir(l),
                        true,
                        &self.download_dir_input,
                        |s, p| s.download_dir = p,
                        Some(render_open_dir_button(
                            "settings-open-download-dir",
                            i18n::settings::open_download_dir_a11y(l),
                            |cx| cx.global::<SettingsGlobal>().0.effective_download_dir(),
                        )),
                        None::<fn(&mut App)>,
                        cx,
                    ),
                    cx,
                ),
                setting_row(
                    LucideIcon::Clapperboard,
                    i18n::settings::ffmpeg_title(l),
                    Some(ffmpeg_desc),
                    render_browse_control(
                        "ffmpeg-path",
                        i18n::settings::pick_ffmpeg(l),
                        false,
                        &self.ffmpeg_path_input,
                        |s, p| s.ffmpeg_path = Some(p),
                        None,
                        Some(move |cx: &mut App| {
                            let _ = entity.update(cx, |this, cx| {
                                this.refresh_ffmpeg_status(cx);
                                cx.notify();
                            });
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
        let l = active_language(cx);
        let rows = [
            (
                LucideIcon::Layers,
                i18n::settings::concurrent_title(l),
                i18n::settings::concurrent_desc(l),
                &self.max_concurrent_input,
            ),
            (
                LucideIcon::Gauge,
                i18n::settings::threads_title(l),
                i18n::settings::threads_desc(l),
                &self.threads_input,
            ),
            (
                LucideIcon::RefreshCw,
                i18n::settings::retries_title(l),
                i18n::settings::retries_desc(l),
                &self.retries_input,
            ),
        ]
        .into_iter()
        .map(|(icon, title, desc, input)| {
            setting_row(
                icon,
                title,
                Some(desc),
                div()
                    .w(px(140.))
                    .child(NumberInput::new(input).small())
                    .into_any_element(),
                cx,
            )
        })
        .collect();
        grouped_card(Some(i18n::settings::group_engine(l)), rows, cx)
    }

    pub(super) fn render_network_group(&self, window: &Window, cx: &App) -> AnyElement {
        let l = active_language(cx);
        let headers_alert = self.headers_error.as_ref().map(|err| {
            div()
                .pt_1p5()
                .child(Alert::error("settings-headers-error", err.clone()).with_size(Size::Small))
                .into_any_element()
        });

        grouped_card(
            Some(i18n::settings::group_network(l)),
            vec![
                setting_row(
                    LucideIcon::Globe,
                    i18n::settings::proxy_title(l),
                    Some(i18n::settings::proxy_desc(l)),
                    render_setting_control(
                        Input::new(&self.proxy_input).cleanable(true).small(),
                        None,
                    ),
                    cx,
                ),
                setting_row(
                    LucideIcon::Cookie,
                    i18n::common::cookies_file(l),
                    Some(i18n::settings::cookies_desc(l)),
                    render_browse_control(
                        "default-cookies",
                        i18n::common::pick_cookies_prompt(l),
                        false,
                        &self.default_cookies_input,
                        |s, p| s.cookies_path = Some(p),
                        None,
                        None::<fn(&mut App)>,
                        cx,
                    ),
                    cx,
                ),
                setting_row_with_extra(
                    LucideIcon::List,
                    i18n::common::http_headers(l),
                    Some(i18n::settings::headers_desc(l)),
                    headers_alert,
                    true,
                    render_setting_control(
                        multiline_textarea(&self.default_headers_input, false, window, cx),
                        None,
                    ),
                    cx,
                ),
            ],
            cx,
        )
    }

    pub(super) fn render_drm_group(&self, cx: &App) -> AnyElement {
        let l = active_language(cx);
        grouped_card(
            Some(i18n::settings::group_drm(l)),
            vec![
                setting_row(
                    LucideIcon::KeyRound,
                    i18n::settings::wvd_title(l),
                    Some(i18n::settings::wvd_desc(l)),
                    render_browse_control(
                        "wvd-device",
                        i18n::settings::pick_wvd(l),
                        false,
                        &self.widevine_device_input,
                        |s, p| s.widevine_device = Some(p),
                        None,
                        None::<fn(&mut App)>,
                        cx,
                    ),
                    cx,
                ),
                setting_row(
                    LucideIcon::KeyRound,
                    i18n::settings::prd_title(l),
                    Some(i18n::settings::prd_desc(l)),
                    render_browse_control(
                        "prd-device",
                        i18n::settings::pick_prd(l),
                        false,
                        &self.playready_device_input,
                        |s, p| s.playready_device = Some(p),
                        None,
                        None::<fn(&mut App)>,
                        cx,
                    ),
                    cx,
                ),
            ],
            cx,
        )
    }
}
