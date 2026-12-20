use std::path::PathBuf;

use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Entity, IntoElement, ParentElement,
    Pixels, SharedString, Styled, Subscription, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use super::{AppSettings, SettingsView, update_and_save_settings};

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

    pub(super) fn number_setting_input<S>(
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

    pub(super) fn browse_path_into(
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
}

pub(super) fn path_to_string(path: Option<&PathBuf>) -> String {
    path.map(|p| p.display().to_string()).unwrap_or_default()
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

pub(super) fn setting_group(title: &'static str, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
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

pub(super) fn open_directory(path: PathBuf, window: &mut Window, cx: &mut App) {
    if path.is_dir() {
        cx.open_with_system(&path);
    } else {
        window.push_notification(
            Notification::warning(format!(
                "Directory '{}' does not exist yet.",
                path.display()
            )),
            cx,
        );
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

pub(super) fn render_browse_control(
    id: &'static str,
    input: &Entity<InputState>,
    browse_title: &'static str,
    pick_directories: bool,
    on_pick: fn(&mut AppSettings, PathBuf),
    suffix: Option<AnyElement>,
) -> AnyElement {
    let input_for_click = input.clone();
    let browse_btn = Button::new(SharedString::from(format!("browse-{id}")))
        .w_full()
        .outline()
        .small()
        .label("Browse")
        .on_click(move |_, window, cx| {
            SettingsView::browse_path_into(
                input_for_click.clone(),
                browse_title,
                pick_directories,
                on_pick,
                window,
                cx,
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
