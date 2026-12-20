use gpui_kit::{
    AnyElement, App, Hsla, IntoElement, ParentElement, Styled,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, progress::Progress,
        tag::Tag, v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use super::{
    DownloadJobSnapshot, DownloadStatus, DownloadsView, StreamDownloadStatus,
    StreamProgressSnapshot,
};
use crate::i18n::{self, lang};

impl DownloadsView {
    fn progress_color(status: DownloadStatus, cx: &App) -> Hsla {
        match status {
            DownloadStatus::Muxing => cx.theme().info,
            DownloadStatus::Paused | DownloadStatus::Pausing => cx.theme().warning,
            DownloadStatus::Completed => cx.theme().success,
            DownloadStatus::Failed => cx.theme().danger,
            DownloadStatus::Queued | DownloadStatus::Downloading => cx.theme().primary,
        }
    }

    fn focused_stream(job: &DownloadJobSnapshot) -> Option<(usize, &StreamProgressSnapshot)> {
        let total = job.streams.len();
        if total == 0 {
            return None;
        }
        job.streams
            .iter()
            .enumerate()
            .find(|(_, s)| s.status == StreamDownloadStatus::Downloading)
            .or_else(|| {
                job.streams.iter().enumerate().find(|(_, s)| {
                    matches!(
                        s.status,
                        StreamDownloadStatus::Failed | StreamDownloadStatus::Paused
                    )
                })
            })
            .or_else(|| {
                job.streams
                    .iter()
                    .enumerate()
                    .find(|(_, s)| s.status == StreamDownloadStatus::Pending)
            })
            .or_else(|| Some((total - 1, &job.streams[total - 1])))
    }

    pub(super) fn stream_status_tag(
        status: StreamDownloadStatus,
        cx: &App,
    ) -> Option<(&'static str, Tag)> {
        match status {
            StreamDownloadStatus::Pending
            | StreamDownloadStatus::Downloading
            | StreamDownloadStatus::Paused
            | StreamDownloadStatus::Completed => None,
            StreamDownloadStatus::Failed => {
                Some((i18n::downloads_stream_failed(lang(cx)), Tag::danger()))
            }
        }
    }

    fn stream_progress_color(status: StreamDownloadStatus, cx: &App) -> Hsla {
        match status {
            StreamDownloadStatus::Paused => cx.theme().warning,
            StreamDownloadStatus::Completed => cx.theme().success,
            StreamDownloadStatus::Failed => cx.theme().danger,
            StreamDownloadStatus::Pending | StreamDownloadStatus::Downloading => cx.theme().primary,
        }
    }

    pub(super) fn render_progress_stack(job: &DownloadJobSnapshot, cx: &App) -> AnyElement {
        let l = lang(cx);
        let id = job.id;
        let is_muxing = matches!(job.status, DownloadStatus::Muxing);
        let overall_color = Self::progress_color(job.status, cx);
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;

        let overall_icon = match job.status {
            DownloadStatus::Completed => LucideIcon::CircleCheck,
            DownloadStatus::Muxing => LucideIcon::Clapperboard,
            DownloadStatus::Paused | DownloadStatus::Pausing => LucideIcon::Pause,
            DownloadStatus::Failed => LucideIcon::CircleAlert,
            DownloadStatus::Queued | DownloadStatus::Downloading => LucideIcon::Download,
        };
        let overall_right = if is_muxing {
            i18n::downloads_status_label(l, DownloadStatus::Muxing).to_owned()
        } else {
            format!("{:.1}%", job.overall_percent)
        };

        let overall_row = v_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_1p5()
                            .items_center()
                            .child(Icon::new(overall_icon).xsmall().text_color(muted))
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(fg)
                                    .child(i18n::downloads_overall(l)),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .font_medium()
                            .text_color(fg.opacity(0.9))
                            .child(overall_right),
                    ),
            )
            .child(
                Progress::new(("job-overall-prog", id))
                    .value(job.overall_percent)
                    .loading(is_muxing)
                    .color(overall_color)
                    .accessibility_label(i18n::downloads_overall_prog_a11y(l))
                    .small(),
            );

        let stream_sub_bar = if matches!(
            job.status,
            DownloadStatus::Muxing | DownloadStatus::Completed
        ) {
            None
        } else {
            Self::focused_stream(job).map(|(stream_ix, st)| {
                let total_streams = job.streams.len();
                let all_streams_done = total_streams > 1
                    && job
                        .streams
                        .iter()
                        .all(|s| s.status == StreamDownloadStatus::Completed);

                let (sub_icon, sub_label, sub_parts, sub_pct, sub_percent, sub_color) =
                    if all_streams_done {
                        (
                            LucideIcon::ListChecks,
                            i18n::downloads_all_streams_done(l, total_streams),
                            None,
                            "100.0%".to_string(),
                            100.0f32,
                            cx.theme().success,
                        )
                    } else {
                        let label = if total_streams > 1 {
                            i18n::downloads_stream_item_label(
                                l,
                                stream_ix + 1,
                                total_streams,
                                &st.label,
                            )
                        } else {
                            st.label.clone()
                        };
                        let parts = (st.total_parts > 0)
                            .then(|| format!("{}/{}", st.downloaded_parts, st.total_parts));
                        (
                            Self::media_type_icon(&st.media_type),
                            label,
                            parts,
                            format!("{:.1}%", st.percent),
                            st.percent,
                            Self::stream_progress_color(st.status, cx),
                        )
                    };

                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1p5()
                                    .items_center()
                                    .child(Icon::new(sub_icon).xsmall().text_color(muted))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(sub_label),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .gap_3()
                                    .items_center()
                                    .when_some(sub_parts, |el, parts| {
                                        el.child(Self::stat_item(
                                            LucideIcon::Layers,
                                            parts,
                                            muted,
                                            muted,
                                        ))
                                    })
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(fg.opacity(0.85))
                                            .child(sub_pct),
                                    ),
                            ),
                    )
                    .child(
                        Progress::new(("job-stream-subprog", id))
                            .value(sub_percent)
                            .color(sub_color)
                            .accessibility_label(i18n::downloads_stream_prog_a11y(l))
                            .with_size(Size::XSmall),
                    )
            })
        };

        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(overall_row)
            .children(stream_sub_bar)
            .into_any_element()
    }
}
