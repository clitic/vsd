pub mod about;
pub mod app;
pub mod capture;
pub mod downloads;
pub mod license;
pub mod save;
pub mod settings;

use std::{path::PathBuf, time::Duration};

use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, ClipboardItem, Div, ElementId, Entity,
    Focusable as _, Global, InteractiveElement as _, IntoElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _,
        ThemeStyled as _, WindowExt as _,
        alert::Alert,
        animation::{EffectTransition, ease_out_cubic},
        button::{Button, ButtonVariants as _},
        collapsible::Collapsible,
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        input::{InputState, Textarea, TextareaState},
        notification::Notification,
        scroll::ScrollableElement as _,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use crate::{
    core::{
        http::parse_headers_lines,
        settings::{AppSettings, save_settings},
    },
    i18n::{self, Language},
};

/// Application settings stored in GPUI global state so views and the Settings
/// screen stay synchronized without tight coupling.
pub struct SettingsGlobal(pub AppSettings);

impl Global for SettingsGlobal {}

/// Read the active UI language from `SettingsGlobal`.
fn active_language(cx: &App) -> Language {
    cx.global::<SettingsGlobal>().0.language
}

/// Update `SettingsGlobal` and persist settings to disk when the value changed.
fn update_and_save_settings<F>(cx: &mut App, mutate: F) -> Result<(), String>
where
    F: FnOnce(&mut AppSettings),
{
    let mut next = cx.global::<SettingsGlobal>().0.clone();
    mutate(&mut next);
    if next == cx.global::<SettingsGlobal>().0 {
        return Ok(());
    }
    cx.global_mut::<SettingsGlobal>().0 = next.clone();
    let save_res = save_settings(&next);
    cx.refresh_windows();
    save_res
}

fn page_enter<E: IntoElement + Styled + 'static>(
    el: E,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnyElement {
    enter_transition(
        el,
        id,
        cx.theme().motion_tokens().duration_normal,
        200,
        6.,
        cx,
    )
}

fn card_enter<E: IntoElement + Styled + 'static>(
    el: E,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnyElement {
    enter_transition(
        el,
        id,
        cx.theme().motion_tokens().duration_fast,
        140,
        4.,
        cx,
    )
}

fn enter_transition<E: IntoElement + Styled + 'static>(
    element: E,
    id: impl Into<ElementId>,
    duration: Duration,
    fallback_ms: u64,
    offset_px: f32,
    cx: &App,
) -> AnyElement {
    if cx.reduce_motion() {
        return element.into_any_element();
    }
    let duration = if duration.is_zero() {
        Duration::from_millis(fallback_ms)
    } else {
        duration
    };
    EffectTransition::new(duration)
        .ease(ease_out_cubic)
        .fade(0.0, 1.0)
        .slide_y(px(offset_px), px(0.))
        .apply(element.relative(), id)
        .into_any_element()
}

fn row() -> Div {
    h_flex().w_full().min_w_0()
}

fn col() -> Div {
    v_flex().w_full().min_w_0()
}

fn ellipsis_div(text: impl Into<SharedString>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(text.into())
}

fn scroll_page(
    scroll_id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    trailing: Option<AnyElement>,
    body: impl IntoIterator<Item = AnyElement>,
    cx: &App,
) -> AnyElement {
    v_flex()
        .size_full()
        .flex_1()
        .min_h_0()
        .child(
            v_flex()
                .id(scroll_id)
                .size_full()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_6()
                .gap_5()
                .child(page_header(title, subtitle, trailing, cx))
                .children(body),
        )
        .into_any_element()
}

fn page_header(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    row()
        .items_start()
        .justify_between()
        .gap_4()
        .child(
            v_flex()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(div().text_xl().font_semibold().child(title.into()))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(subtitle.into()),
                ),
        )
        .children(trailing)
        .into_any_element()
}

fn card_title(title: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .text_sm()
        .font_semibold()
        .text_color(cx.theme().foreground)
        .child(title.into())
        .into_any_element()
}

fn field_label(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .text_xs()
        .font_medium()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
        .into_any_element()
}

fn labeled_field(label: impl Into<SharedString>, child: impl IntoElement, cx: &App) -> AnyElement {
    col()
        .gap_1()
        .child(field_label(label, cx))
        .child(child)
        .into_any_element()
}

fn bordered_list(children: impl IntoIterator<Item = impl IntoElement>, cx: &App) -> AnyElement {
    col()
        .overflow_hidden()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .children(children)
        .into_any_element()
}

fn grouped_card(title: Option<&'static str>, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    let divider = cx.theme().border.opacity(0.35);
    let stack = rows
        .into_iter()
        .enumerate()
        .fold(col().gap_3(), |stack, (ix, item)| {
            stack.child(if ix > 0 {
                col()
                    .pt_3()
                    .border_t_1()
                    .border_color(divider)
                    .child(item)
                    .into_any_element()
            } else {
                item
            })
        });
    GroupBox::new()
        .fill()
        .when_some(title, |g, t| g.title(t))
        .child(stack)
        .into_any_element()
}

fn list_row(ix: usize, cx: &App) -> Div {
    row()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .py_2()
        .when(ix > 0, |el| el.border_t_1().border_color(cx.theme().border))
}

fn mono_entry_row(
    ix: usize,
    tag: Option<(SharedString, bool)>,
    value: String,
    small_text: bool,
    actions: AnyElement,
    cx: &App,
) -> AnyElement {
    list_row(ix, cx)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .when_some(tag, |el, (label, primary)| {
                    el.child(
                        div().flex_shrink_0().child(
                            if primary {
                                Tag::primary()
                            } else {
                                Tag::secondary()
                            }
                            .small()
                            .child(label),
                        ),
                    )
                })
                .child(
                    ellipsis_div(value)
                        .font_family(cx.theme().mono_font_family.clone())
                        .map(|el| {
                            if small_text {
                                el.text_xs()
                            } else {
                                el.text_sm()
                            }
                        })
                        .text_color(cx.theme().foreground),
                ),
        )
        .child(div().flex_shrink_0().child(actions))
        .into_any_element()
}

fn collapsible_section(
    title: impl Into<SharedString>,
    toggle_id: impl Into<SharedString>,
    motion_id: impl Into<SharedString>,
    open: bool,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    content: AnyElement,
    cx: &App,
) -> AnyElement {
    let l = active_language(cx);
    let chev = if open {
        LucideIcon::ChevronDown
    } else {
        LucideIcon::ChevronRight
    };
    let toggle = row()
        .id(toggle_id.into())
        .justify_between()
        .items_center()
        .pt_2()
        .border_t_1()
        .border_color(cx.theme().border)
        .cursor_pointer()
        .on_click(on_toggle)
        .child(
            h_flex()
                .gap_1p5()
                .items_center()
                .child(
                    Icon::new(chev)
                        .small()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .child(title.into()),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(if open {
                    i18n::common::hide(l)
                } else {
                    i18n::common::show(l)
                }),
        );

    Collapsible::new()
        .open(open)
        .motion_id(motion_id.into())
        .child(toggle)
        .content(content)
        .into_any_element()
}

fn error_alert(id: impl Into<SharedString>, msg: impl Into<SharedString>) -> AnyElement {
    Alert::error(id.into(), msg.into())
        .with_size(Size::Small)
        .into_any_element()
}

fn warn_alert(id: impl Into<SharedString>, msg: impl Into<SharedString>) -> AnyElement {
    Alert::warning(id.into(), msg.into())
        .with_size(Size::Small)
        .into_any_element()
}

fn icon_button(
    id: impl Into<ElementId>,
    icon: LucideIcon,
    a11y: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .icon(Icon::new(icon))
        .accessibility_label(a11y.into())
}

fn copy_button(
    id: impl Into<ElementId>,
    value: String,
    a11y: impl Into<SharedString>,
    notice: fn(Language) -> &'static str,
    success: bool,
) -> Button {
    icon_button(id, LucideIcon::Copy, a11y).on_click(move |_, window, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
        let msg = notice(active_language(cx));
        window.push_notification(
            if success {
                Notification::success(msg)
            } else {
                Notification::info(msg)
            },
            cx,
        );
    })
}

fn input_paste_button(
    id: impl Into<SharedString>,
    disabled: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    Button::new(id.into())
        .ghost()
        .xsmall()
        .tab_stop(false)
        .icon(Icon::new(LucideIcon::ClipboardPaste))
        .accessibility_label(i18n::common::paste_a11y(active_language(cx)))
        .disabled(disabled)
        .on_click(on_click)
}

fn new_input(
    window: &mut Window,
    cx: &mut App,
    placeholder: &'static str,
    value: Option<String>,
) -> Entity<InputState> {
    cx.new(|cx| {
        let state = InputState::new(window, cx).placeholder(placeholder);
        match value {
            Some(v) => state.default_value(v),
            None => state,
        }
    })
}

fn sync_placeholders(
    inputs: &[(&Entity<InputState>, &'static str)],
    textareas: &[(&Entity<TextareaState>, &'static str)],
    window: &mut Window,
    cx: &mut App,
) {
    for (inp, ph) in inputs {
        inp.update(cx, |s, cx| s.set_placeholder(*ph, window, cx));
    }
    for (ta, ph) in textareas {
        ta.update(cx, |s, cx| s.set_placeholder(*ph, window, cx));
    }
}

fn pick_path(
    prompt: &'static str,
    pick_directories: bool,
    window: &mut Window,
    cx: &mut App,
    on_pick: impl FnOnce(PathBuf, &mut Window, &mut App) + 'static,
) {
    let handle = window.window_handle();
    let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
        files: !pick_directories,
        directories: pick_directories,
        multiple: false,
        prompt: Some(prompt.into()),
    });
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = rx.await
            && let Some(path) = paths.into_iter().next()
        {
            let _ = handle.update(cx, |_, window, cx| on_pick(path, window, cx));
        }
    })
    .detach();
}

fn pick_into_input(
    prompt: &'static str,
    target: Entity<InputState>,
    window: &mut Window,
    cx: &mut App,
) {
    pick_path(prompt, false, window, cx, move |path, window, cx| {
        target.update(cx, |s, cx| {
            s.set_value(path.display().to_string(), window, cx)
        });
    });
}

fn paste_clipboard_into_input(
    input: &Entity<InputState>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if let Some(trimmed) = cx
        .read_from_clipboard()
        .and_then(|i| i.text())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
    {
        input.update(cx, |s, cx| s.set_value(trimmed, window, cx));
        return true;
    }
    window.push_notification(
        Notification::info(i18n::common::clipboard_empty(active_language(cx))),
        cx,
    );
    false
}

fn multiline_textarea(state: &Entity<TextareaState>, window: &Window, cx: &App) -> AnyElement {
    let focus = state.read(cx).focus_handle(cx).clone();
    let focused = focus.is_focused(window);
    let theme = cx.theme();

    col()
        .relative()
        .h_24()
        .rounded(theme.radius)
        .border_1()
        .border_color(if focused { theme.ring } else { theme.input })
        .bg(theme.input_background())
        .py_1p5()
        .when(focused, |el| el.focus_ring_style(window, cx))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| focus.focus(w, cx))
        .child(
            div()
                .flex_1()
                .w_full()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .child(
                    Textarea::new(state)
                        .appearance(false)
                        .small()
                        .size_full()
                        .min_w_0(),
                ),
        )
        .into_any_element()
}

fn textarea_field(
    label: impl Into<SharedString>,
    state: &Entity<TextareaState>,
    error_id: impl Into<SharedString>,
    error: Option<String>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let err_id: SharedString = error_id.into();
    labeled_field(
        label,
        col()
            .child(multiline_textarea(state, window, cx))
            .when_some(error, |el, err| {
                el.child(div().pt_1p5().child(error_alert(err_id, err)))
            }),
        cx,
    )
}

fn headers_field(
    state: &Entity<TextareaState>,
    error_id: impl Into<SharedString>,
    error: Option<String>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    textarea_field(
        i18n::common::http_headers(active_language(cx)),
        state,
        error_id,
        error,
        window,
        cx,
    )
}

fn parse_headers_or_focus(
    headers_input: &Entity<TextareaState>,
    headers_error: &mut Option<String>,
    options_open: &mut bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<Vec<(String, String)>> {
    match parse_headers_lines(&headers_input.read(cx).value()) {
        Ok(headers) => {
            *headers_error = None;
            Some(headers)
        }
        Err(err) => {
            *headers_error = Some(err);
            *options_open = true;
            headers_input.focus_handle(cx).focus(window, cx);
            None
        }
    }
}
