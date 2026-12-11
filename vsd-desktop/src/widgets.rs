use gpui_kit::{
    AnyElement, App, ClickEvent, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement, SharedString, StatefulInteractiveElement as _, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Colorize as _, Disableable as _, Icon, Sizable as _, Size,
        StyledExt as _, ThemeStyled as _, WindowExt as _,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        collapsible::Collapsible,
        h_flex,
        input::{InputState, Textarea, TextareaState},
        notification::Notification,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use crate::settings::{SettingsGlobal, validate_proxy_url};

/// Reusable page header with crisp typographic hierarchy.
pub fn page_header(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let title: SharedString = title.into();
    let subtitle: SharedString = subtitle.into();

    div()
        .w_full()
        .flex()
        .flex_row()
        .items_start()
        .justify_between()
        .gap_4()
        .child(
            v_flex()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(div().text_xl().font_semibold().child(title))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(subtitle),
                ),
        )
        .children(trailing)
        .into_any_element()
}

/// Shared muted uppercase/compact form field label.
pub fn field_label(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    let text: SharedString = text.into();
    div()
        .text_xs()
        .font_medium()
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

/// Trim clipboard text and replace `input`'s value, showing an informational
/// notice when the clipboard has no non-empty text. Returns `true` if updated.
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
    window.push_notification(Notification::info("Clipboard has no text to paste."), cx);
    false
}

/// Trailing clipboard paste icon button shared by primary URL/source inputs.
pub fn input_paste_button(
    id: impl Into<SharedString>,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let id: SharedString = id.into();
    Button::new(id)
        .ghost()
        .xsmall()
        .tab_stop(false)
        .icon(Icon::new(LucideIcon::ClipboardPaste))
        .accessibility_label("Paste from clipboard")
        .disabled(disabled)
        .on_click(on_click)
}

/// Validate and return the normalized global proxy URL from `SettingsGlobal`.
pub fn validated_global_proxy(cx: &App) -> Result<Option<String>, String> {
    validate_proxy_url(cx.global::<SettingsGlobal>().0.proxy.as_deref())
}

/// Multi-line textarea wrapped in a dedicated overflow-clipping content container
/// so vertically scrolled lines stay clear of the top and bottom borders while
/// the outer border and focus ring remain unclipped.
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

/// Shared `HTTP Headers` label, multi-line textarea, and inline parse error alert.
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
        .child(field_label("HTTP Headers", cx))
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

/// Collapsible toggle row and content container shared across forms and job cards.
pub fn collapsible_section(
    title: impl Into<SharedString>,
    toggle_id: impl Into<SharedString>,
    motion_id: impl Into<SharedString>,
    open: bool,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    content: AnyElement,
    cx: &App,
) -> AnyElement {
    let title: SharedString = title.into();
    let toggle_id: SharedString = toggle_id.into();
    let motion_id: SharedString = motion_id.into();
    let chev = if open {
        LucideIcon::ChevronDown
    } else {
        LucideIcon::ChevronRight
    };

    let toggle = h_flex()
        .id(toggle_id)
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
                        .child(title),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(if open { "Hide" } else { "Show" }),
        );

    Collapsible::new()
        .open(open)
        .motion_id(motion_id)
        .child(toggle)
        .content(content)
        .into_any_element()
}

/// Format a byte count with a space between value and binary unit (e.g. `25.5 MiB`).
pub fn format_bytes(bytes: usize) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;

    let value = bytes as f64;
    if value >= GIB {
        format!("{:.1} GiB", value / GIB)
    } else if value >= MIB {
        format!("{:.1} MiB", value / MIB)
    } else if value >= KIB {
        format!("{:.1} KiB", value / KIB)
    } else {
        format!("{bytes} B")
    }
}
