use std::path::PathBuf;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Subscription, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use super::{AppSettings, SettingsGlobal, SettingsView, update_and_save_settings};
use crate::{
    i18n::{self, lang},
    widgets::pick_path,
};

impl SettingsView {
    pub(super) fn optional_text_input<S>(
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

    pub(super) fn required_text_input<F, S>(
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

    pub(super) fn ffmpeg_text_input(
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
            move |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let trimmed = input.read(cx).value().trim().to_string();
                    let is_auto = this
                        .auto_ffmpeg_path
                        .as_ref()
                        .is_some_and(|p| p.display().to_string() == trimmed);
                    let next = if trimmed.is_empty() || is_auto {
                        None
                    } else {
                        Some(PathBuf::from(trimmed))
                    };
                    let _ = update_and_save_settings(cx, |s| s.ffmpeg_path = next);
                }
                InputEvent::Blur => {
                    this.refresh_ffmpeg_status(cx);
                    let trimmed = input.read(cx).value().trim().to_string();
                    if trimmed.is_empty() {
                        if let Some(auto_path) = this.auto_ffmpeg_path.as_ref() {
                            input.update(cx, |inp, cx| {
                                inp.set_value(auto_path.display().to_string(), window, cx);
                            });
                        }
                        let _ = update_and_save_settings(cx, |s| s.ffmpeg_path = None);
                    }
                    cx.notify();
                }
                _ => {}
            },
        );
        subscriptions.push(sub);
        input
    }

    pub(super) fn number_setting_input<G, S>(
        window: &mut Window,
        cx: &mut Context<Self>,
        min: u8,
        max: u8,
        get_current: G,
        mut on_change: S,
        subscriptions: &mut Vec<Subscription>,
    ) -> Entity<InputState>
    where
        G: Fn(&AppSettings) -> u8 + 'static,
        S: FnMut(&mut AppSettings, u8) + 'static,
    {
        let initial = get_current(&cx.global::<SettingsGlobal>().0);
        let min_f = f64::from(min);
        let max_f = f64::from(max);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(initial.to_string())
                .min(min_f)
                .max(max_f)
                .step(1.0)
        });
        let sub = cx.subscribe_in(
            &input,
            window,
            move |_, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if let Ok(parsed) = input.read(cx).value().trim().parse::<f64>() {
                        let clamped = parsed.round().clamp(min_f, max_f) as u8;
                        let _ = update_and_save_settings(cx, |s| on_change(s, clamped));
                    }
                }
                InputEvent::Blur => {
                    let fallback = f64::from(get_current(&cx.global::<SettingsGlobal>().0));
                    let raw = input.read(cx).value().trim().to_string();
                    let clamped = raw
                        .parse::<f64>()
                        .unwrap_or(fallback)
                        .round()
                        .clamp(min_f, max_f) as u8;
                    let clamped_str = clamped.to_string();
                    if raw != clamped_str {
                        input.update(cx, |inp, cx| inp.set_value(clamped_str, window, cx));
                    }
                    let _ = update_and_save_settings(cx, |s| on_change(s, clamped));
                }
                _ => {}
            },
        );
        subscriptions.push(sub);
        input
    }
}

pub(super) fn setting_row(
    icon: LucideIcon,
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

pub(super) fn open_directory(path: PathBuf, window: &mut Window, cx: &mut App) {
    if path.is_dir() {
        cx.open_with_system(&path);
    } else {
        let msg = i18n::dir_not_found(lang(cx), &path.display().to_string());
        window.push_notification(Notification::warning(msg), cx);
    }
}

pub(super) fn render_open_dir_button(
    id: &'static str,
    accessibility_label: &'static str,
    resolve_path: fn(&App) -> PathBuf,
) -> AnyElement {
    Button::new(id)
        .ghost()
        .xsmall()
        // `ghost().xsmall()` pads a 12px icon inside a 20px square; pull it
        // right by 4px so the icon lines up with the unpadded `cleanable` X.
        .mr(px(-4.))
        .icon(Icon::new(LucideIcon::FolderOpen))
        .accessibility_label(accessibility_label)
        .on_click(move |_, window, cx| {
            open_directory(resolve_path(cx), window, cx);
        })
        .into_any_element()
}

const SETTING_CONTENT_W: Pixels = px(400.);
const SETTING_ACTION_W: Pixels = px(76.);

pub(super) fn render_setting_control(
    field: impl IntoElement,
    trailing: Option<AnyElement>,
) -> AnyElement {
    h_flex()
        .w(SETTING_CONTENT_W)
        .flex_shrink_0()
        .gap_2()
        .items_center()
        .child(div().flex_1().min_w_0().child(field))
        .when_some(trailing, |el, action| {
            el.child(div().w(SETTING_ACTION_W).flex_shrink_0().child(action))
        })
        .into_any_element()
}

pub(super) struct BrowseSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub pick_directories: bool,
}

pub(super) fn render_browse_control(
    spec: BrowseSpec,
    input: &Entity<InputState>,
    on_pick: fn(&mut AppSettings, PathBuf),
    suffix: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    render_browse_control_with_after(spec, input, on_pick, suffix, None::<fn(&mut App)>, cx)
}

pub(super) fn render_browse_control_with_after(
    spec: BrowseSpec,
    input: &Entity<InputState>,
    on_pick: fn(&mut AppSettings, PathBuf),
    suffix: Option<AnyElement>,
    after_pick: Option<impl Fn(&mut App) + Clone + 'static>,
    cx: &App,
) -> AnyElement {
    let browse_title = spec.title;
    let pick_directories = spec.pick_directories;
    let input_for_click = input.clone();
    let browse_btn = Button::new(SharedString::from(format!("browse-{}", spec.id)))
        .w_full()
        .outline()
        .small()
        .label(i18n::browse(lang(cx)))
        .on_click(move |_, window, cx| {
            let input_inner = input_for_click.clone();
            let after_inner = after_pick.clone();
            pick_path(
                browse_title,
                pick_directories,
                window,
                cx,
                move |path, window, cx| {
                    let display = path.display().to_string();
                    let _ = update_and_save_settings(cx, |s| on_pick(s, path));
                    input_inner.update(cx, |inp, cx| inp.set_value(display, window, cx));
                    if let Some(after) = after_inner {
                        after(cx);
                    }
                    window.refresh();
                },
            );
        })
        .into_any_element();

    let field = if let Some(action) = suffix {
        Input::new(input).cleanable(false).small().suffix(action)
    } else {
        Input::new(input).cleanable(true).small()
    };

    render_setting_control(field, Some(browse_btn))
}
