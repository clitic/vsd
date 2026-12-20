pub mod about;
pub mod capture;
pub mod downloads;
pub mod license;
pub mod save;
pub mod settings;

use gpui_kit::{
    AnyElement, App, Div, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement, SharedString, Styled, Window,
    component::{
        ActiveTheme as _, Sizable as _, h_flex,
        input::{InputState, TextareaState},
        scroll::ScrollableElement as _,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use crate::{
    core::http::parse_headers_lines,
    ui::{ellipsis_div, page_header, row},
};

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
