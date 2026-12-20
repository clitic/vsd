mod controls;
mod sections;

use std::path::PathBuf;

use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement,
    Render, Styled, Subscription, Window,
    assets::IconName as LucideIcon,
    component::{
        Disableable as _, Icon, Sizable as _, WindowExt as _,
        button::Button,
        input::{InputEvent, InputState, TextareaState},
        notification::Notification,
        scroll::ScrollableElement as _,
        v_flex,
    },
};

use crate::{
    core::{
        http::{format_headers_lines, parse_headers_lines},
        settings::{
            AppSettings, MAX_CONCURRENT_DOWNLOADS, MAX_RETRIES, MAX_THREADS,
            MIN_CONCURRENT_DOWNLOADS, MIN_RETRIES, MIN_THREADS, SettingsGlobal, active_language,
            data_dir_path, default_download_dir, update_and_save_settings,
        },
        util::{non_empty_path, opt_path_string},
    },
    i18n::{self, Language},
    ui::widgets::page_header,
};

pub struct SettingsView {
    default_settings: AppSettings,
    last_lang: Language,
    pub(super) auto_ffmpeg_path: Option<PathBuf>,
    pub(super) custom_ffmpeg_missing: bool,

    pub(super) download_dir_input: Entity<InputState>,
    pub(super) data_dir_input: Entity<InputState>,
    pub(super) ffmpeg_path_input: Entity<InputState>,
    pub(super) proxy_input: Entity<InputState>,
    pub(super) threads_input: Entity<InputState>,
    pub(super) retries_input: Entity<InputState>,
    pub(super) max_concurrent_input: Entity<InputState>,
    pub(super) widevine_device_input: Entity<InputState>,
    pub(super) playready_device_input: Entity<InputState>,
    pub(super) default_cookies_input: Entity<InputState>,
    pub(super) default_headers_input: Entity<TextareaState>,
    pub(super) headers_error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let default_settings = AppSettings::default();
        let initial = cx.global::<SettingsGlobal>().0.clone();
        let l = initial.language;
        let auto_ffmpeg_path = vsd::find_ffmpeg();
        let custom_ffmpeg_missing =
            non_empty_path(initial.ffmpeg_path.as_deref()).is_some_and(|p| !p.exists());
        let mut subscriptions = Vec::new();

        subscriptions.push(
            cx.observe_global_in::<SettingsGlobal>(window, |this, window, cx| {
                let settings = &cx.global::<SettingsGlobal>().0;
                if non_empty_path(settings.ffmpeg_path.as_deref()).is_none() {
                    this.custom_ffmpeg_missing = false;
                }
                let current_lang = settings.language;
                if this.last_lang != current_lang {
                    this.last_lang = current_lang;
                    this.sync_placeholders(current_lang, window, cx);
                }
                cx.notify();
            }),
        );

        let download_dir_input = Self::required_text_input(
            window,
            cx,
            i18n::settings::download_dir_placeholder(l),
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

        let initial_ffmpeg = non_empty_path(initial.ffmpeg_path.as_deref())
            .map(std::path::Path::to_path_buf)
            .or_else(|| auto_ffmpeg_path.clone())
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let ffmpeg_path_input = Self::ffmpeg_text_input(
            window,
            cx,
            i18n::settings::ffmpeg_placeholder(l),
            initial_ffmpeg,
            &mut subscriptions,
        );

        let proxy_input = Self::optional_text_input(
            window,
            cx,
            i18n::settings::proxy_placeholder(l),
            initial.proxy.clone().unwrap_or_default(),
            |s, val| s.proxy = val,
            &mut subscriptions,
        );

        let threads_input = Self::number_setting_input(
            window,
            cx,
            MIN_THREADS,
            MAX_THREADS,
            |s| s.threads,
            |s, val| s.threads = val,
            &mut subscriptions,
        );

        let retries_input = Self::number_setting_input(
            window,
            cx,
            MIN_RETRIES,
            MAX_RETRIES,
            |s| s.retries,
            |s, val| s.retries = val,
            &mut subscriptions,
        );

        let max_concurrent_input = Self::number_setting_input(
            window,
            cx,
            MIN_CONCURRENT_DOWNLOADS,
            MAX_CONCURRENT_DOWNLOADS,
            |s| s.concurrent_downloads,
            |s, val| s.concurrent_downloads = val,
            &mut subscriptions,
        );

        let widevine_device_input = Self::optional_text_input(
            window,
            cx,
            i18n::settings::wvd_placeholder(l),
            opt_path_string(initial.widevine_device.as_deref()),
            |s, val| s.widevine_device = val.map(PathBuf::from),
            &mut subscriptions,
        );

        let playready_device_input = Self::optional_text_input(
            window,
            cx,
            i18n::settings::prd_placeholder(l),
            opt_path_string(initial.playready_device.as_deref()),
            |s, val| s.playready_device = val.map(PathBuf::from),
            &mut subscriptions,
        );

        let default_cookies_input = Self::optional_text_input(
            window,
            cx,
            i18n::common::cookies_path_placeholder(l),
            opt_path_string(initial.cookies_path.as_deref()),
            |s, val| s.cookies_path = val.map(PathBuf::from),
            &mut subscriptions,
        );

        let default_headers_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder(i18n::common::headers_placeholder(l))
                .default_value(format_headers_lines(&initial.headers))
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
                            let _ = update_and_save_settings(cx, |s| s.headers = parsed);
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
            default_settings,
            last_lang: l,
            auto_ffmpeg_path,
            custom_ffmpeg_missing,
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

    fn sync_placeholders(&self, l: Language, window: &mut Window, cx: &mut App) {
        self.download_dir_input.update(cx, |inp, cx| {
            inp.set_placeholder(i18n::settings::download_dir_placeholder(l), window, cx);
        });
        self.ffmpeg_path_input.update(cx, |inp, cx| {
            inp.set_placeholder(i18n::settings::ffmpeg_placeholder(l), window, cx);
        });
        self.proxy_input.update(cx, |inp, cx| {
            inp.set_placeholder(i18n::settings::proxy_placeholder(l), window, cx);
        });
        self.widevine_device_input.update(cx, |inp, cx| {
            inp.set_placeholder(i18n::settings::wvd_placeholder(l), window, cx);
        });
        self.playready_device_input.update(cx, |inp, cx| {
            inp.set_placeholder(i18n::settings::prd_placeholder(l), window, cx);
        });
        self.default_cookies_input.update(cx, |inp, cx| {
            inp.set_placeholder(i18n::common::cookies_path_placeholder(l), window, cx);
        });
        self.default_headers_input.update(cx, |inp, cx| {
            inp.set_placeholder(i18n::common::headers_placeholder(l), window, cx);
        });
    }

    pub(super) fn refresh_ffmpeg_status(&mut self, cx: &App) {
        self.auto_ffmpeg_path = vsd::find_ffmpeg();
        self.custom_ffmpeg_missing =
            non_empty_path(cx.global::<SettingsGlobal>().0.ffmpeg_path.as_deref())
                .is_some_and(|p| !p.exists());
    }

    fn reset_to_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let defaults = self.default_settings.clone();
        self.headers_error = None;
        let _ = update_and_save_settings(cx, |s| *s = defaults.clone());
        self.refresh_ffmpeg_status(cx);

        self.download_dir_input.update(cx, |inp, cx| {
            inp.set_value(defaults.download_dir.display().to_string(), window, cx);
        });
        self.ffmpeg_path_input.update(cx, |inp, cx| {
            inp.set_value(
                opt_path_string(self.auto_ffmpeg_path.as_deref()),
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
            inp.set_value(defaults.concurrent_downloads.to_string(), window, cx);
        });
        self.widevine_device_input.update(cx, |inp, cx| {
            inp.set_value(
                opt_path_string(defaults.widevine_device.as_deref()),
                window,
                cx,
            );
        });
        self.playready_device_input.update(cx, |inp, cx| {
            inp.set_value(
                opt_path_string(defaults.playready_device.as_deref()),
                window,
                cx,
            );
        });
        self.default_cookies_input.update(cx, |inp, cx| {
            inp.set_value(
                opt_path_string(defaults.cookies_path.as_deref()),
                window,
                cx,
            );
        });
        self.default_headers_input.update(cx, |inp, cx| {
            inp.set_value(format_headers_lines(&defaults.headers), window, cx);
        });

        let l = defaults.language;
        window.push_notification(Notification::info(i18n::settings::reset_done(l)), cx);
        cx.notify();
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = active_language(cx);
        let is_default = cx.global::<SettingsGlobal>().0 == self.default_settings
            && self.headers_error.is_none();

        let reset_btn = Button::new("settings-reset-defaults")
            .outline()
            .small()
            .icon(Icon::new(LucideIcon::RotateCcw))
            .label(i18n::settings::reset_defaults(l))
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
                i18n::settings::page_title(l),
                i18n::settings::page_subtitle(l),
                Some(reset_btn),
                cx,
            ))
            .child(self.render_general_group(cx))
            .child(self.render_storage_group(cx))
            .child(self.render_engine_group(cx))
            .child(self.render_network_group(window, cx))
            .child(self.render_drm_group(cx));

        v_flex().size_full().flex_1().min_h_0().child(content)
    }
}
