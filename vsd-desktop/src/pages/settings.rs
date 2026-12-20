use std::path::PathBuf;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Side, Sizable as _, StyledExt as _,
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState, NumberInput, TextareaState},
        menu::{DropdownMenu as _, PopupMenuItem},
        notification::Notification,
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use crate::{
    core::{
        http::{format_headers_lines, parse_headers_lines},
        non_empty_path, opt_path_string,
        settings::{
            AppSettings, MAX_CONCURRENT_DOWNLOADS, MAX_RETRIES, MAX_THREADS,
            MIN_CONCURRENT_DOWNLOADS, MIN_RETRIES, MIN_THREADS, SettingsGlobal, active_language,
            data_dir_path, default_download_dir, update_and_save_settings,
        },
    },
    i18n::{self, Language},
    ui::{error_alert, grouped_card, multiline_textarea, new_input, page_header, pick_path, row},
};

pub struct SettingsView {
    default_settings: AppSettings,
    last_lang: Language,
    auto_ffmpeg_path: Option<PathBuf>,
    custom_ffmpeg_missing: bool,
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
        let default_settings = AppSettings::default();
        let initial = cx.global::<SettingsGlobal>().0.clone();
        let l = initial.language;
        let auto_ffmpeg_path = vsd::find_ffmpeg();
        let custom_ffmpeg_missing =
            non_empty_path(initial.ffmpeg_path.as_deref()).is_some_and(|p| !p.exists());
        let mut subs = Vec::new();

        subs.push(
            cx.observe_global_in::<SettingsGlobal>(window, |this, w, cx| {
                let s = &cx.global::<SettingsGlobal>().0;
                if non_empty_path(s.ffmpeg_path.as_deref()).is_none() {
                    this.custom_ffmpeg_missing = false;
                }
                if this.last_lang != s.language {
                    this.last_lang = s.language;
                    this.sync_placeholders(s.language, w, cx);
                }
                cx.notify();
            }),
        );

        let download_dir_input = Self::required_input(
            window,
            cx,
            i18n::settings::download_dir_placeholder(l),
            initial.download_dir.display().to_string(),
            || default_download_dir().display().to_string(),
            |s, v| s.download_dir = PathBuf::from(v),
            &mut subs,
        );
        let data_dir_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(data_dir_path().display().to_string())
        });
        let init_ffmpeg = non_empty_path(initial.ffmpeg_path.as_deref())
            .map(std::path::Path::to_path_buf)
            .or_else(|| auto_ffmpeg_path.clone())
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let ffmpeg_path_input = Self::ffmpeg_input(
            window,
            cx,
            i18n::settings::ffmpeg_placeholder(l),
            init_ffmpeg,
            &mut subs,
        );
        let proxy_input = Self::opt_input(
            window,
            cx,
            i18n::settings::proxy_placeholder(l),
            initial.proxy.unwrap_or_default(),
            |s, v| s.proxy = v,
            &mut subs,
        );
        let threads_input = Self::num_input(
            window,
            cx,
            (MIN_THREADS, MAX_THREADS),
            |s| s.threads,
            |s, v| s.threads = v,
            &mut subs,
        );
        let retries_input = Self::num_input(
            window,
            cx,
            (MIN_RETRIES, MAX_RETRIES),
            |s| s.retries,
            |s, v| s.retries = v,
            &mut subs,
        );
        let max_concurrent_input = Self::num_input(
            window,
            cx,
            (MIN_CONCURRENT_DOWNLOADS, MAX_CONCURRENT_DOWNLOADS),
            |s| s.concurrent_downloads,
            |s, v| s.concurrent_downloads = v,
            &mut subs,
        );
        let widevine_device_input = Self::opt_input(
            window,
            cx,
            i18n::settings::wvd_placeholder(l),
            opt_path_string(initial.widevine_device.as_deref()),
            |s, v| s.widevine_device = v.map(PathBuf::from),
            &mut subs,
        );
        let playready_device_input = Self::opt_input(
            window,
            cx,
            i18n::settings::prd_placeholder(l),
            opt_path_string(initial.playready_device.as_deref()),
            |s, v| s.playready_device = v.map(PathBuf::from),
            &mut subs,
        );
        let default_cookies_input = Self::opt_input(
            window,
            cx,
            i18n::common::cookies_path_placeholder(l),
            opt_path_string(initial.cookies_path.as_deref()),
            |s, v| s.cookies_path = v.map(PathBuf::from),
            &mut subs,
        );
        let default_headers_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder(i18n::common::headers_placeholder(l))
                .default_value(format_headers_lines(&initial.headers))
        });

        subs.push(cx.subscribe_in(
            &default_headers_input,
            window,
            |this, inp, ev: &InputEvent, _, cx| {
                if !matches!(ev, InputEvent::Change | InputEvent::Blur) {
                    return;
                }
                match parse_headers_lines(&inp.read(cx).value()) {
                    Ok(parsed) if matches!(ev, InputEvent::Change) => {
                        this.headers_error = None;
                        let _ = update_and_save_settings(cx, |s| s.headers = parsed);
                    }
                    Err(err) => this.headers_error = Some(err),
                    _ => return,
                }
                cx.notify();
            },
        ));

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
            _subscriptions: subs,
        }
    }

    fn opt_input(
        window: &mut Window,
        cx: &mut Context<Self>,
        ph: &'static str,
        init: String,
        mut on_change: impl FnMut(&mut AppSettings, Option<String>) + 'static,
        subs: &mut Vec<Subscription>,
    ) -> Entity<InputState> {
        let inp = new_input(window, cx, ph, Some(init));
        subs.push(cx.subscribe(&inp, move |_, i, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let t = i.read(cx).value().trim().to_string();
                let _ =
                    update_and_save_settings(cx, |s| on_change(s, (!t.is_empty()).then_some(t)));
            }
        }));
        inp
    }

    fn required_input(
        window: &mut Window,
        cx: &mut Context<Self>,
        ph: &'static str,
        init: String,
        fallback: impl Fn() -> String + 'static,
        mut on_change: impl FnMut(&mut AppSettings, String) + 'static,
        subs: &mut Vec<Subscription>,
    ) -> Entity<InputState> {
        let inp = new_input(window, cx, ph, Some(init));
        subs.push(
            cx.subscribe_in(&inp, window, move |_, i, ev: &InputEvent, w, cx| {
                if !matches!(ev, InputEvent::Change | InputEvent::Blur) {
                    return;
                }
                let t = i.read(cx).value().trim().to_string();
                let next = if t.is_empty() { fallback() } else { t.clone() };
                if t.is_empty() && matches!(ev, InputEvent::Blur) {
                    i.update(cx, |inp, cx| inp.set_value(next.clone(), w, cx));
                }
                let _ = update_and_save_settings(cx, |s| on_change(s, next));
            }),
        );
        inp
    }

    fn ffmpeg_input(
        window: &mut Window,
        cx: &mut Context<Self>,
        ph: &'static str,
        init: String,
        subs: &mut Vec<Subscription>,
    ) -> Entity<InputState> {
        let inp = new_input(window, cx, ph, Some(init));
        subs.push(
            cx.subscribe_in(&inp, window, |this, i, ev: &InputEvent, w, cx| match ev {
                InputEvent::Change => {
                    let t = i.read(cx).value().trim().to_string();
                    let is_auto = this
                        .auto_ffmpeg_path
                        .as_ref()
                        .is_some_and(|p| p.display().to_string() == t);
                    let _ = update_and_save_settings(cx, |s| {
                        s.ffmpeg_path = (!t.is_empty() && !is_auto).then(|| PathBuf::from(t))
                    });
                }
                InputEvent::Blur => {
                    this.refresh_ffmpeg_status(cx);
                    if i.read(cx).value().trim().is_empty() {
                        if let Some(p) = &this.auto_ffmpeg_path {
                            i.update(cx, |inp, cx| inp.set_value(p.display().to_string(), w, cx));
                        }
                        let _ = update_and_save_settings(cx, |s| s.ffmpeg_path = None);
                    }
                    cx.notify();
                }
                _ => {}
            }),
        );
        inp
    }

    fn num_input(
        window: &mut Window,
        cx: &mut Context<Self>,
        (min, max): (u8, u8),
        get: impl Fn(&AppSettings) -> u8 + 'static,
        mut set: impl FnMut(&mut AppSettings, u8) + 'static,
        subs: &mut Vec<Subscription>,
    ) -> Entity<InputState> {
        let (min_f, max_f) = (f64::from(min), f64::from(max));
        let init = get(&cx.global::<SettingsGlobal>().0).to_string();
        let inp = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(init)
                .min(min_f)
                .max(max_f)
                .step(1.0)
        });
        subs.push(
            cx.subscribe_in(&inp, window, move |_, i, ev: &InputEvent, w, cx| match ev {
                InputEvent::Change => {
                    if let Ok(v) = i.read(cx).value().trim().parse::<f64>() {
                        let _ = update_and_save_settings(cx, |s| {
                            set(s, v.round().clamp(min_f, max_f) as u8)
                        });
                    }
                }
                InputEvent::Blur => {
                    let raw = i.read(cx).value().trim().to_string();
                    let clamped = raw
                        .parse::<f64>()
                        .unwrap_or_else(|_| f64::from(get(&cx.global::<SettingsGlobal>().0)))
                        .round()
                        .clamp(min_f, max_f) as u8;
                    if raw != clamped.to_string() {
                        i.update(cx, |inp, cx| inp.set_value(clamped.to_string(), w, cx));
                    }
                    let _ = update_and_save_settings(cx, |s| set(s, clamped));
                }
                _ => {}
            }),
        );
        inp
    }

    fn sync_placeholders(&self, l: Language, w: &mut Window, cx: &mut App) {
        for (inp, ph) in [
            (
                &self.download_dir_input,
                i18n::settings::download_dir_placeholder(l),
            ),
            (
                &self.ffmpeg_path_input,
                i18n::settings::ffmpeg_placeholder(l),
            ),
            (&self.proxy_input, i18n::settings::proxy_placeholder(l)),
            (
                &self.widevine_device_input,
                i18n::settings::wvd_placeholder(l),
            ),
            (
                &self.playready_device_input,
                i18n::settings::prd_placeholder(l),
            ),
            (
                &self.default_cookies_input,
                i18n::common::cookies_path_placeholder(l),
            ),
        ] {
            inp.update(cx, |s, cx| s.set_placeholder(ph, w, cx));
        }
        self.default_headers_input.update(cx, |s, cx| {
            s.set_placeholder(i18n::common::headers_placeholder(l), w, cx)
        });
    }

    fn refresh_ffmpeg_status(&mut self, cx: &App) {
        self.auto_ffmpeg_path = vsd::find_ffmpeg();
        self.custom_ffmpeg_missing =
            non_empty_path(cx.global::<SettingsGlobal>().0.ffmpeg_path.as_deref())
                .is_some_and(|p| !p.exists());
    }

    fn reset_to_defaults(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let d = self.default_settings.clone();
        self.headers_error = None;
        let _ = update_and_save_settings(cx, |s| *s = d.clone());
        self.refresh_ffmpeg_status(cx);
        for (inp, val) in [
            (
                &self.download_dir_input,
                d.download_dir.display().to_string(),
            ),
            (
                &self.ffmpeg_path_input,
                opt_path_string(self.auto_ffmpeg_path.as_deref()),
            ),
            (&self.proxy_input, d.proxy.clone().unwrap_or_default()),
            (&self.threads_input, d.threads.to_string()),
            (&self.retries_input, d.retries.to_string()),
            (
                &self.max_concurrent_input,
                d.concurrent_downloads.to_string(),
            ),
            (
                &self.widevine_device_input,
                opt_path_string(d.widevine_device.as_deref()),
            ),
            (
                &self.playready_device_input,
                opt_path_string(d.playready_device.as_deref()),
            ),
            (
                &self.default_cookies_input,
                opt_path_string(d.cookies_path.as_deref()),
            ),
        ] {
            inp.update(cx, |s, cx| s.set_value(val, w, cx));
        }
        self.default_headers_input.update(cx, |s, cx| {
            s.set_value(format_headers_lines(&d.headers), w, cx)
        });
        w.push_notification(
            Notification::info(i18n::settings::reset_done(d.language)),
            cx,
        );
        cx.notify();
    }
}

fn setting_row(
    icon: LucideIcon,
    title: &'static str,
    desc: &'static str,
    extra: Option<AnyElement>,
    top: bool,
    control: AnyElement,
    cx: &App,
) -> AnyElement {
    row()
        .justify_between()
        .gap_6()
        .map(|el| {
            if top {
                el.items_start()
            } else {
                el.items_center()
            }
        })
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
                            Icon::new(icon)
                                .small()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(div().text_sm().font_medium().child(title)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(desc),
                )
                .children(extra),
        )
        .child(control)
        .into_any_element()
}

fn open_dir_btn(id: &'static str, a11y: &'static str, resolve: fn(&App) -> PathBuf) -> AnyElement {
    Button::new(id)
        .ghost()
        .xsmall()
        .mr(px(-4.))
        .icon(Icon::new(LucideIcon::FolderOpen))
        .accessibility_label(a11y)
        .on_click(move |_, w, cx| {
            let p = resolve(cx);
            if p.is_dir() {
                cx.open_with_system(&p);
            } else {
                w.push_notification(
                    Notification::warning(i18n::common::dir_not_found(
                        active_language(cx),
                        &p.display().to_string(),
                    )),
                    cx,
                );
            }
        })
        .into_any_element()
}

fn control_box(field: impl IntoElement, trailing: Option<AnyElement>) -> AnyElement {
    h_flex()
        .w(px(400.))
        .flex_shrink_0()
        .gap_2()
        .items_center()
        .child(div().flex_1().min_w_0().child(field))
        .when_some(trailing, |el, a| {
            el.child(div().w(px(76.)).flex_shrink_0().child(a))
        })
        .into_any_element()
}

fn browse_control(
    (id, title, pick_dir): (&'static str, &'static str, bool),
    input: &Entity<InputState>,
    on_pick: fn(&mut AppSettings, PathBuf),
    suffix: Option<AnyElement>,
    after: Option<impl Fn(&mut App) + Clone + 'static>,
    cx: &App,
) -> AnyElement {
    let inp_c = input.clone();
    let btn = Button::new(SharedString::from(format!("browse-{id}")))
        .w_full()
        .outline()
        .small()
        .label(i18n::common::browse(active_language(cx)))
        .on_click(move |_, w, cx| {
            let (inp_i, after_i) = (inp_c.clone(), after.clone());
            pick_path(title, pick_dir, w, cx, move |path, w, cx| {
                let display = path.display().to_string();
                let _ = update_and_save_settings(cx, |s| on_pick(s, path));
                inp_i.update(cx, |inp, cx| inp.set_value(display, w, cx));
                if let Some(f) = after_i {
                    f(cx);
                }
                w.refresh();
            });
        })
        .into_any_element();
    let field = if let Some(s) = suffix {
        Input::new(input).cleanable(false).small().suffix(s)
    } else {
        Input::new(input).cleanable(true).small()
    };
    control_box(field, Some(btn))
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
            .on_click(cx.listener(|this, _, w, cx| this.reset_to_defaults(w, cx)))
            .into_any_element();

        let lang_ctrl = div()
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
                        for opt in Language::ALL {
                            menu = menu.item(
                                PopupMenuItem::new(opt.display_name())
                                    .checked(opt == l)
                                    .on_click(move |_, _, cx| {
                                        let _ = update_and_save_settings(cx, |s| s.language = opt);
                                    }),
                            );
                        }
                        menu
                    }),
            )
            .into_any_element();

        let ffmpeg_desc = if self.custom_ffmpeg_missing {
            if self.auto_ffmpeg_path.is_some() {
                i18n::settings::ffmpeg_desc_fallback(l)
            } else {
                i18n::settings::ffmpeg_desc_missing(l)
            }
        } else {
            i18n::settings::ffmpeg_desc_default(l)
        };
        let weak = cx.entity().downgrade();
        let engine_rows = [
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
        .map(|(ic, t, d, inp)| {
            setting_row(
                ic,
                t,
                d,
                None,
                false,
                div()
                    .w(px(140.))
                    .child(NumberInput::new(inp).small())
                    .into_any_element(),
                cx,
            )
        })
        .collect();

        let headers_alert = self.headers_error.as_ref().map(|e| {
            div()
                .pt_1p5()
                .child(error_alert("settings-headers-error", e.clone()))
                .into_any_element()
        });
        let no_after = None::<fn(&mut App)>;

        v_flex().size_full().flex_1().min_h_0().child(
            v_flex()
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
                .child(grouped_card(
                    Some(i18n::settings::group_general(l)),
                    vec![setting_row(
                        LucideIcon::Languages,
                        i18n::settings::language_title(l),
                        i18n::settings::language_desc(l),
                        None,
                        false,
                        lang_ctrl,
                        cx,
                    )],
                    cx,
                ))
                .child(grouped_card(
                    Some(i18n::settings::group_storage(l)),
                    vec![
                        setting_row(
                            LucideIcon::Database,
                            i18n::settings::data_dir_title(l),
                            i18n::settings::data_dir_desc(l),
                            None,
                            false,
                            control_box(
                                Input::new(&self.data_dir_input)
                                    .readonly(true)
                                    .small()
                                    .suffix(open_dir_btn(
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
                            i18n::settings::download_dir_desc(l),
                            None,
                            false,
                            browse_control(
                                ("download-dir", i18n::settings::pick_download_dir(l), true),
                                &self.download_dir_input,
                                |s, p| s.download_dir = p,
                                Some(open_dir_btn(
                                    "settings-open-download-dir",
                                    i18n::settings::open_download_dir_a11y(l),
                                    |cx| cx.global::<SettingsGlobal>().0.effective_download_dir(),
                                )),
                                no_after,
                                cx,
                            ),
                            cx,
                        ),
                        setting_row(
                            LucideIcon::Clapperboard,
                            i18n::settings::ffmpeg_title(l),
                            ffmpeg_desc,
                            None,
                            false,
                            browse_control(
                                ("ffmpeg-path", i18n::settings::pick_ffmpeg(l), false),
                                &self.ffmpeg_path_input,
                                |s, p| s.ffmpeg_path = Some(p),
                                None,
                                Some(move |cx: &mut App| {
                                    let _ = weak.update(cx, |this, cx| {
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
                ))
                .child(grouped_card(
                    Some(i18n::settings::group_engine(l)),
                    engine_rows,
                    cx,
                ))
                .child(grouped_card(
                    Some(i18n::settings::group_network(l)),
                    vec![
                        setting_row(
                            LucideIcon::Globe,
                            i18n::settings::proxy_title(l),
                            i18n::settings::proxy_desc(l),
                            None,
                            false,
                            control_box(
                                Input::new(&self.proxy_input).cleanable(true).small(),
                                None,
                            ),
                            cx,
                        ),
                        setting_row(
                            LucideIcon::Cookie,
                            i18n::common::cookies_file(l),
                            i18n::settings::cookies_desc(l),
                            None,
                            false,
                            browse_control(
                                (
                                    "default-cookies",
                                    i18n::common::pick_cookies_prompt(l),
                                    false,
                                ),
                                &self.default_cookies_input,
                                |s, p| s.cookies_path = Some(p),
                                None,
                                no_after,
                                cx,
                            ),
                            cx,
                        ),
                        setting_row(
                            LucideIcon::List,
                            i18n::common::http_headers(l),
                            i18n::settings::headers_desc(l),
                            headers_alert,
                            true,
                            control_box(
                                multiline_textarea(&self.default_headers_input, false, window, cx),
                                None,
                            ),
                            cx,
                        ),
                    ],
                    cx,
                ))
                .child(grouped_card(
                    Some(i18n::settings::group_drm(l)),
                    vec![
                        setting_row(
                            LucideIcon::KeyRound,
                            i18n::settings::wvd_title(l),
                            i18n::settings::wvd_desc(l),
                            None,
                            false,
                            browse_control(
                                ("wvd-device", i18n::settings::pick_wvd(l), false),
                                &self.widevine_device_input,
                                |s, p| s.widevine_device = Some(p),
                                None,
                                no_after,
                                cx,
                            ),
                            cx,
                        ),
                        setting_row(
                            LucideIcon::KeyRound,
                            i18n::settings::prd_title(l),
                            i18n::settings::prd_desc(l),
                            None,
                            false,
                            browse_control(
                                ("prd-device", i18n::settings::pick_prd(l), false),
                                &self.playready_device_input,
                                |s, p| s.playready_device = Some(p),
                                None,
                                no_after,
                                cx,
                            ),
                            cx,
                        ),
                    ],
                    cx,
                )),
        )
    }
}
