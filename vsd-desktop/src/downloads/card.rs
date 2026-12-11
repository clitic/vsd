use gpui_kit::{
    AnyElement, App, Context, Hsla, IntoElement, ParentElement, SharedString, Styled,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        notification::Notification,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use vsd::{playlist::MediaType, progress::Eta};

use super::{DownloadJobSnapshot, DownloadStatus, DownloadsView};
use crate::{
    motion::card_enter,
    widgets::{collapsible_section, format_bytes},
};

impl DownloadsView {
    fn format_elapsed(secs: u64) -> String {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        let s = secs % 60;
        if h > 0 {
            format!("{h}h {m:02}m {s:02}s")
        } else if m > 0 {
            format!("{m}m {s:02}s")
        } else {
            format!("{s}s")
        }
    }

    fn status_tag(status: DownloadStatus) -> Option<Tag> {
        match status {
            DownloadStatus::Queued => Some(Tag::secondary()),
            DownloadStatus::Downloading
            | DownloadStatus::Muxing
            | DownloadStatus::Pausing
            | DownloadStatus::Paused
            | DownloadStatus::Completed => None,
            DownloadStatus::Failed => Some(Tag::danger()),
        }
    }

    pub(super) fn media_type_icon(media_type: &MediaType) -> LucideIcon {
        match media_type {
            MediaType::Video => LucideIcon::Film,
            MediaType::Audio => LucideIcon::AudioLines,
            MediaType::Subtitles => LucideIcon::Captions,
            MediaType::Undefined => LucideIcon::File,
        }
    }

    pub(super) fn stat_item(
        icon: LucideIcon,
        text: impl Into<SharedString>,
        icon_color: Hsla,
        text_color: Hsla,
    ) -> AnyElement {
        let text: SharedString = text.into();
        h_flex()
            .flex_shrink_0()
            .gap_1()
            .items_center()
            .child(Icon::new(icon).xsmall().text_color(icon_color))
            .child(div().text_xs().text_color(text_color).child(text))
            .into_any_element()
    }

    fn render_job_stats(job: &DownloadJobSnapshot, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let text_color = cx.theme().foreground.opacity(0.88);
        let mut items = Vec::new();

        let size_text = if job.estimated_bytes > 0 && job.status != DownloadStatus::Completed {
            format!(
                "{} / {}",
                format_bytes(job.downloaded_bytes),
                format_bytes(job.estimated_bytes)
            )
        } else {
            format_bytes(job.downloaded_bytes)
        };
        items.push(Self::stat_item(
            LucideIcon::HardDrive,
            size_text,
            muted,
            text_color,
        ));

        let show_live_transfer_stats = matches!(
            job.status,
            DownloadStatus::Queued | DownloadStatus::Downloading | DownloadStatus::Pausing
        );
        if show_live_transfer_stats {
            let speed_bps = if job.status == DownloadStatus::Downloading {
                job.speed_bps.max(0.0) as usize
            } else {
                0
            };
            items.push(Self::stat_item(
                LucideIcon::Gauge,
                format!("{}/s", format_bytes(speed_bps)),
                muted,
                text_color,
            ));
        }

        items.push(Self::stat_item(
            LucideIcon::Clock,
            Self::format_elapsed(job.elapsed_secs),
            muted,
            text_color,
        ));

        if show_live_transfer_stats {
            let eta_secs = if job.status == DownloadStatus::Downloading {
                job.eta_seconds
            } else {
                0
            };
            items.push(Self::stat_item(
                LucideIcon::Hourglass,
                format!("ETA {}", Eta(eta_secs)),
                muted,
                text_color,
            ));
        }

        h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .gap_x_4()
            .gap_y_1()
            .items_center()
            .children(items)
            .into_any_element()
    }

    fn render_stream_rows(job: &DownloadJobSnapshot, cx: &App) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        job.streams
            .iter()
            .enumerate()
            .map(|(ix, st)| {
                let st_tag = Self::stream_status_tag(st.status);
                let media_icon = Self::media_type_icon(&st.media_type);

                let row_stats = [
                    Self::stat_item(
                        LucideIcon::HardDrive,
                        format_bytes(st.downloaded_bytes),
                        muted,
                        muted,
                    ),
                    Self::stat_item(
                        LucideIcon::Layers,
                        format!("{}/{}", st.downloaded_parts, st.total_parts),
                        muted,
                        muted,
                    ),
                ];

                h_flex()
                    .w_full()
                    .min_w_0()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .when(ix > 0, |el| el.border_t_1().border_color(cx.theme().border))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .when_some(st_tag, |el, (st_label, tag)| {
                                el.child(div().flex_shrink_0().child(tag.small().child(st_label)))
                            })
                            .child(Icon::new(media_icon).xsmall().text_color(muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(fg)
                                    .child(st.label.clone()),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_3()
                            .items_center()
                            .children(row_stats)
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(fg.opacity(0.85))
                                    .child(format!("{:.1}%", st.percent)),
                            ),
                    )
                    .into_any_element()
            })
            .collect()
    }

    pub(super) fn render_job_card(
        &self,
        job: &DownloadJobSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = job.id;
        let expanded = self.expanded_jobs.contains(&id);

        let is_muxed_ready = job.mux_plan.will_mux() && job.status == DownloadStatus::Completed;
        let (open_icon, open_a11y) = if is_muxed_ready {
            (LucideIcon::ExternalLink, "Open downloaded file")
        } else {
            (LucideIcon::FolderOpen, "Open download folder")
        };
        let stream_rows = Self::render_stream_rows(job, cx);

        let card = GroupBox::new()
            .id(SharedString::from(format!("job-card-{id}")))
            .fill()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .justify_between()
                            .items_start()
                            .gap_3()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .min_w_0()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .text_color(cx.theme().foreground)
                                                    .child(job.title.clone()),
                                            )
                                            .when_some(Self::status_tag(job.status), |el, tag| {
                                                el.child(
                                                    div().flex_shrink_0().child(
                                                        tag.small().child(job.status.label()),
                                                    ),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(job.source_url.clone()),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .gap_1()
                                    .items_center()
                                    .when(
                                        matches!(
                                            job.status,
                                            DownloadStatus::Downloading | DownloadStatus::Queued
                                        ),
                                        |el| {
                                            el.child(
                                                Button::new(SharedString::from(format!(
                                                    "job-pause-{id}"
                                                )))
                                                .ghost()
                                                .small()
                                                .icon(Icon::new(LucideIcon::Pause))
                                                .accessibility_label("Pause download")
                                                .on_click(cx.listener(move |this, _, _, _| {
                                                    this.download_manager.pause_job(id);
                                                })),
                                            )
                                        },
                                    )
                                    .when(job.status.is_resumable(), |el| {
                                        el.child(
                                            Button::new(SharedString::from(format!(
                                                "job-resume-{id}"
                                            )))
                                            .ghost()
                                            .small()
                                            .icon(Icon::new(LucideIcon::Play))
                                            .accessibility_label("Resume download")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if let Err(e) = this.download_manager.resume_job(id)
                                                {
                                                    window.push_notification(
                                                        Notification::error(e),
                                                        cx,
                                                    );
                                                }
                                            })),
                                        )
                                    })
                                    .child(
                                        Button::new(SharedString::from(format!("job-open-{id}")))
                                            .ghost()
                                            .small()
                                            .icon(Icon::new(open_icon))
                                            .accessibility_label(open_a11y)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_job_target(id, window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!("job-remove-{id}")))
                                            .ghost()
                                            .small()
                                            .icon(Icon::new(LucideIcon::Trash))
                                            .accessibility_label("Delete or remove download")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.confirm_remove_job(id, window, cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(Self::render_progress_stack(job, cx))
                    .child(Self::render_job_stats(job, cx))
                    .when_some(job.error.as_ref(), |el, err| {
                        el.child(
                            Alert::error(SharedString::from(format!("job-err-{id}")), err.clone())
                                .with_size(Size::Small),
                        )
                    })
                    .when(!stream_rows.is_empty(), |el| {
                        let stream_count = stream_rows.len();
                        let list_box = v_flex()
                            .w_full()
                            .min_w_0()
                            .pt_3()
                            .child(
                                v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .rounded(cx.theme().radius)
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .bg(cx.theme().background)
                                    .children(stream_rows),
                            )
                            .into_any_element();

                        el.child(collapsible_section(
                            format!("Streams ({stream_count})"),
                            SharedString::from(format!("job-streams-toggle-{id}")),
                            SharedString::from(format!("job-streams-col-{id}")),
                            expanded,
                            cx.listener(move |this, _, _, cx| {
                                this.toggle_expand(id, cx);
                            }),
                            list_box,
                            cx,
                        ))
                    }),
            );

        card_enter(card, SharedString::from(format!("dl-card-{id}")), cx)
    }
}
