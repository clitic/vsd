use std::{path::PathBuf, time::Duration};

use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, ClipboardItem, Div, ElementId, Entity,
    Focusable as _, Hsla, InteractiveElement as _, IntoElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Colorize as _, Disableable as _, Icon, Sizable as _, Size,
        StyledExt as _, Theme, ThemeColor, ThemeMode, ThemeStyled as _, WindowExt as _,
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
    px, rgb, transparent_black,
};

use crate::{core::settings::active_language, i18n};

fn hex(v: u32) -> Hsla {
    rgb(v).into()
}

pub fn apply_dracula_theme(cx: &mut App) {
    let mut c = *ThemeColor::dark();
    let (bg, chrome, surface, alt_row) =
        (hex(0x282a36), hex(0x21222c), hex(0x313442), hex(0x2d303d));
    let (muted, line, line_active, comment) =
        (hex(0x3a3e50), hex(0x44475a), hex(0x4d5066), hex(0x6272a4));
    let (fg, white, muted_fg, trans) = (
        hex(0xf8f8f2),
        hex(0xffffff),
        hex(0x9ea8d1),
        transparent_black(),
    );
    let (purple, purple_h, purple_a) = (hex(0xbd93f9), hex(0xcaa9fa), hex(0xab7df6));
    let (cyan, green, orange, red, yellow, pink) = (
        hex(0x8be9fd),
        hex(0x50fa7b),
        hex(0xffb86c),
        hex(0xff5555),
        hex(0xf1fa8c),
        hex(0xff79c6),
    );

    c.background = bg;
    c.foreground = fg;
    c.border = line;
    c.input = hex(0x565a72);
    c.ring = purple;
    c.caret = purple;
    c.selection = comment.alpha(0.3);
    c.drag_border = purple;
    c.drop_target = purple.alpha(0.15);
    c.overlay = hex(0x191a21).alpha(0.7);
    c.window_border = line;
    c.group_box = surface;
    c.group_box_foreground = fg;
    c.popover = chrome;
    c.popover_foreground = fg;
    c.accordion = muted;
    c.skeleton = hex(0x383a4d);
    c.description_list_label = muted;
    c.description_list_label_foreground = muted_fg;
    c.accent = line;
    c.accent_foreground = fg;
    c.muted = muted;
    c.muted_foreground = muted_fg;
    c.secondary = muted;
    c.secondary_hover = line;
    c.secondary_active = line_active;
    c.secondary_foreground = fg;
    c.primary = purple;
    c.primary_hover = purple_h;
    c.primary_active = purple_a;
    c.primary_foreground = white;
    c.button = line.mix_oklab(trans, 0.3);
    c.button_hover = line.mix_oklab(trans, 0.5);
    c.button_active = line.mix_oklab(trans, 0.7);
    c.button_foreground = fg;
    c.button_primary = purple;
    c.button_primary_hover = purple_h;
    c.button_primary_active = purple_a;
    c.button_primary_foreground = white;
    c.button_secondary = muted;
    c.button_secondary_hover = line;
    c.button_secondary_active = line_active;
    c.button_secondary_foreground = fg;
    macro_rules! status_color {
        ($base:ident, $hov:ident, $act:ident, $fg_f:ident, $btn:ident, $btn_h:ident, $btn_a:ident, $btn_fg:ident, $col:expr, $ch:expr, $ca:expr, $text:expr) => {
            c.$base = $col;
            c.$hov = $ch;
            c.$act = $ca;
            c.$fg_f = $text;
            c.$btn = $col.mix_oklab(trans, 0.2);
            c.$btn_h = $col.mix_oklab(trans, 0.3);
            c.$btn_a = $col.mix_oklab(trans, 0.4);
            c.$btn_fg = $col;
        };
    }
    status_color!(
        info,
        info_hover,
        info_active,
        info_foreground,
        button_info,
        button_info_hover,
        button_info_active,
        button_info_foreground,
        cyan,
        hex(0xa4f0fe),
        hex(0x6be1fb),
        bg
    );
    status_color!(
        success,
        success_hover,
        success_active,
        success_foreground,
        button_success,
        button_success_hover,
        button_success_active,
        button_success_foreground,
        green,
        hex(0x69fb8f),
        hex(0x38f567),
        bg
    );
    status_color!(
        warning,
        warning_hover,
        warning_active,
        warning_foreground,
        button_warning,
        button_warning_hover,
        button_warning_active,
        button_warning_foreground,
        orange,
        hex(0xffc68a),
        hex(0xffa94d),
        bg
    );
    status_color!(
        danger,
        danger_hover,
        danger_active,
        danger_foreground,
        button_danger,
        button_danger_hover,
        button_danger_active,
        button_danger_foreground,
        red,
        hex(0xff6e6e),
        hex(0xf03e3e),
        white
    );
    c.link = purple;
    c.link_hover = purple_h;
    c.link_active = purple_a;
    c.sidebar = chrome;
    c.sidebar_foreground = fg;
    c.sidebar_border = line;
    c.sidebar_accent = line;
    c.sidebar_accent_foreground = fg;
    c.sidebar_primary = purple;
    c.sidebar_primary_foreground = white;
    c.title_bar = chrome;
    c.title_bar_border = line;
    c.status_bar = chrome;
    c.status_bar_border = line;
    c.tab = trans;
    c.tab_active = bg;
    c.tab_active_foreground = fg;
    c.tab_bar = muted;
    c.tab_bar_segmented = muted;
    c.tab_foreground = muted_fg;
    c.switch = line;
    c.switch_thumb = fg;
    c.progress_bar = purple;
    c.slider_bar = purple;
    c.slider_thumb = fg;
    c.scrollbar = muted;
    c.scrollbar_thumb = line;
    c.scrollbar_thumb_hover = comment;
    c.table = bg;
    c.table_active = purple.alpha(0.14);
    c.table_active_border = purple;
    c.table_even = alt_row;
    c.table_head = muted;
    c.table_head_foreground = fg;
    c.table_foot = muted;
    c.table_foot_foreground = muted_fg;
    c.table_hover = line.alpha(0.35);
    c.table_row_border = line;
    c.list = bg;
    c.list_active = purple.alpha(0.14);
    c.list_active_border = purple;
    c.list_even = alt_row;
    c.list_head = muted;
    c.list_hover = line.alpha(0.35);
    c.list_highlight_foreground = fg;
    c.red = red;
    c.red_light = hex(0xff6e6e);
    c.green = green;
    c.green_light = hex(0x69fb8f);
    c.blue = purple;
    c.blue_light = purple_h;
    c.yellow = yellow;
    c.yellow_light = hex(0xf5fcab);
    c.magenta = pink;
    c.magenta_light = hex(0xff92d0);
    c.cyan = cyan;
    c.cyan_light = hex(0xa4f0fe);
    c.chart_1 = purple;
    c.chart_2 = cyan;
    c.chart_3 = green;
    c.chart_4 = pink;
    c.chart_5 = orange;
    c.chart_bullish = green;
    c.chart_bearish = red;
    c.chart_grid = line.alpha(0.6);

    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| theme.colors = c);
}

pub fn row() -> Div {
    h_flex().w_full().min_w_0()
}

pub fn col() -> Div {
    v_flex().w_full().min_w_0()
}

pub fn new_input(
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

pub fn error_alert(id: impl Into<SharedString>, msg: impl Into<SharedString>) -> AnyElement {
    Alert::error(id.into(), msg.into())
        .with_size(Size::Small)
        .into_any_element()
}

pub fn warn_alert(id: impl Into<SharedString>, msg: impl Into<SharedString>) -> AnyElement {
    Alert::warning(id.into(), msg.into())
        .with_size(Size::Small)
        .into_any_element()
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

pub fn page_enter<E: IntoElement + Styled + 'static>(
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

pub fn card_enter<E: IntoElement + Styled + 'static>(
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

pub fn page_header(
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
    col()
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
    a11y: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .icon(Icon::new(icon))
        .accessibility_label(a11y.into())
}

pub fn copy_button(
    id: impl Into<ElementId>,
    value: String,
    a11y: impl Into<SharedString>,
    notice: fn(i18n::Language) -> &'static str,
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

pub fn bordered_list(children: impl IntoIterator<Item = impl IntoElement>, cx: &App) -> AnyElement {
    col()
        .overflow_hidden()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .children(children)
        .into_any_element()
}

pub fn grouped_card(title: Option<&'static str>, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    let divider = cx.theme().border.opacity(0.35);
    let mut stack = col().gap_3();
    for (ix, item) in rows.into_iter().enumerate() {
        let wrapped = if ix > 0 {
            col().pt_3().border_t_1().border_color(divider).child(item)
        } else {
            col().child(item)
        };
        stack = stack.child(wrapped);
    }
    GroupBox::new()
        .fill()
        .when_some(title, |g, t| g.title(t))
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

pub fn multiline_textarea(
    state: &Entity<TextareaState>,
    disabled: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let focus = state.read(cx).focus_handle(cx).clone();
    let focused = !disabled && focus.is_focused(window);
    let theme = cx.theme();
    let bg = if disabled {
        theme.input.mix_oklab(theme.transparent, 0.8)
    } else {
        theme.input_background()
    };

    col()
        .relative()
        .h_24()
        .rounded(theme.radius)
        .border_1()
        .border_color(if focused { theme.ring } else { theme.input })
        .bg(bg)
        .py_1p5()
        .when(focused, |el| el.focus_ring_style(window, cx))
        .when(!disabled, |el| {
            el.on_mouse_down(MouseButton::Left, move |_, w, cx| focus.focus(w, cx))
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
    let err_id: SharedString = error_id.into();
    col()
        .gap_1()
        .child(field_label(
            i18n::common::http_headers(active_language(cx)),
            cx,
        ))
        .child(multiline_textarea(state, false, window, cx))
        .when_some(error, |el, err| {
            el.child(div().pt_1p5().child(error_alert(err_id, err)))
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
