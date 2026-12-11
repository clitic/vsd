use std::{collections::BTreeSet, sync::Arc};

use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement, Render,
    SharedString, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _,
        WindowExt as _,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        notification::Notification,
        progress::Progress,
        scroll::ScrollableElement as _,
        tab::{Tab, TabBar},
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use vsd::{playlist::MediaType, progress::Eta};

use crate::{
    logic::downloader::{
        DownloadJobSnapshot, DownloadManager, DownloadStatus, StreamDownloadStatus,
        StreamProgressSnapshot,
    },
    ui::{
        motion::card_enter,
        views::{collapsible_section, format_bytes, page_header},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DownloadFilter {
    All,
    Active,
    Finished,
}

impl DownloadFilter {
    fn from_ix(ix: usize) -> Self {
        match ix {
            1 => Self::Active,
            2 => Self::Finished,
            _ => Self::All,
        }
    }

    fn matches(&self, status: DownloadStatus) -> bool {
        match self {
            Self::All => true,
            Self::Active => matches!(
                status,
                DownloadStatus::Queued
                    | DownloadStatus::Downloading
                    | DownloadStatus::Pausing
                    | DownloadStatus::Paused
                    | DownloadStatus::Muxing
            ),
            Self::Finished => matches!(
                status,
                DownloadStatus::Completed | DownloadStatus::Failed | DownloadStatus::Cancelled
            ),
        }
    }

    fn empty_title(&self) -> &'static str {
        match self {
            Self::All => "No downloads yet",
            Self::Active => "No active downloads",
            Self::Finished => "No finished downloads",
        }
    }
}

pub struct DownloadsView {
    download_manager: Arc<DownloadManager>,
    snapshots: Vec<DownloadJobSnapshot>,
    filter_ix: usize,
    expanded_jobs: BTreeSet<u64>,
}

impl DownloadsView {
    pub fn new(download_manager: Arc<DownloadManager>) -> Self {
        let snapshots = download_manager.snapshots();
        Self {
            download_manager,
            snapshots,
            filter_ix: 0,
            expanded_jobs: BTreeSet::new(),
        }
    }

    pub fn set_snapshots(&mut self, snapshots: Vec<DownloadJobSnapshot>, cx: &mut Context<Self>) {
        self.snapshots = snapshots;
        cx.notify();
    }

    fn toggle_expand(&mut self, job_id: u64, cx: &mut Context<Self>) {
        if !self.expanded_jobs.remove(&job_id) {
            self.expanded_jobs.insert(job_id);
        }
        cx.notify();
    }

    fn open_job_target(&self, job_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self.snapshots.iter().find(|j| j.id == job_id) else {
            return;
        };

        let muxed_file = job
            .mux_plan
            .will_mux()
            .then(|| {
                job.output_path
                    .as_ref()
                    .or_else(|| job.mux_plan.output_path())
            })
            .flatten();

        if job.status == DownloadStatus::Completed
            && let Some(file_path) = muxed_file.filter(|p| p.is_file())
        {
            cx.open_with_system(file_path);
            return;
        }

        let dir_target = if job.temp_dir.is_dir() {
            Some(job.temp_dir.clone())
        } else if let Some(parent) = muxed_file.and_then(|p| p.parent()).filter(|p| p.is_dir()) {
            Some(parent.to_path_buf())
        } else if job.request.download_dir.is_dir() {
            Some(job.request.download_dir.clone())
        } else {
            None
        };

        if let Some(dir) = dir_target {
            cx.open_with_system(&dir);
        } else {
            window.push_notification(
                Notification::warning("Downloaded file or directory was not found on disk."),
                cx,
            );
        }
    }

    fn confirm_remove_job(&self, job_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self.snapshots.iter().find(|j| j.id == job_id) else {
            return;
        };

        let title = job.title.clone();
        let has_disk_files = job.temp_dir.exists()
            || job.mux_plan.output_path().is_some_and(|p| p.exists())
            || job.output_path.as_ref().is_some_and(|p| p.exists());
        let can_delete_disk = has_disk_files || job.status.is_active();
        let is_muxed = job.mux_plan.will_mux();

        let description = if !can_delete_disk {
            format!(
                "Remove '{title}' from the Downloads list? No downloaded files or directory remain on disk."
            )
        } else if is_muxed {
            format!(
                "Remove '{title}' from the Downloads list only, or also permanently delete the downloaded file and any temporary directory?"
            )
        } else {
            format!(
                "Remove '{title}' from the Downloads list only, or also permanently delete the download directory and all related files?"
            )
        };

        let manager = self.download_manager.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let manager_list = manager.clone();
            let manager_files = manager.clone();
            let title_list = title.clone();
            let title_files = title.clone();

            alert
                .title(format!("Remove \"{title}\"?"))
                .description(description.clone())
                .width(px(520.))
                .on_ok(|_, _, _| false)
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("dl-del-cancel")
                                .outline()
                                .label("Cancel")
                                .on_click(|_, window, cx| {
                                    window.close_dialog(cx);
                                }),
                        )
                        .child(
                            Button::new("dl-del-list-only")
                                .outline()
                                .label("Remove from List")
                                .on_click(move |_, window, cx| {
                                    manager_list.remove_job(job_id, false);
                                    window.close_dialog(cx);
                                    window.push_notification(
                                        Notification::info(format!(
                                            "Removed '{title_list}' from list."
                                        )),
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new("dl-del-all-files")
                                .primary()
                                .label("Delete Directory & Files")
                                .disabled(!can_delete_disk)
                                .on_click(move |_, window, cx| {
                                    manager_files.remove_job(job_id, true);
                                    window.close_dialog(cx);
                                    window.push_notification(
                                        Notification::info(format!(
                                            "Deleted '{title_files}' and all related files."
                                        )),
                                        cx,
                                    );
                                }),
                        ),
                )
        });
    }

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
            DownloadStatus::Failed | DownloadStatus::Cancelled => Some(Tag::danger()),
        }
    }

    fn progress_color(status: DownloadStatus, cx: &App) -> Hsla {
        match status {
            DownloadStatus::Muxing => cx.theme().info,
            DownloadStatus::Paused | DownloadStatus::Pausing => cx.theme().warning,
            DownloadStatus::Completed => cx.theme().success,
            DownloadStatus::Failed | DownloadStatus::Cancelled => cx.theme().danger,
            DownloadStatus::Queued | DownloadStatus::Downloading => cx.theme().primary,
        }
    }

    fn media_type_icon(media_type: &MediaType) -> LucideIcon {
        match media_type {
            MediaType::Video => LucideIcon::Film,
            MediaType::Audio => LucideIcon::AudioLines,
            MediaType::Subtitles => LucideIcon::Captions,
            MediaType::Undefined => LucideIcon::File,
        }
    }

    fn stat_item(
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

    fn stream_status_tag(status: StreamDownloadStatus) -> Option<(&'static str, Tag)> {
        match status {
            StreamDownloadStatus::Pending
            | StreamDownloadStatus::Downloading
            | StreamDownloadStatus::Paused
            | StreamDownloadStatus::Completed => None,
            StreamDownloadStatus::Failed => Some(("Failed", Tag::danger())),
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

    fn filter_tab(label: &'static str, count: usize, selected: bool, cx: &App) -> Tab {
        let count_color = if selected {
            cx.theme().foreground.opacity(0.7)
        } else {
            cx.theme().muted_foreground
        };

        Tab::new().label(label).suffix(
            div()
                .ml_1()
                .text_xs()
                .text_color(count_color)
                .child(count.to_string()),
        )
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let active_count = self
            .snapshots
            .iter()
            .filter(|j| DownloadFilter::Active.matches(j.status))
            .count();
        let finished_count = self
            .snapshots
            .iter()
            .filter(|j| DownloadFilter::Finished.matches(j.status))
            .count();

        let has_active = self.snapshots.iter().any(|j| j.status.is_active());
        let has_resumable = self.snapshots.iter().any(|j| j.status.is_resumable());
        let has_finished = self.snapshots.iter().any(|j| {
            matches!(
                j.status,
                DownloadStatus::Completed | DownloadStatus::Cancelled
            )
        });
        let selected_ix = self.filter_ix.min(2);

        let has_queue_actions = has_active || has_resumable;
        let has_any_actions = has_queue_actions || has_finished;

        let actions = has_any_actions.then(|| {
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .when(has_active, |el| {
                    el.child(
                        Button::new("dl-pause-all")
                            .ghost()
                            .small()
                            .icon(Icon::new(LucideIcon::Pause))
                            .label("Pause All")
                            .on_click(cx.listener(|this, _, _, _| {
                                this.download_manager.pause_all();
                            })),
                    )
                })
                .when(has_resumable, |el| {
                    el.child(
                        Button::new("dl-resume-all")
                            .ghost()
                            .small()
                            .icon(Icon::new(LucideIcon::Play))
                            .label("Resume All")
                            .on_click(cx.listener(|this, _, _, _| {
                                this.download_manager.resume_all();
                            })),
                    )
                })
                .when(has_queue_actions && has_finished, |el| {
                    el.child(div().mx_1().w(px(1.)).h_3p5().bg(cx.theme().border))
                })
                .when(has_finished, |el| {
                    el.child(
                        Button::new("dl-clear-finished")
                            .ghost()
                            .small()
                            .icon(Icon::new(LucideIcon::Trash))
                            .label("Clear Finished")
                            .on_click(cx.listener(|this, _, _, _| {
                                this.download_manager.clear_finished();
                            })),
                    )
                })
        });

        TabBar::new("downloads-filter-tabs")
            .underline()
            .small()
            .selected_index(selected_ix)
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                this.filter_ix = (*ix).min(2);
                cx.notify();
            }))
            .child(Self::filter_tab(
                "All",
                self.snapshots.len(),
                selected_ix == 0,
                cx,
            ))
            .child(Self::filter_tab(
                "Active",
                active_count,
                selected_ix == 1,
                cx,
            ))
            .child(Self::filter_tab(
                "Finished",
                finished_count,
                selected_ix == 2,
                cx,
            ))
            .when_some(actions, |bar, el| bar.suffix(el))
            .into_any_element()
    }

    fn render_progress_stack(job: &DownloadJobSnapshot, cx: &App) -> AnyElement {
        let id = job.id;
        let is_muxing = matches!(job.status, DownloadStatus::Muxing);
        let overall_color = Self::progress_color(job.status, cx);
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;

        let overall_icon = match job.status {
            DownloadStatus::Completed => LucideIcon::CircleCheck,
            DownloadStatus::Muxing => LucideIcon::Clapperboard,
            DownloadStatus::Paused | DownloadStatus::Pausing => LucideIcon::Pause,
            DownloadStatus::Failed | DownloadStatus::Cancelled => LucideIcon::CircleAlert,
            DownloadStatus::Queued | DownloadStatus::Downloading => LucideIcon::Download,
        };
        let overall_right = if is_muxing {
            "Muxing".to_string()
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
                                    .child("Overall"),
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
                Progress::new(SharedString::from(format!("job-overall-prog-{id}")))
                    .value(job.overall_percent)
                    .loading(is_muxing)
                    .color(overall_color)
                    .accessibility_label("Overall download progress")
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
                            format!("{total_streams} / {total_streams} streams downloaded"),
                            None,
                            "100.0%".to_string(),
                            100.0f32,
                            cx.theme().success,
                        )
                    } else {
                        let label = if total_streams > 1 {
                            format!(
                                "Stream {}/{total_streams} \u{00b7} {}",
                                stream_ix + 1,
                                st.label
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
                        Progress::new(SharedString::from(format!("job-stream-subprog-{id}")))
                            .value(sub_percent)
                            .color(sub_color)
                            .accessibility_label("Per-stream download progress")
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

    fn render_job_card(&self, job: &DownloadJobSnapshot, cx: &mut Context<Self>) -> AnyElement {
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

    fn render_empty_card(filter: DownloadFilter) -> AnyElement {
        let description = if filter == DownloadFilter::All {
            "Load a playlist in Save Streams or capture a link in Capture to start downloading."
        } else {
            "Switch filters above to view downloads in other states."
        };

        GroupBox::new()
            .id("downloads-empty-card")
            .fill()
            .child(
                Empty::new().py_10().header(
                    EmptyHeader::new()
                        .media(
                            EmptyMedia::new()
                                .with_variant(EmptyMediaVariant::Icon)
                                .child(Icon::new(LucideIcon::Download)),
                        )
                        .title(EmptyTitle::new().child(filter.empty_title()))
                        .description(EmptyDescription::new().child(description)),
                ),
            )
            .into_any_element()
    }
}

impl Render for DownloadsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let filter = DownloadFilter::from_ix(self.filter_ix);
        let filtered: Vec<&DownloadJobSnapshot> = self
            .snapshots
            .iter()
            .filter(|j| filter.matches(j.status))
            .collect();

        let body = if self.snapshots.is_empty() {
            div()
                .w_full()
                .flex_1()
                .min_h_0()
                .px_6()
                .pb_6()
                .child(Self::render_empty_card(DownloadFilter::All))
                .into_any_element()
        } else if filtered.is_empty() {
            div()
                .w_full()
                .flex_1()
                .min_h_0()
                .px_6()
                .pb_6()
                .child(Self::render_empty_card(filter))
                .into_any_element()
        } else {
            let cards: Vec<AnyElement> = filtered
                .into_iter()
                .map(|job| self.render_job_card(job, cx))
                .collect();
            v_flex()
                .id("downloads-list-scroll")
                .w_full()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .px_6()
                .pb_6()
                .gap_4()
                .children(cards)
                .into_any_element()
        };

        v_flex()
            .size_full()
            .flex_1()
            .min_h_0()
            .child(
                v_flex()
                    .flex_shrink_0()
                    .px_6()
                    .pt_6()
                    .pb_5()
                    .gap_4()
                    .child(page_header(
                        "Downloads",
                        "Track active transfers, pause or resume jobs, and inspect per-stream progress.",
                        None,
                        cx,
                    ))
                    .when(!self.snapshots.is_empty(), |el| {
                        el.child(self.render_toolbar(cx))
                    }),
            )
            .child(body)
    }
}
