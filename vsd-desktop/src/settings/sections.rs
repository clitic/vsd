use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _,
        alert::Alert,
        h_flex,
        input::{Input, NumberInput},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use super::{
    SettingsGlobal, SettingsView,
    controls::{
        render_browse_control, render_browse_control_with_after, render_open_dir_button,
        render_setting_control, setting_row,
    },
    data_dir_path,
};
use crate::widgets::{grouped_card, multiline_textarea};

impl SettingsView {
    pub(super) fn render_storage_group(&self, cx: &mut Context<Self>) -> AnyElement {
        let ffmpeg_desc = if self.custom_ffmpeg_missing {
            if self.auto_ffmpeg_path.is_some() {
                "Custom executable not found; falling back to ffmpeg from system PATH."
            } else {
                "Custom executable not found, and ffmpeg is missing from system PATH."
            }
        } else {
            "Path to ffmpeg used for muxing streams. Clear to restore system PATH detection."
        };

        grouped_card(
            Some("Storage & Tools"),
            vec![
                setting_row(
                    LucideIcon::Database,
                    "Data Directory",
                    Some("Application settings and download history are stored here."),
                    render_setting_control(
                        Input::new(&self.data_dir_input)
                            .readonly(true)
                            .small()
                            .suffix(render_open_dir_button(
                                "settings-open-data-dir",
                                "Open data directory",
                                |_| data_dir_path(),
                            )),
                        None,
                    ),
                    cx,
                ),
                setting_row(
                    LucideIcon::HardDrive,
                    "Download Directory",
                    Some(
                        "Saved videos are placed here. Unmuxed streams and temporary files use a subfolder inside it.",
                    ),
                    render_browse_control(
                        "download-dir",
                        &self.download_dir_input,
                        "Select Downloads Directory",
                        true,
                        |s, p| s.download_dir = p,
                        Some(render_open_dir_button(
                            "settings-open-download-dir",
                            "Open download directory",
                            |cx| cx.global::<SettingsGlobal>().0.effective_download_dir(),
                        )),
                    ),
                    cx,
                ),
                setting_row(
                    LucideIcon::Clapperboard,
                    "ffmpeg Path",
                    Some(ffmpeg_desc),
                    render_browse_control_with_after(
                        "ffmpeg-path",
                        &self.ffmpeg_path_input,
                        "Select ffmpeg Executable",
                        false,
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
                    ),
                    cx,
                ),
            ],
            cx,
        )
    }

    pub(super) fn render_engine_group(&self, cx: &App) -> AnyElement {
        grouped_card(
            Some("Download Engine"),
            vec![
                setting_row(
                    LucideIcon::Layers,
                    "Concurrent Downloads",
                    Some("Number of queued downloads allowed to run at the same time."),
                    div()
                        .w(px(140.))
                        .child(NumberInput::new(&self.max_concurrent_input).small())
                        .into_any_element(),
                    cx,
                ),
                setting_row(
                    LucideIcon::Gauge,
                    "Download Threads",
                    Some("Parallel connections used to fetch segments for each stream."),
                    div()
                        .w(px(140.))
                        .child(NumberInput::new(&self.threads_input).small())
                        .into_any_element(),
                    cx,
                ),
                setting_row(
                    LucideIcon::RefreshCw,
                    "Segment Retries",
                    Some("Retry attempts for failed or timed-out segment requests."),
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
        grouped_card(
            Some("Network & Request Defaults"),
            vec![
                setting_row(
                    LucideIcon::Globe,
                    "Proxy URL",
                    Some(
                        "Global proxy applied across playlist fetching, stream capture, and license requests.",
                    ),
                    render_setting_control(
                        Input::new(&self.proxy_input).cleanable(true).small(),
                        None,
                    ),
                    cx,
                ),
                setting_row(
                    LucideIcon::Cookie,
                    "Cookies File",
                    Some(
                        "Netscape cookies file used by default across network requests and browser capture.",
                    ),
                    render_browse_control(
                        "default-cookies",
                        &self.default_cookies_input,
                        "Select Netscape cookies.txt",
                        false,
                        |s, p| s.defaults.cookies_file = Some(p),
                        None,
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
                                    .child(div().text_sm().font_medium().child("HTTP Headers")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Custom headers sent by default with requests."),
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
        grouped_card(
            Some("DRM Devices"),
            vec![
                setting_row(
                    LucideIcon::KeyRound,
                    "Widevine Device (.wvd)",
                    Some("Local Widevine CDM device file used when requesting license keys."),
                    render_browse_control(
                        "wvd-device",
                        &self.widevine_device_input,
                        "Select Widevine .wvd Device File",
                        false,
                        |s, p| s.widevine_device = Some(p),
                        None,
                    ),
                    cx,
                ),
                setting_row(
                    LucideIcon::KeyRound,
                    "PlayReady Device (.prd)",
                    Some("Local PlayReady CDM device file used when requesting license keys."),
                    render_browse_control(
                        "prd-device",
                        &self.playready_device_input,
                        "Select PlayReady .prd Device File",
                        false,
                        |s, p| s.playready_device = Some(p),
                        None,
                    ),
                    cx,
                ),
            ],
            cx,
        )
    }
}
