use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement, SharedString,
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
use crate::{drm::StreamEncryptionInfo, motion::card_enter, widgets::field_label};

impl SaveView {
    const STREAM_COL_PRIMARY_W: f32 = 92.0;
    const STREAM_COL_BANDWIDTH_W: f32 = 88.0;
    const STREAM_COL_CODEC_W: f32 = 124.0;
    const STREAM_COL_RATE_W: f32 = 72.0;
    const STREAM_COL_DURATION_W: f32 = 120.0;

    pub(super) fn render_streams_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(loaded) = &self.loaded else {
            return div().into_any_element();
        };

        let selected_count = self.selected_indices.len();
        let total_count = loaded.master.streams.len();
        let is_default_selection = self.selected_indices == self.default_selected_indices;

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .flex_wrap()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child("Available Streams"),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{selected_count} of {total_count} selected")),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("fmt-select-all")
                                    .ghost()
                                    .xsmall()
                                    .label("All")
                                    .disabled(total_count == 0 || selected_count == total_count)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.select_all_streams(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("fmt-select-none")
                                    .ghost()
                                    .xsmall()
                                    .label("None")
                                    .disabled(selected_count == 0)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.clear_selected_streams(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("fmt-select-reset")
                                    .ghost()
                                    .xsmall()
                                    .label("Reset")
                                    .disabled(total_count == 0 || is_default_selection)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.reset_selected_streams(window, cx);
                                    })),
                            ),
                    ),
            );

        let groups = [
            (MediaType::Video, "Video"),
            (MediaType::Audio, "Audio"),
            (MediaType::Subtitles, "Subtitles"),
            (MediaType::Undefined, "Other"),
        ];

        let mut group_blocks = Vec::new();
        for (media_type, label) in groups {
            let matching: Vec<&StreamSummary> = self
                .stream_summaries
                .iter()
                .filter(|s| s.media_type == media_type)
                .collect();
            if matching.is_empty() {
                continue;
            }

            let count = matching.len();
            let rows: Vec<AnyElement> = matching
                .into_iter()
                .map(|summary| {
                    let enc_info = loaded.encryption_infos.get(summary.index);
                    self.render_stream_row(summary, enc_info, cx)
                })
                .collect();

            group_blocks.push(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1p5()
                    .child(field_label(format!("{label} ({count})"), cx))
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().background)
                            .child(self.render_stream_group_header(&media_type, cx))
                            .children(rows),
                    )
                    .into_any_element(),
            );
        }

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
                            .child("No streams found in playlist."),
                    )
                })
                .children(group_blocks),
        );

        card_enter(content, "save-streams-card", cx)
    }

    fn render_stream_group_header(
        &self,
        media_type: &MediaType,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cells: Vec<AnyElement> = match media_type {
            MediaType::Video => vec![
                Self::stream_header_cell("Resolution", Some(Self::STREAM_COL_PRIMARY_W), false, cx),
                Self::stream_header_cell(
                    "Bandwidth",
                    Some(Self::STREAM_COL_BANDWIDTH_W),
                    false,
                    cx,
                ),
                Self::stream_header_cell("Codec", Some(Self::STREAM_COL_CODEC_W), false, cx),
                Self::stream_header_cell("FPS", Some(Self::STREAM_COL_RATE_W), false, cx),
                Self::stream_header_cell("Default KID", None, false, cx),
                Self::stream_header_cell("Duration", Some(Self::STREAM_COL_DURATION_W), true, cx),
            ],
            MediaType::Audio => vec![
                Self::stream_header_cell("Language", Some(Self::STREAM_COL_PRIMARY_W), false, cx),
                Self::stream_header_cell(
                    "Bandwidth",
                    Some(Self::STREAM_COL_BANDWIDTH_W),
                    false,
                    cx,
                ),
                Self::stream_header_cell("Codec", Some(Self::STREAM_COL_CODEC_W), false, cx),
                Self::stream_header_cell("Channels", Some(Self::STREAM_COL_RATE_W), false, cx),
                Self::stream_header_cell("Default KID", None, false, cx),
                Self::stream_header_cell("Duration", Some(Self::STREAM_COL_DURATION_W), true, cx),
            ],
            MediaType::Subtitles => vec![
                Self::stream_header_cell("Language", Some(Self::STREAM_COL_PRIMARY_W), false, cx),
                Self::stream_header_cell("Codec", None, false, cx),
                Self::stream_header_cell("Duration", Some(Self::STREAM_COL_DURATION_W), true, cx),
            ],
            MediaType::Undefined => vec![
                Self::stream_header_cell("Stream", None, false, cx),
                Self::stream_header_cell("Duration", Some(Self::STREAM_COL_DURATION_W), true, cx),
            ],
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
                    .children(cells),
            )
            .into_any_element()
    }

    fn stream_header_cell(
        label: &'static str,
        width: Option<f32>,
        align_end: bool,
        cx: &App,
    ) -> AnyElement {
        let base = if let Some(w) = width {
            div().w(px(w)).flex_shrink_0()
        } else {
            div().flex_1().min_w_0()
        };
        let inner = h_flex()
            .w_full()
            .when(align_end, |el| el.justify_end())
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(cx.theme().muted_foreground)
                    .child(label),
            );
        base.child(inner).into_any_element()
    }

    fn stream_stat_cell(
        value: String,
        width: Option<f32>,
        is_primary: bool,
        is_mono: bool,
        cx: &App,
    ) -> AnyElement {
        let is_missing = value.is_empty() || value == "-";
        let display = if value.is_empty() {
            "-".to_owned()
        } else {
            value
        };
        let base = if let Some(w) = width {
            div().w(px(w)).flex_shrink_0()
        } else {
            div().flex_1().min_w_0()
        };
        let mut text = div()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(display);
        text = if is_primary {
            text.text_sm().font_medium().text_color(if is_missing {
                cx.theme().muted_foreground
            } else {
                cx.theme().foreground
            })
        } else {
            text.text_xs().text_color(if is_missing {
                cx.theme().muted_foreground
            } else {
                cx.theme().foreground.opacity(0.85)
            })
        };
        if is_mono && !is_missing {
            text = text.font_family(cx.theme().mono_font_family.clone());
        }
        base.child(text).into_any_element()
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
            .unwrap_or("-")
            .to_owned();
        let has_default_kid = default_kid != "-";

        let duration_label = (!summary.live && summary.segment_count > 0)
            .then(|| format_duration_hms(summary.total_duration_secs));

        let trailing_cell = h_flex()
            .w(px(Self::STREAM_COL_DURATION_W))
            .flex_shrink_0()
            .items_center()
            .justify_end()
            .gap_2()
            .when(is_encrypted && !has_default_kid, |el| {
                el.child(Tag::secondary().small().child("Encrypted"))
            })
            .when(summary.live, |el| {
                el.child(Tag::danger().small().child("LIVE"))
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
            MediaType::Video => {
                let res = if summary.primary_label == "Video" {
                    "-".to_owned()
                } else {
                    summary.primary_label.clone()
                };
                vec![
                    Self::stream_stat_cell(res, Some(Self::STREAM_COL_PRIMARY_W), true, false, cx),
                    Self::stream_stat_cell(
                        summary.bandwidth_label.clone(),
                        Some(Self::STREAM_COL_BANDWIDTH_W),
                        false,
                        false,
                        cx,
                    ),
                    Self::stream_stat_cell(
                        summary.codecs_label.clone(),
                        Some(Self::STREAM_COL_CODEC_W),
                        false,
                        false,
                        cx,
                    ),
                    Self::stream_stat_cell(
                        summary.extra_label.clone(),
                        Some(Self::STREAM_COL_RATE_W),
                        false,
                        false,
                        cx,
                    ),
                    Self::stream_stat_cell(default_kid, None, false, true, cx),
                ]
            }
            MediaType::Audio => vec![
                Self::stream_stat_cell(
                    summary.primary_label.clone(),
                    Some(Self::STREAM_COL_PRIMARY_W),
                    true,
                    false,
                    cx,
                ),
                Self::stream_stat_cell(
                    summary.bandwidth_label.clone(),
                    Some(Self::STREAM_COL_BANDWIDTH_W),
                    false,
                    false,
                    cx,
                ),
                Self::stream_stat_cell(
                    summary.codecs_label.clone(),
                    Some(Self::STREAM_COL_CODEC_W),
                    false,
                    false,
                    cx,
                ),
                Self::stream_stat_cell(
                    summary.extra_label.clone(),
                    Some(Self::STREAM_COL_RATE_W),
                    false,
                    false,
                    cx,
                ),
                Self::stream_stat_cell(default_kid, None, false, true, cx),
            ],
            MediaType::Subtitles => vec![
                Self::stream_stat_cell(
                    summary.primary_label.clone(),
                    Some(Self::STREAM_COL_PRIMARY_W),
                    true,
                    false,
                    cx,
                ),
                Self::stream_stat_cell(summary.codecs_label.clone(), None, false, false, cx),
            ],
            MediaType::Undefined => vec![Self::stream_stat_cell(
                summary.primary_label.clone(),
                None,
                true,
                false,
                cx,
            )],
        };
        cells.push(trailing_cell);

        h_flex()
            .id(SharedString::from(format!(
                "stream-row-{}-{}",
                ix, summary.id
            )))
            .w_full()
            .min_w_0()
            .items_center()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(if checked { active_bg } else { default_bg })
            .hover(move |s| s.bg(if checked { active_hover_bg } else { hover_bg }))
            .child(
                div().pl_3().py_2().flex_shrink_0().cursor_pointer().child(
                    Checkbox::new(SharedString::from(format!(
                        "stream-cb-{}-{}",
                        ix, summary.id
                    )))
                    .checked(checked)
                    .on_change(cx.listener(
                        move |this, next_checked: &bool, window, cx| {
                            this.set_stream_selected(ix, *next_checked, window, cx);
                        },
                    )),
                ),
            )
            .child(
                h_flex()
                    .id(SharedString::from(format!(
                        "stream-body-{}-{}",
                        ix, summary.id
                    )))
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .pl_2()
                    .pr_3()
                    .py_2()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_stream(ix, window, cx);
                    }))
                    .children(cells),
            )
            .into_any_element()
    }
}
