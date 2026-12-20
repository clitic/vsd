use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement, ParentElement,
    StatefulInteractiveElement as _, Styled,
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, rems,
};
use vsd::playlist::{KeyMethod, MediaType};

use super::{
    SaveView,
    playlist::{StreamSummary, format_duration_hms},
};
use crate::{
    core::{
        STREAM_TYPE_ORDER, drm::StreamEncryptionInfo, format_media_group, settings::active_language,
    },
    i18n,
    ui::{bordered_list, card_enter, card_title, field_label},
};

const COL_PRIMARY: Option<f32> = Some(92.0);
const COL_BANDWIDTH: Option<f32> = Some(88.0);
const COL_CODEC: Option<f32> = Some(124.0);
const COL_RATE: Option<f32> = Some(72.0);
const COL_DURATION: f32 = 120.0;

fn col_slot(width: Option<f32>) -> Div {
    match width {
        Some(w) => div().w(px(w)).flex_shrink_0(),
        None => div().flex_1().min_w_0(),
    }
}

fn header_cell(label: &'static str, width: Option<f32>, align_end: bool, cx: &App) -> AnyElement {
    col_slot(width)
        .child(
            h_flex()
                .w_full()
                .when(align_end, |el| el.justify_end())
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .child(label),
                ),
        )
        .into_any_element()
}

fn stat_cell(value: &str, width: Option<f32>, primary: bool, mono: bool, cx: &App) -> AnyElement {
    let missing = value.is_empty() || value == "-";
    let display = if value.is_empty() { "-" } else { value }.to_owned();
    let fg = if missing {
        cx.theme().muted_foreground
    } else if primary {
        cx.theme().foreground
    } else {
        cx.theme().foreground.opacity(0.85)
    };
    let text = div()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_color(fg)
        .map(|el| {
            if primary {
                el.text_sm().font_medium()
            } else {
                el.text_xs()
            }
        })
        .when(mono && !missing, |el| {
            el.font_family(cx.theme().mono_font_family.clone())
        })
        .child(display);
    col_slot(width).child(text).into_any_element()
}

impl SaveView {
    pub(super) fn render_streams_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(loaded) = &self.loaded else {
            return div().into_any_element();
        };
        let l = active_language(cx);
        let selected_count = self.selected_indices.len();
        let total_count = loaded.master.streams.len();
        let is_default = self.selected_indices == self.default_selected_indices;

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .flex_wrap()
            .child(card_title(i18n::save::available_streams(l), cx))
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(i18n::save::selected_count(l, selected_count, total_count)),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("fmt-select-all")
                                    .ghost()
                                    .xsmall()
                                    .label(i18n::save::select_all(l))
                                    .disabled(total_count == 0 || selected_count == total_count)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.selected_indices =
                                            (0..this.stream_summaries.len()).collect();
                                        this.refresh_selection_state(w, cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("fmt-select-none")
                                    .ghost()
                                    .xsmall()
                                    .label(i18n::save::select_none(l))
                                    .disabled(selected_count == 0)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.selected_indices.clear();
                                        this.refresh_selection_state(w, cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("fmt-select-reset")
                                    .ghost()
                                    .xsmall()
                                    .label(i18n::save::select_reset(l))
                                    .disabled(total_count == 0 || is_default)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.selected_indices =
                                            this.default_selected_indices.clone();
                                        this.refresh_selection_state(w, cx);
                                        cx.notify();
                                    })),
                            ),
                    ),
            );

        let group_blocks: Vec<AnyElement> = STREAM_TYPE_ORDER
            .iter()
            .filter_map(|mt| {
                let matching: Vec<&StreamSummary> = self
                    .stream_summaries
                    .iter()
                    .filter(|s| s.media_type == *mt)
                    .collect();
                if matching.is_empty() {
                    return None;
                }
                let count = matching.len();
                let mut rows = Vec::with_capacity(count + 1);
                rows.push(Self::render_group_header(mt, cx));
                for summary in matching {
                    rows.push(self.render_stream_row(
                        summary,
                        loaded.encryption_infos.get(summary.index),
                        cx,
                    ));
                }
                Some(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_1p5()
                        .child(field_label(format_media_group(l, mt, count), cx))
                        .child(bordered_list(rows, cx))
                        .into_any_element(),
                )
            })
            .collect();

        let content = GroupBox::new().fill().child(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .child(header)
                .when(group_blocks.is_empty(), |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(i18n::save::no_streams_found(l)),
                    )
                })
                .children(group_blocks),
        );
        card_enter(content, "save-streams-card", cx)
    }

    fn render_group_header(media_type: &MediaType, cx: &App) -> AnyElement {
        let l = active_language(cx);
        let dur_col = (i18n::save::col_duration(l), Some(COL_DURATION), true);
        let cols: Vec<(&'static str, Option<f32>, bool)> = match media_type {
            MediaType::Video => vec![
                (i18n::save::col_resolution(l), COL_PRIMARY, false),
                (i18n::save::col_bandwidth(l), COL_BANDWIDTH, false),
                (i18n::save::col_codec(l), COL_CODEC, false),
                (i18n::save::col_fps(l), COL_RATE, false),
                (i18n::save::col_default_kid(l), None, false),
                dur_col,
            ],
            MediaType::Audio => vec![
                (i18n::save::col_language(l), COL_PRIMARY, false),
                (i18n::save::col_bandwidth(l), COL_BANDWIDTH, false),
                (i18n::save::col_codec(l), COL_CODEC, false),
                (i18n::save::col_channels(l), COL_RATE, false),
                (i18n::save::col_default_kid(l), None, false),
                dur_col,
            ],
            MediaType::Subtitles => vec![
                (i18n::save::col_language(l), COL_PRIMARY, false),
                (i18n::save::col_codec(l), None, false),
                dur_col,
            ],
            MediaType::Undefined => vec![(i18n::save::col_stream(l), None, false), dur_col],
        };
        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .bg(cx.theme().group_box.opacity(0.6))
            .child(
                div()
                    .pl_3()
                    .py_1p5()
                    .flex_shrink_0()
                    .child(div().w(rems(1.)).h(rems(1.))),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .pl_2()
                    .pr_3()
                    .py_1p5()
                    .children(
                        cols.into_iter()
                            .map(|(label, w, end)| header_cell(label, w, end, cx)),
                    ),
            )
            .into_any_element()
    }

    fn render_stream_row(
        &self,
        summary: &StreamSummary,
        enc_info: Option<&StreamEncryptionInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ix = summary.index;
        let checked = self.selected_indices.contains(&ix);
        let active_bg = cx.theme().list_active;
        let active_hover_bg = cx.theme().primary.alpha(0.20);
        let default_bg = cx.theme().background;
        let hover_bg = cx.theme().list_hover;
        let is_encrypted = enc_info.is_some_and(|e| !matches!(e.method, KeyMethod::None));
        let default_kid = enc_info
            .and_then(|e| e.default_kid.as_deref())
            .filter(|k| !k.is_empty())
            .unwrap_or("-");
        let duration_label = (!summary.live && summary.segment_count > 0)
            .then(|| format_duration_hms(summary.total_duration_secs));
        let l = active_language(cx);

        let trailing = h_flex()
            .w(px(COL_DURATION))
            .flex_shrink_0()
            .items_center()
            .justify_end()
            .gap_2()
            .when(is_encrypted && default_kid == "-", |el| {
                el.child(Tag::secondary().small().child(i18n::save::tag_encrypted(l)))
            })
            .when(summary.live, |el| {
                el.child(Tag::danger().small().child(i18n::save::tag_live(l)))
            })
            .when_some(duration_label, |el, dur| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().foreground.opacity(0.85))
                        .child(dur),
                )
            })
            .into_any_element();

        let mut cells: Vec<AnyElement> = match summary.media_type {
            MediaType::Video | MediaType::Audio => {
                let primary =
                    if summary.media_type == MediaType::Video && summary.primary_label == "Video" {
                        "-"
                    } else {
                        summary.primary_label.as_str()
                    };
                vec![
                    stat_cell(primary, COL_PRIMARY, true, false, cx),
                    stat_cell(&summary.bandwidth_label, COL_BANDWIDTH, false, false, cx),
                    stat_cell(&summary.codecs_label, COL_CODEC, false, false, cx),
                    stat_cell(&summary.extra_label, COL_RATE, false, false, cx),
                    stat_cell(default_kid, None, false, true, cx),
                ]
            }
            MediaType::Subtitles => vec![
                stat_cell(&summary.primary_label, COL_PRIMARY, true, false, cx),
                stat_cell(&summary.codecs_label, None, false, false, cx),
            ],
            MediaType::Undefined => vec![stat_cell(&summary.primary_label, None, true, false, cx)],
        };
        cells.push(trailing);

        h_flex()
            .id(summary.row_id.clone())
            .w_full()
            .min_w_0()
            .items_center()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(if checked { active_bg } else { default_bg })
            .hover(move |s| s.bg(if checked { active_hover_bg } else { hover_bg }))
            .child(
                div().pl_3().py_2().flex_shrink_0().cursor_pointer().child(
                    Checkbox::new(summary.cb_id.clone())
                        .checked(checked)
                        .on_change(cx.listener(move |this, next, w, cx| {
                            this.set_stream_selected(ix, *next, w, cx)
                        })),
                ),
            )
            .child(
                h_flex()
                    .id(summary.body_id.clone())
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .pl_2()
                    .pr_3()
                    .py_2()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, w, cx| this.toggle_stream(ix, w, cx)))
                    .children(cells),
            )
            .into_any_element()
    }
}
