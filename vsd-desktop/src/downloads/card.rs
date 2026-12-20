use gpui_kit::{
    AnyElement, App, Context, Hsla, IntoElement, ParentElement, SharedString, Styled,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _,
        alert::Alert,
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
    core::{
        settings::active_language,
        util::{format_bytes, split_hms},
    },
    i18n::{self, Language},
    ui::widgets::{bordered_list, card_enter, collapsible_section, ellipsis_div, icon_button},
};

impl DownloadsView {
    fn format_elapsed(secs: u64) -> String {
        let (h, m, s) = split_hms(secs);
        if h > 0 {
            format!("{h}h {m:02}m {s:02}s")
        } else if m > 0 {
            format!("{m}m {s:02}s")
        } else {
            format!("{s}s")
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
        h_flex()
            .flex_shrink_0()
            .gap_1()
            .items_center()
            .child(Icon::new(icon).xsmall().text_color(icon_color))
            .child(div().text_xs().text_color(text_color).child(text.into()))
            .into_any_element()
    }

    fn render_job_stats(job: &DownloadJobSnapshot, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let text_color = cx.theme().foreground.opacity(0.88);
        let size_text = if job.estimated_bytes > 0 && job.status != DownloadStatus::Completed {
            format!(
                "{} / {}",
                format_bytes(job.downloaded_bytes),
                format_bytes(job.estimated_bytes)
            )
        } else {
            format_bytes(job.downloaded_bytes)
        };
        let live = matches!(
            job.status,
            DownloadStatus::Queued | DownloadStatus::Downloading | DownloadStatus::Pausing
        );
        let downloading = job.status == DownloadStatus::Downloading;

        h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .gap_x_4()
            .gap_y_1()
            .items_center()
            .child(Self::stat_item(
                LucideIcon::HardDrive,
                size_text,
                muted,
                text_color,
            ))
            .when(live, |el| {
                let speed = if downloading {
                    job.speed_bps.max(0.0) as usize
                } else {
                    0
                };
                el.child(Self::stat_item(
                    LucideIcon::Gauge,
                    format!("{}/s", format_bytes(speed)),
                    muted,
                    text_color,
                ))
            })
            .child(Self::stat_item(
                LucideIcon::Clock,
                Self::format_elapsed(job.elapsed_secs),
                muted,
                text_color,
            ))
            .when(live, |el| {
                let eta = if downloading { job.eta_seconds } else { 0 };
                el.child(Self::stat_item(
                    LucideIcon::Hourglass,
                    format!("ETA {}", Eta(eta)),
                    muted,
                    text_color,
                ))
            })
            .into_any_element()
    }

    fn render_stream_rows(job: &DownloadJobSnapshot, cx: &App) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        job.streams
            .iter()
            .enumerate()
            .map(|(ix, st)| {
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
                            .when_some(
                                Self::stream_status_tag(st.status, cx),
                                |el, (label, tag)| {
                                    el.child(div().flex_shrink_0().child(tag.small().child(label)))
                                },
                            )
                            .child(
                                Icon::new(Self::media_type_icon(&st.media_type))
                                    .xsmall()
                                    .text_color(muted),
                            )
                            .child(
                                ellipsis_div(st.label.clone())
                                    .text_xs()
                                    .font_medium()
                                    .text_color(fg),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_3()
                            .items_center()
                            .child(Self::stat_item(
                                LucideIcon::HardDrive,
                                format_bytes(st.downloaded_bytes),
                                muted,
                                muted,
                            ))
                            .child(Self::stat_item(
                                LucideIcon::Layers,
                                format!("{}/{}", st.downloaded_parts, st.total_parts),
                                muted,
                                muted,
                            ))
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

    fn render_card_header(
        &self,
        job: &DownloadJobSnapshot,
        l: Language,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = job.id;
        let (open_icon, open_a11y) =
            if job.mux_plan.will_mux() && job.status == DownloadStatus::Completed {
                (LucideIcon::ExternalLink, i18n::downloads::open_file_a11y(l))
            } else {
                (LucideIcon::FolderOpen, i18n::downloads::open_folder_a11y(l))
            };
        let is_pausable = matches!(
            job.status,
            DownloadStatus::Downloading | DownloadStatus::Queued
        );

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
                            .when(job.status == DownloadStatus::Queued, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .child(Tag::secondary().small().child(job.status.label(l))),
                                )
                            }),
                    )
                    .child(
                        ellipsis_div(job.source_url.clone())
                            .w_full()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1()
                    .items_center()
                    .when(is_pausable, |el| {
                        el.child(
                            icon_button(
                                ("job-pause", id),
                                LucideIcon::Pause,
                                i18n::downloads::pause_a11y(l),
                            )
                            .on_click(
                                cx.listener(move |this, _, _, _| {
                                    this.download_manager.pause_job(id)
                                }),
                            ),
                        )
                    })
                    .when(job.status.is_resumable(), |el| {
                        el.child(
                            icon_button(
                                ("job-resume", id),
                                LucideIcon::Play,
                                i18n::downloads::resume_a11y(l),
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    if let Err(e) = this.download_manager.resume_job(id) {
                                        window.push_notification(Notification::error(e), cx);
                                    }
                                },
                            )),
                        )
                    })
                    .child(
                        icon_button(("job-open", id), open_icon, open_a11y).on_click(cx.listener(
                            move |this, _, window, cx| this.open_job_target(id, window, cx),
                        )),
                    )
                    .child(
                        icon_button(
                            ("job-remove", id),
                            LucideIcon::Trash,
                            i18n::downloads::remove_a11y(l),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| this.confirm_remove_job(id, window, cx),
                        )),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_job_card(
        &self,
        job: &DownloadJobSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let l = active_language(cx);
        let id = job.id;
        let expanded = self.expanded_jobs.contains(&id);
        let stream_rows = Self::render_stream_rows(job, cx);

        let card = GroupBox::new().id(("job-card", id)).fill().child(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .child(self.render_card_header(job, l, cx))
                .child(Self::render_progress_stack(job, cx))
                .child(Self::render_job_stats(job, cx))
                .when_some(job.error.as_ref(), |el, err| {
                    el.child(
                        Alert::error(SharedString::from(format!("job-err-{id}")), err.clone())
                            .with_size(Size::Small),
                    )
                })
                .when(!stream_rows.is_empty(), |el| {
                    let count = stream_rows.len();
                    let list_box = v_flex()
                        .w_full()
                        .min_w_0()
                        .pt_3()
                        .child(bordered_list(stream_rows, cx))
                        .into_any_element();
                    el.child(collapsible_section(
                        i18n::downloads::streams_count(l, count),
                        SharedString::from(format!("job-streams-toggle-{id}")),
                        SharedString::from(format!("job-streams-col-{id}")),
                        expanded,
                        cx.listener(move |this, _, _, cx| this.toggle_expand(id, cx)),
                        list_box,
                        cx,
                    ))
                }),
        );

        card_enter(card, ("dl-card", id), cx)
    }
}
