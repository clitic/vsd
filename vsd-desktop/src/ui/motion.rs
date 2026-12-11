use std::time::Duration;

use gpui_kit::{
    AnyElement, App, ElementId, IntoElement, Styled,
    component::{
        ActiveTheme as _,
        animation::{EffectTransition, ease_out_cubic},
    },
    px,
};

/// Smooth fade + short vertical entrance for top-level view transitions.
/// Respects the platform reduced-motion setting.
pub fn page_enter<E: IntoElement + Styled + 'static>(
    element: E,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnyElement {
    if cx.reduce_motion() {
        return element.into_any_element();
    }

    let duration = cx.theme().motion_tokens().duration_normal;
    let duration = if duration.is_zero() {
        Duration::from_millis(200)
    } else {
        duration
    };

    EffectTransition::new(duration)
        .ease(ease_out_cubic)
        .fade(0.0, 1.0)
        .slide_y(px(6.), px(0.))
        .apply(element.relative(), id)
        .into_any_element()
}

/// Subtle entrance transition for newly inserted cards or panels.
pub fn card_enter<E: IntoElement + Styled + 'static>(
    element: E,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnyElement {
    if cx.reduce_motion() {
        return element.into_any_element();
    }

    let duration = cx.theme().motion_tokens().duration_fast;
    let duration = if duration.is_zero() {
        Duration::from_millis(140)
    } else {
        duration
    };

    EffectTransition::new(duration)
        .ease(ease_out_cubic)
        .fade(0.0, 1.0)
        .slide_y(px(4.), px(0.))
        .apply(element.relative(), id)
        .into_any_element()
}
