use std::path::PathBuf;

use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement, Render,
    Styled, Subscription, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _,
        WindowExt as _,
        alert::Alert,
        button::Button,
        h_flex,
        input::{Input, InputEvent, InputState, NumberInput, TextareaState},
        notification::Notification,
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use super::{
    AppSettings, SettingsGlobal,
    controls::{
        path_to_string, render_browse_control, render_open_dir_button, render_setting_control,
        setting_group, setting_row,
    },
    data_dir_path, default_download_dir, format_headers_lines, parse_headers_lines,
    update_and_save_settings,
};
use crate::widgets::{multiline_textarea, page_header};

pub struct SettingsView {
    download_dir_input: Entity<InputState>,
    data_dir_input: Entity<InputState>,
    ffmpeg_path_input: Entity<InputState>,
    proxy_input: Entity<InputState>,
    threads_input: Entity<InputState>,
    retries_input: Entity<InputState>,
    max_concurrent_input: Entity<InputState>,
    widevine_device_input: Entity<InputState>,
    playready_device_input: Entity<InputState>,
    default_cookies_input: Entity<InputState>,
    default_headers_input: Entity<TextareaState>,
    headers_error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial = cx.global::<SettingsGlobal>().0.clone();
        let mut subscriptions = Vec::new();

        subscriptions.push(cx.observe_global::<SettingsGlobal>(|_, cx| {
            cx.notify();
        }));

        let download_dir_input = Self::required_text_input(
            window,
            cx,
            "Select destination folder",
            initial.download_dir.display().to_string(),
            || default_download_dir().display().to_string(),
            |s, val| {
                s.download_dir = PathBuf::from(val);
            },
            &mut subscriptions,
        );

        let data_dir_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(data_dir_path().display().to_string())
        });

        let initial_ffmpeg = initial
            .ffmpeg_path
            .as_ref()
            .filter(|p| !p.as_os_str().is_empty())
            .cloned()
            .or_else(|| initial.resolved_ffmpeg())
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let ffmpeg_path_input =
            Self::ffmpeg_text_input(window, cx, initial_ffmpeg, &mut subscriptions);

        let proxy_input = Self::optional_text_input(
            window,
            cx,
            "http://127.0.0.1:8080 or socks5://127.0.0.1:1080",
            initial.proxy.clone().unwrap_or_default(),
            |s, val| s.proxy = val,
            &mut subscriptions,
        );

        let threads_input = Self::number_setting_input(
            window,
            cx,
            1.0,
            16.0,
            initial.threads,
            |s, val| s.threads = val,
            &mut subscriptions,
        );

        let retries_input = Self::number_setting_input(
            window,
            cx,
            1.0,
            20.0,
            initial.retries,
            |s, val| s.retries = val,
            &mut subscriptions,
        );

        let max_concurrent_input = Self::number_setting_input(
            window,
            cx,
            1.0,
            5.0,
            initial.max_concurrent_downloads,
            |s, val| s.max_concurrent_downloads = val,
            &mut subscriptions,
        );

        let widevine_device_input = Self::optional_text_input(
            window,
            cx,
            "Path to device.wvd",
            path_to_string(initial.widevine_device.as_ref()),
            |s, val| s.widevine_device = val.map(PathBuf::from),
            &mut subscriptions,
        );

        let playready_device_input = Self::optional_text_input(
            window,
            cx,
            "Path to device.prd",
            path_to_string(initial.playready_device.as_ref()),
            |s, val| s.playready_device = val.map(PathBuf::from),
            &mut subscriptions,
        );

        let default_cookies_input = Self::optional_text_input(
            window,
            cx,
            "Path to Netscape cookies.txt",
            path_to_string(initial.defaults.cookies_file.as_ref()),
            |s, val| s.defaults.cookies_file = val.map(PathBuf::from),
            &mut subscriptions,
        );

        let default_headers_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder("Key: Value (one per line)")
                .default_value(format_headers_lines(&initial.defaults.headers))
        });
        let headers_sub = cx.subscribe_in(
            &default_headers_input,
            window,
            |this, input, event: &InputEvent, _window, cx| match event {
                InputEvent::Change => {
                    let raw = input.read(cx).value().to_string();
                    match parse_headers_lines(&raw) {
                        Ok(parsed) => {
                            this.headers_error = None;
                            let _ = update_and_save_settings(cx, |s| s.defaults.headers = parsed);
                            cx.notify();
                        }
                        Err(err) => {
                            this.headers_error = Some(err);
                            cx.notify();
                        }
                    }
                }
                InputEvent::Blur => {
                    let raw = input.read(cx).value().to_string();
                    if let Err(err) = parse_headers_lines(&raw) {
                        this.headers_error = Some(err);
                        cx.notify();
                    }
                }
                _ => {}
            },
        );
        subscriptions.push(headers_sub);

        Self {
            download_dir_input,
            data_dir_input,
            ffmpeg_path_input,
            proxy_input,
            threads_input,
            retries_input,
            max_concurrent_input,
            widevine_device_input,
            playready_device_input,
            default_cookies_input,
            default_headers_input,
            headers_error: None,
            _subscriptions: subscriptions,
        }
    }

    fn reset_to_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let defaults = AppSettings::default();
        self.headers_error = None;
        let _ = update_and_save_settings(cx, |s| *s = defaults.clone());

        self.download_dir_input.update(cx, |inp, cx| {
            inp.set_value(defaults.download_dir.display().to_string(), window, cx);
        });
        self.ffmpeg_path_input.update(cx, |inp, cx| {
            inp.set_value(
                defaults
                    .resolved_ffmpeg()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
                window,
                cx,
            );
        });
        self.proxy_input.update(cx, |inp, cx| {
            inp.set_value(defaults.proxy.clone().unwrap_or_default(), window, cx);
        });
        self.threads_input.update(cx, |inp, cx| {
            inp.set_value(defaults.threads.to_string(), window, cx);
        });
        self.retries_input.update(cx, |inp, cx| {
            inp.set_value(defaults.retries.to_string(), window, cx);
        });
        self.max_concurrent_input.update(cx, |inp, cx| {
            inp.set_value(defaults.max_concurrent_downloads.to_string(), window, cx);
        });
        self.widevine_device_input.update(cx, |inp, cx| {
            inp.set_value(
                path_to_string(defaults.widevine_device.as_ref()),
                window,
                cx,
            );
        });
        self.playready_device_input.update(cx, |inp, cx| {
            inp.set_value(
                path_to_string(defaults.playready_device.as_ref()),
                window,
                cx,
            );
        });
        self.default_cookies_input.update(cx, |inp, cx| {
            inp.set_value(
                path_to_string(defaults.defaults.cookies_file.as_ref()),
                window,
                cx,
            );
        });
        self.default_headers_input.update(cx, |inp, cx| {
            inp.set_value(format_headers_lines(&defaults.defaults.headers), window, cx);
        });

        window.push_notification(Notification::info("Restored default settings."), cx);
        cx.notify();
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<SettingsGlobal>().0.clone();
        let is_default = settings == AppSettings::default() && self.headers_error.is_none();

        let custom_ffmpeg_missing = settings
            .ffmpeg_path
            .as_ref()
            .is_some_and(|p| !p.as_os_str().is_empty() && !p.exists());
        let ffmpeg_desc = if custom_ffmpeg_missing {
            if vsd::find_ffmpeg().is_some() {
                "Custom executable not found; falling back to ffmpeg from system PATH."
            } else {
                "Custom executable not found, and ffmpeg is missing from system PATH."
            }
        } else {
            "Path to ffmpeg used for muxing streams. Clear to restore system PATH detection."
        };

        let reset_btn = Button::new("settings-reset-defaults")
            .outline()
            .small()
            .icon(Icon::new(LucideIcon::RotateCcw))
            .label("Reset Defaults")
            .disabled(is_default)
            .on_click(cx.listener(|this, _, window, cx| {
                this.reset_to_defaults(window, cx);
            }))
            .into_any_element();

        let content = v_flex()
            .id("settings-view-scroll")
            .size_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p_6()
            .gap_5()
            .child(page_header(
                "Settings",
                "Download paths, concurrency limits, network defaults, and DRM devices.",
                Some(reset_btn),
                cx,
            ))
            .child(setting_group(
                "Storage & Tools",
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
                        Some("Saved videos are placed here. Unmuxed streams and temporary files use a subfolder inside it."),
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
                        render_browse_control(
                            "ffmpeg-path",
                            &self.ffmpeg_path_input,
                            "Select ffmpeg Executable",
                            false,
                            |s, p| s.ffmpeg_path = Some(p),
                            None,
                        ),
                        cx,
                    ),
                ],
                cx,
            ))
            .child(setting_group(
                "Download Engine",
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
            ))
            .child(setting_group(
                "Network & Request Defaults",
                vec![
                    setting_row(
                        LucideIcon::Globe,
                        "Proxy URL",
                        Some("Global proxy applied across playlist fetching, stream capture, and license requests."),
                        render_setting_control(
                            Input::new(&self.proxy_input).cleanable(true).small(),
                            None,
                        ),
                        cx,
                    ),
                    setting_row(
                        LucideIcon::Cookie,
                        "Default Cookies File",
                        Some("Netscape cookies file preloaded across network requests and browser capture."),
                        render_browse_control(
                            "default-cookies",
                            &self.default_cookies_input,
                            "Select Default Netscape cookies.txt",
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
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_medium()
                                                .child("Default HTTP Headers"),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Custom headers preloaded into requests, one Key: Value pair per line."),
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
            ))
            .child(setting_group(
                "DRM Devices",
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
            ));

        v_flex().size_full().flex_1().min_h_0().child(content)
    }
}
