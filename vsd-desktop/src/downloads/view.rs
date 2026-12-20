use std::{collections::BTreeSet, sync::Arc};

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement, Render, Styled,
    Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        notification::Notification,
        scroll::ScrollableElement as _,
        tab::{Tab, TabBar},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use super::{DownloadJobSnapshot, DownloadManager, DownloadStatus};
use crate::widgets::page_header;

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
            Self::Finished => matches!(status, DownloadStatus::Completed | DownloadStatus::Failed),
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
    pub(super) download_manager: Arc<DownloadManager>,
    snapshots: Vec<DownloadJobSnapshot>,
    filter_ix: usize,
    pub(super) expanded_jobs: BTreeSet<u64>,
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

    pub(super) fn toggle_expand(&mut self, job_id: u64, cx: &mut Context<Self>) {
        if !self.expanded_jobs.remove(&job_id) {
            self.expanded_jobs.insert(job_id);
        }
        cx.notify();
    }

    pub(super) fn open_job_target(&self, job_id: u64, window: &mut Window, cx: &mut Context<Self>) {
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
        } else if job.download_dir.is_dir() {
            Some(job.download_dir.clone())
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

    pub(super) fn confirm_remove_job(
        &self,
        job_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    fn render_toolbar(&self, stats: &ToolbarStats, cx: &mut Context<Self>) -> AnyElement {
        let selected_ix = self.filter_ix.min(2);
        let has_queue_actions = stats.has_active || stats.has_resumable;
        let has_any_actions = has_queue_actions || stats.has_completed;

        let actions = has_any_actions.then(|| {
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .when(stats.has_active, |el| {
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
                .when(stats.has_resumable, |el| {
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
                .when(has_queue_actions && stats.has_completed, |el| {
                    el.child(div().mx_1().w(px(1.)).h_3p5().bg(cx.theme().border))
                })
                .when(stats.has_completed, |el| {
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
                stats.active_count,
                selected_ix == 1,
                cx,
            ))
            .child(Self::filter_tab(
                "Finished",
                stats.finished_count,
                selected_ix == 2,
                cx,
            ))
            .when_some(actions, |bar, el| bar.suffix(el))
            .into_any_element()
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
        let mut stats = ToolbarStats::default();
        let mut filtered = Vec::with_capacity(self.snapshots.len());
        for job in &self.snapshots {
            if DownloadFilter::Active.matches(job.status) {
                stats.active_count += 1;
            } else if DownloadFilter::Finished.matches(job.status) {
                stats.finished_count += 1;
            }
            stats.has_active |= job.status.is_active();
            stats.has_resumable |= job.status.is_resumable();
            stats.has_completed |= job.status == DownloadStatus::Completed;
            if filter.matches(job.status) {
                filtered.push(job);
            }
        }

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
                        el.child(self.render_toolbar(&stats, cx))
                    }),
            )
            .child(body)
    }
}

#[derive(Default)]
struct ToolbarStats {
    active_count: usize,
    finished_count: usize,
    has_active: bool,
    has_resumable: bool,
    has_completed: bool,
}
