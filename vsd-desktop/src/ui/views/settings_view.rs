use std::path::PathBuf;

use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _,
        button::Button,
        group_box::{GroupBox, GroupBoxVariants as _},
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

use crate::{
    logic::settings::{
        AppSettings, default_download_dir, format_headers_lines, parse_headers_lines,
    },
    ui::{SettingsGlobal, update_and_save_settings, views::page_header},
};

pub struct SettingsView {
    download_dir_input: Entity<InputState>,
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

    fn optional_text_input<S>(
        window: &mut Window,
        cx: &mut Context<Self>,
        placeholder: &'static str,
        initial: String,
        mut on_change: S,
        subscriptions: &mut Vec<Subscription>,
    ) -> Entity<InputState>
    where
        S: FnMut(&mut AppSettings, Option<String>) + 'static,
    {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(initial)
        });
        let sub = cx.subscribe(&input, move |_, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let trimmed = input.read(cx).value().trim().to_string();
                let next = (!trimmed.is_empty()).then_some(trimmed);
                let _ = update_and_save_settings(cx, |s| on_change(s, next));
            }
        });
        subscriptions.push(sub);
        input
    }

    fn required_text_input<F, S>(
        window: &mut Window,
        cx: &mut Context<Self>,
        placeholder: &'static str,
        initial: String,
        fallback: F,
        mut on_change: S,
        subscriptions: &mut Vec<Subscription>,
    ) -> Entity<InputState>
    where
        F: Fn() -> String + 'static,
        S: FnMut(&mut AppSettings, String) + 'static,
    {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(initial)
        });
        let sub = cx.subscribe_in(
            &input,
            window,
            move |_, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let trimmed = input.read(cx).value().trim().to_string();
                    let next = if trimmed.is_empty() {
                        fallback()
                    } else {
                        trimmed
                    };
                    let _ = update_and_save_settings(cx, |s| on_change(s, next));
                }
                InputEvent::Blur => {
                    let trimmed = input.read(cx).value().trim().to_string();
                    if trimmed.is_empty() {
                        let def = fallback();
                        input.update(cx, |inp, cx| inp.set_value(def.clone(), window, cx));
                        let _ = update_and_save_settings(cx, |s| on_change(s, def));
                    }
                }
                _ => {}
            },
        );
        subscriptions.push(sub);
        input
    }

    fn ffmpeg_text_input(
        window: &mut Window,
        cx: &mut Context<Self>,
        initial: String,
        subscriptions: &mut Vec<Subscription>,
    ) -> Entity<InputState> {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Auto-detected from PATH, or enter executable path")
                .default_value(initial)
        });
        let sub = cx.subscribe_in(
            &input,
            window,
            move |_, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let trimmed = input.read(cx).value().trim().to_string();
                    let auto_detected = vsd::find_ffmpeg()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    let next = if trimmed.is_empty() || trimmed == auto_detected {
                        None
                    } else {
                        Some(PathBuf::from(trimmed))
                    };
                    let _ = update_and_save_settings(cx, |s| s.ffmpeg_path = next);
                }
                InputEvent::Blur => {
                    let trimmed = input.read(cx).value().trim().to_string();
                    if trimmed.is_empty() {
                        if let Some(auto_path) = vsd::find_ffmpeg() {
                            input.update(cx, |inp, cx| {
                                inp.set_value(auto_path.display().to_string(), window, cx);
                            });
                        }
                        let _ = update_and_save_settings(cx, |s| s.ffmpeg_path = None);
                    }
                }
                _ => {}
            },
        );
        subscriptions.push(sub);
        input
    }

    fn number_setting_input<S>(
        window: &mut Window,
        cx: &mut Context<Self>,
        min: f64,
        max: f64,
        initial: u8,
        mut on_change: S,
        subscriptions: &mut Vec<Subscription>,
    ) -> Entity<InputState>
    where
        S: FnMut(&mut AppSettings, u8) + 'static,
    {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(initial.to_string())
                .min(min)
                .max(max)
                .step(1.0)
        });
        let sub = cx.subscribe_in(
            &input,
            window,
            move |_, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if let Ok(parsed) = input.read(cx).value().trim().parse::<f64>() {
                        let clamped = parsed.round().clamp(min, max) as u8;
                        let _ = update_and_save_settings(cx, |s| on_change(s, clamped));
                    }
                }
                InputEvent::Blur => {
                    let fallback = initial as f64;
                    let raw = input.read(cx).value().trim().to_string();
                    let clamped = raw
                        .parse::<f64>()
                        .unwrap_or(fallback)
                        .round()
                        .clamp(min, max) as u8;
                    if raw != clamped.to_string() {
                        input.update(cx, |inp, cx| inp.set_value(clamped.to_string(), window, cx));
                    }
                    let _ = update_and_save_settings(cx, |s| on_change(s, clamped));
                }
                _ => {}
            },
        );
        subscriptions.push(sub);
        input
    }

    fn browse_path_into(
        input: Entity<InputState>,
        title: &'static str,
        pick_directories: bool,
        on_pick: impl Fn(&mut AppSettings, PathBuf) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let window_handle = window.window_handle();
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: !pick_directories,
            directories: pick_directories,
            multiple: false,
            prompt: Some(title.into()),
        });

        cx.spawn(async move |cx: &mut AsyncApp| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            cx.update(|cx| {
                let display = path.display().to_string();
                let _ = update_and_save_settings(cx, |s| on_pick(s, path));
                let _ = window_handle.update(cx, |_, window, cx| {
                    input.update(cx, |inp, cx| inp.set_value(display, window, cx));
                    window.refresh();
                });
            });
        })
        .detach();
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

fn path_to_string(path: Option<&PathBuf>) -> String {
    path.map(|p| p.display().to_string()).unwrap_or_default()
}

fn setting_row(
    title: &'static str,
    description: Option<&'static str>,
    control: AnyElement,
    cx: &App,
) -> AnyElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_6()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(div().text_sm().font_medium().child(title))
                .when_some(description, |el, desc| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(desc),
                    )
                }),
        )
        .child(control)
        .into_any_element()
}

fn setting_group(title: &'static str, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    let divider_color = cx.theme().border.opacity(0.35);
    let mut stack = v_flex().gap_3().w_full();
    for (idx, row) in rows.into_iter().enumerate() {
        if idx > 0 {
            stack = stack.child(
                div()
                    .w_full()
                    .pt_3()
                    .border_t_1()
                    .border_color(divider_color)
                    .child(row),
            );
        } else {
            stack = stack.child(row);
        }
    }

    GroupBox::new()
        .fill()
        .title(title)
        .child(stack)
        .into_any_element()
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
                        "Download Directory",
                        Some("Saved videos are placed here. Unmuxed streams and temporary files use a subfolder inside it."),
                        render_browse_control(
                            "download-dir",
                            &self.download_dir_input,
                            "Select Downloads Directory",
                            true,
                            |s, p| s.download_dir = p,
                        ),
                        cx,
                    ),
                    setting_row(
                        "ffmpeg Path",
                        Some(ffmpeg_desc),
                        render_browse_control(
                            "ffmpeg-path",
                            &self.ffmpeg_path_input,
                            "Select ffmpeg Executable",
                            false,
                            |s, p| s.ffmpeg_path = Some(p),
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
                        "Concurrent Downloads",
                        Some("Number of queued downloads allowed to run at the same time."),
                        div()
                            .w(px(140.))
                            .child(NumberInput::new(&self.max_concurrent_input).small())
                            .into_any_element(),
                        cx,
                    ),
                    setting_row(
                        "Download Threads",
                        Some("Parallel connections used to fetch segments for each stream."),
                        div()
                            .w(px(140.))
                            .child(NumberInput::new(&self.threads_input).small())
                            .into_any_element(),
                        cx,
                    ),
                    setting_row(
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
                        "Proxy URL",
                        Some("Global proxy applied across playlist fetching, stream capture, and license requests."),
                        div()
                            .w(px(400.))
                            .child(Input::new(&self.proxy_input).cleanable(true).small())
                            .into_any_element(),
                        cx,
                    ),
                    setting_row(
                        "Default Cookies File",
                        Some("Netscape cookies file preloaded across network requests and browser capture."),
                        render_browse_control(
                            "default-cookies",
                            &self.default_cookies_input,
                            "Select Default Netscape cookies.txt",
                            false,
                            |s, p| s.defaults.cookies_file = Some(p),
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
                                .child(div().text_sm().font_medium().child("Default HTTP Headers"))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Custom headers preloaded into requests, one Key: Value pair per line."),
                                )
                                .when_some(self.headers_error.as_ref(), |el, err| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().danger)
                                            .child(err.clone()),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .w(px(400.))
                                .min_w_0()
                                .child(super::multiline_textarea(
                                    &self.default_headers_input,
                                    false,
                                    window,
                                    cx,
                                )),
                        )
                        .into_any_element(),
                ],
                cx,
            ))
            .child(setting_group(
                "DRM Devices",
                vec![
                    setting_row(
                        "Widevine Device (.wvd)",
                        Some("Local Widevine CDM device file used when requesting license keys."),
                        render_browse_control(
                            "wvd-device",
                            &self.widevine_device_input,
                            "Select Widevine .wvd Device File",
                            false,
                            |s, p| s.widevine_device = Some(p),
                        ),
                        cx,
                    ),
                    setting_row(
                        "PlayReady Device (.prd)",
                        Some("Local PlayReady CDM device file used when requesting license keys."),
                        render_browse_control(
                            "prd-device",
                            &self.playready_device_input,
                            "Select PlayReady .prd Device File",
                            false,
                            |s, p| s.playready_device = Some(p),
                        ),
                        cx,
                    ),
                ],
                cx,
            ));

        v_flex().size_full().flex_1().min_h_0().child(content)
    }
}

fn render_browse_control(
    id: &'static str,
    input: &Entity<InputState>,
    browse_title: &'static str,
    pick_directories: bool,
    on_pick: fn(&mut AppSettings, PathBuf),
) -> AnyElement {
    let input_for_click = input.clone();
    h_flex()
        .gap_2()
        .w(px(400.))
        .items_center()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(input).cleanable(true).small()),
        )
        .child(
            Button::new(SharedString::from(format!("browse-{id}")))
                .outline()
                .small()
                .label("Browse\u{2026}")
                .on_click(move |_, window, cx| {
                    SettingsView::browse_path_into(
                        input_for_click.clone(),
                        browse_title,
                        pick_directories,
                        on_pick,
                        window,
                        cx,
                    );
                }),
        )
        .into_any_element()
}
