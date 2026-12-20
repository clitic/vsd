use std::{path::PathBuf, time::Duration};

use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Div, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Colorize as _, Disableable as _, Icon, Sizable as _, Size,
        StyledExt as _, ThemeStyled as _, WindowExt as _,
        alert::Alert,
        animation::{EffectTransition, ease_out_cubic},
        button::{Button, ButtonVariants as _},
        collapsible::Collapsible,
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        input::{InputState, Textarea, TextareaState},
        notification::Notification,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use crate::{core::settings::active_language, i18n};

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

pub fn page_enter<E: IntoElement + Styled + 'static>(
    element: E,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnyElement {
    enter_transition(
        element,
        id,
        cx.theme().motion_tokens().duration_normal,
        200,
        6.,
        cx,
    )
}

pub fn card_enter<E: IntoElement + Styled + 'static>(
    element: E,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnyElement {
    enter_transition(
        element,
        id,
        cx.theme().motion_tokens().duration_fast,
        140,
        4.,
        cx,
    )
}

pub fn page_header(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    h_flex()
        .w_full()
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

pub fn card_title(title: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .text_sm()
        .font_semibold()
        .text_color(cx.theme().foreground)
        .child(title.into())
        .into_any_element()
}

pub fn field_label(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .text_xs()
        .font_medium()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
        .into_any_element()
}

pub fn labeled_field(
    label: impl Into<SharedString>,
    child: impl IntoElement,
    cx: &App,
) -> AnyElement {
    v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(field_label(label, cx))
        .child(child)
        .into_any_element()
}

pub fn ellipsis_div(text: impl Into<SharedString>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(text.into())
}

pub fn icon_button(
    id: impl Into<ElementId>,
    icon: LucideIcon,
    a11y_label: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .icon(Icon::new(icon))
        .accessibility_label(a11y_label.into())
}

pub fn copy_button(
    id: impl Into<ElementId>,
    value: String,
    a11y_label: impl Into<SharedString>,
    notice: fn(i18n::Language) -> &'static str,
    success_toast: bool,
) -> Button {
    icon_button(id, LucideIcon::Copy, a11y_label).on_click(move |_, window, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
        let msg = notice(active_language(cx));
        let toast = if success_toast {
            Notification::success(msg)
        } else {
            Notification::info(msg)
        };
        window.push_notification(toast, cx);
    })
}

pub fn bordered_list(children: impl IntoIterator<Item = impl IntoElement>, cx: &App) -> AnyElement {
    v_flex()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .children(children)
        .into_any_element()
}

pub fn grouped_card(title: Option<&'static str>, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    let divider_color = cx.theme().border.opacity(0.35);
    let mut stack = v_flex().gap_3().w_full().min_w_0();
    for (ix, row) in rows.into_iter().enumerate() {
        let item = if ix > 0 {
            div()
                .w_full()
                .min_w_0()
                .pt_3()
                .border_t_1()
                .border_color(divider_color)
                .child(row)
        } else {
            div().w_full().min_w_0().child(row)
        };
        stack = stack.child(item);
    }

    GroupBox::new()
        .fill()
        .when_some(title, |group, t| group.title(t))
        .child(stack)
        .into_any_element()
}

pub fn pick_path(
    prompt: &'static str,
    pick_directories: bool,
    window: &mut Window,
    cx: &mut App,
    on_pick: impl FnOnce(PathBuf, &mut Window, &mut App) + 'static,
) {
    let window_handle = window.window_handle();
    let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
        files: !pick_directories,
        directories: pick_directories,
        multiple: false,
        prompt: Some(prompt.into()),
    });

    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = rx.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = window_handle.update(cx, |_, window, cx| on_pick(path, window, cx));
    })
    .detach();
}

pub fn pick_into_input(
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

pub fn paste_clipboard_into_input(
    input: &Entity<InputState>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
        let trimmed = text.trim().to_string();
        if !trimmed.is_empty() {
            input.update(cx, |state, cx| state.set_value(trimmed, window, cx));
            return true;
        }
    }
    window.push_notification(
        Notification::info(i18n::common::clipboard_empty(active_language(cx))),
        cx,
    );
    false
}

pub fn input_paste_button(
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

/// Multi-line textarea wrapped in a dedicated overflow-clipping content container
/// so scrolled lines stay clear of borders while the outer focus ring remains unclipped.
pub fn multiline_textarea(
    state: &Entity<TextareaState>,
    disabled: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let focus_handle = state.read(cx).focus_handle(cx).clone();
    let is_focused = !disabled && focus_handle.is_focused(window);
    let theme = cx.theme();
    let bg = if disabled {
        theme.input.mix_oklab(theme.transparent, 0.8)
    } else {
        theme.input_background()
    };

    v_flex()
        .relative()
        .w_full()
        .min_w_0()
        .h_24()
        .rounded(theme.radius)
        .border_1()
        .border_color(if is_focused { theme.ring } else { theme.input })
        .bg(bg)
        .py_1p5()
        .when(is_focused, |el| el.focus_ring_style(window, cx))
        .when(!disabled, |el| {
            el.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                focus_handle.focus(window, cx);
            })
        })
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
                        .disabled(disabled)
                        .size_full()
                        .min_w_0(),
                ),
        )
        .into_any_element()
}

pub fn headers_field(
    state: &Entity<TextareaState>,
    error_id: impl Into<SharedString>,
    error: Option<String>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let error_id: SharedString = error_id.into();
    v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(field_label(
            i18n::common::http_headers(active_language(cx)),
            cx,
        ))
        .child(multiline_textarea(state, false, window, cx))
        .when_some(error, |el, err| {
            el.child(
                div()
                    .pt_1p5()
                    .child(Alert::error(error_id, err).with_size(Size::Small)),
            )
        })
        .into_any_element()
}

pub fn collapsible_section(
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

    let toggle = h_flex()
        .id(toggle_id.into())
        .w_full()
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
