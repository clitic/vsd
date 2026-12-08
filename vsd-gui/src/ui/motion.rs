use std::time::Duration;

use gpui_kit::{
    AnyElement, App, ElementId, Hsla, InteractiveElement as _, IntoElement, Styled, Window,
    base::motion::{
        Easing, IterationCount, Keyframe, Keyframes, PlaybackDirection, Timing, animate_keyframes,
    },
    component::{
        ActiveTheme as _,
        animation::{EffectTransition, ease_out_cubic},
    },
    div, px,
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

/// Animated pulsing dot indicator for live network capture or active downloads.
pub fn pulsing_dot(
    id: impl Into<ElementId>,
    color: Hsla,
    active: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id: ElementId = id.into();
    let opacity = if active && !cx.reduce_motion() {
        let keyframes = Keyframes::try_new([Keyframe::new(0.0f32, 0.35), Keyframe::new(1.0f32, 1.0)])
            .expect("valid pulsing dot keyframes");
        let timing = Timing::new(Duration::from_millis(900))
            .iterations(IterationCount::Infinite)
            .direction(PlaybackDirection::Alternate)
            .ease(Easing::EaseInOut);
        animate_keyframes(id.clone(), &keyframes, timing, window, cx).value
    } else if active {
        1.0
    } else {
        0.45
    };

    div()
        .id(id)
        .w(px(8.))
        .h(px(8.))
        .rounded_full()
        .bg(color.opacity(opacity))
        .into_any_element()
}
