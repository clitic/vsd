use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement as _, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        WindowExt as _,
        alert::Alert,
        button::{Button, ButtonVariant, ButtonVariants as _},
        collapsible::Collapsible,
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
use vsd::progress::{ByteSize, Eta};

use crate::{
    logic::downloader::{
        DownloadJobSnapshot, DownloadManager, DownloadStatus, StreamDownloadStatus,
    },
    ui::{
        motion::{card_enter, pulsing_dot},
        views::{field_label, page_header},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DownloadFilter {
    All,
    Active,
    Paused,
    Completed,
    Failed,
}

impl DownloadFilter {
    fn from_ix(ix: usize) -> Self {
        match ix {
            1 => Self::Active,
            2 => Self::Paused,
            3 => Self::Completed,
            4 => Self::Failed,
            _ => Self::All,
        }
    }

    fn matches(&self, status: DownloadStatus) -> bool {
        match self {
            Self::All => true,
            Self::Active => status.is_active(),
            Self::Paused => matches!(status, DownloadStatus::Paused | DownloadStatus::Pausing),
            Self::Completed => matches!(status, DownloadStatus::Completed),
            Self::Failed => matches!(status, DownloadStatus::Failed | DownloadStatus::Cancelled),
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

    fn confirm_remove_job(
        &self,
        job_id: u64,
        title: String,
        delete_temp: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let manager = self.download_manager.clone();
        let (dialog_title, desc, ok_text) = if delete_temp {
            (
                "Delete Temporary Files",
                format!(
                    "Remove '{title}' from Downloads and permanently delete its temporary/unmuxed segment directory?"
                ),
                "Delete Files",
            )
        } else {
            (
                "Remove Download",
                format!(
                    "Remove '{title}' from the Downloads list? Existing files on disk will be kept so partial downloads are not lost."
                ),
                "Remove",
            )
        };

        window.open_alert_dialog(cx, move |alert, _, _| {
            let manager = manager.clone();
            let title_for_toast = title.clone();
            alert
                .title(dialog_title)
                .description(desc.clone())
                .width(px(460.))
                .confirm()
                .ok_text(ok_text)
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    manager.remove_job(job_id, delete_temp);
                    window.push_notification(
                        Notification::info(if delete_temp {
                            format!("Deleted files and removed '{title_for_toast}'.")
                        } else {
                            format!("Removed '{title_for_toast}'.")
                        }),
                        cx,
                    );
                    true
                })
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

    fn status_tag(status: DownloadStatus) -> Tag {
        match status {
            DownloadStatus::Queued => Tag::secondary(),
            DownloadStatus::Downloading => Tag::primary(),
            DownloadStatus::Muxing => Tag::info(),
            DownloadStatus::Pausing | DownloadStatus::Paused => Tag::warning(),
            DownloadStatus::Completed => Tag::success(),
            DownloadStatus::Failed | DownloadStatus::Cancelled => Tag::danger(),
        }
    }

    fn stream_status_tag(status: StreamDownloadStatus) -> (&'static str, Tag) {
        match status {
            StreamDownloadStatus::Pending => ("Pending", Tag::secondary()),
            StreamDownloadStatus::Downloading => ("Downloading", Tag::primary()),
            StreamDownloadStatus::Paused => ("Paused", Tag::warning()),
            StreamDownloadStatus::Completed => ("Done", Tag::success()),
            StreamDownloadStatus::Failed => ("Failed", Tag::danger()),
        }
    }

    fn render_summary_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let active_count = self.snapshots.iter().filter(|j| j.status.is_active()).count();
        let paused_count = self
            .snapshots
            .iter()
            .filter(|j| matches!(j.status, DownloadStatus::Paused | DownloadStatus::Pausing))
            .count();
        let completed_count = self
            .snapshots
            .iter()
            .filter(|j| matches!(j.status, DownloadStatus::Completed))
            .count();
        let failed_count = self
            .snapshots
            .iter()
            .filter(|j| matches!(j.status, DownloadStatus::Failed | DownloadStatus::Cancelled))
            .count();
        let total_speed: f64 = self
            .snapshots
            .iter()
            .filter(|j| j.status == DownloadStatus::Downloading)
            .map(|j| j.speed_bps)
            .sum();
        let total_downloaded: usize = self.snapshots.iter().map(|j| j.downloaded_bytes).sum();

        let has_active = active_count > 0;
        let has_resumable = self.snapshots.iter().any(|j| j.status.is_resumable());
        let has_finished = completed_count + failed_count > 0;

        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        TabBar::new("downloads-filter-tabs")
                            .segmented()
                            .small()
                            .selected_index(self.filter_ix)
                            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                                this.filter_ix = (*ix).min(4);
                                cx.notify();
                            }))
                            .child(Tab::new().label(format!("All ({})", self.snapshots.len())))
                            .child(Tab::new().label(format!("Active ({active_count})")))
                            .child(Tab::new().label(format!("Paused ({paused_count})")))
                            .child(Tab::new().label(format!("Completed ({completed_count})")))
                            .child(Tab::new().label(format!("Failed ({failed_count})"))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Button::new("dl-pause-all")
                                    .outline()
                                    .small()
                                    .icon(Icon::new(LucideIcon::Pause))
                                    .label("Pause All")
                                    .disabled(!has_active)
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.download_manager.pause_all();
                                    })),
                            )
                            .child(
                                Button::new("dl-resume-all")
                                    .outline()
                                    .small()
                                    .icon(Icon::new(LucideIcon::Play))
                                    .label("Resume All")
                                    .disabled(!has_resumable)
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.download_manager.resume_all();
                                    })),
                            )
                            .child(
                                Button::new("dl-clear-finished")
                                    .ghost()
                                    .small()
                                    .icon(Icon::new(LucideIcon::Trash))
                                    .label("Clear Finished")
                                    .disabled(!has_finished)
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.download_manager.clear_finished();
                                    })),
                            ),
                    ),
            )
            .when(!self.snapshots.is_empty(), |el| {
                el.child(
                    h_flex()
                        .gap_4()
                        .flex_wrap()
                        .px_4()
                        .py_3()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().group_box)
                        .child(Self::stat_chip("Total Jobs", self.snapshots.len().to_string(), cx))
                        .child(Self::stat_chip("Active", active_count.to_string(), cx))
                        .child(Self::stat_chip(
                            "Aggregate Speed",
                            if active_count > 0 {
                                format!("{}/s", ByteSize(total_speed.max(0.0) as usize))
                            } else {
                                "0 B/s".to_string()
                            },
                            cx,
                        ))
                        .child(Self::stat_chip(
                            "Total Downloaded",
                            ByteSize(total_downloaded).to_string(),
                            cx,
                        )),
                )
            })
            .into_any_element()
    }

    fn stat_chip(label: &str, value: String, cx: &App) -> AnyElement {
        v_flex()
            .gap_0p5()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(label.to_string()),
            )
            .child(div().text_sm().font_semibold().child(value))
            .into_any_element()
    }

    fn render_job_card(
        &self,
        job: &DownloadJobSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = job.id;
        let expanded = self.expanded_jobs.contains(&id);
        let chev = if expanded {
            LucideIcon::ChevronDown
        } else {
            LucideIcon::ChevronRight
        };

        let progress_color = match job.status {
            DownloadStatus::Paused | DownloadStatus::Pausing => cx.theme().warning,
            DownloadStatus::Completed => cx.theme().success,
            DownloadStatus::Failed | DownloadStatus::Cancelled => cx.theme().danger,
            _ => cx.theme().primary,
        };

        let is_muxing = matches!(job.status, DownloadStatus::Muxing);
        let reveal_target: PathBuf = job
            .output_path
            .clone()
            .unwrap_or_else(|| job.temp_dir.clone());
        let reveal_copy = reveal_target.clone();
        let can_delete_files = !job.status.is_active() && job.temp_dir.exists();
        let remove_title = job.title.clone();
        let delete_title = job.title.clone();

        let bytes_label = if job.estimated_bytes > 0 {
            format!(
                "{} / {}",
                ByteSize(job.downloaded_bytes),
                ByteSize(job.estimated_bytes)
            )
        } else {
            ByteSize(job.downloaded_bytes).to_string()
        };

        let speed_label = if matches!(job.status, DownloadStatus::Downloading) {
            format!("{}/s", ByteSize(job.speed_bps.max(0.0) as usize))
        } else {
            "--".to_string()
        };

        let eta_label = if matches!(job.status, DownloadStatus::Downloading) && job.eta_seconds > 0 {
            Eta(job.eta_seconds).to_string()
        } else {
            "--".to_string()
        };

        let dot_color = match job.status {
            DownloadStatus::Downloading | DownloadStatus::Muxing => cx.theme().success,
            DownloadStatus::Paused | DownloadStatus::Pausing => cx.theme().warning,
            DownloadStatus::Completed => cx.theme().success,
            DownloadStatus::Failed | DownloadStatus::Cancelled => cx.theme().danger,
            DownloadStatus::Queued => cx.theme().muted_foreground,
        };

        let stream_rows: Vec<AnyElement> = job
            .streams
            .iter()
            .enumerate()
            .map(|(ix, st)| {
                let (st_label, st_tag) = Self::stream_status_tag(st.status);
                v_flex()
                    .gap_1()
                    .px_3()
                    .py_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(st_tag.small().child(st_label))
                                    .child(div().text_xs().font_medium().child(st.label.clone())),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!(
                                        "{:.1}%  |  {}/{} parts  |  {}",
                                        st.percent,
                                        st.downloaded_parts,
                                        st.total_parts,
                                        ByteSize(st.downloaded_bytes)
                                    )),
                            ),
                    )
                    .child(
                        Progress::new(SharedString::from(format!("stream-prog-{id}-{ix}")))
                            .value(st.percent)
                            .with_size(gpui_kit::component::Size::XSmall),
                    )
                    .into_any_element()
            })
            .collect();

        let card = GroupBox::new()
            .fill()
            .child(
                v_flex()
                    .gap_3()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_start()
                            .gap_3()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .flex_wrap()
                                            .child(pulsing_dot(
                                                SharedString::from(format!("job-dot-{id}")),
                                                dot_color,
                                                job.status.is_active(),
                                                window,
                                                cx,
                                            ))
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_semibold()
                                                    .child(job.title.clone()),
                                            )
                                            .child(Self::status_tag(job.status).small().child(job.status.label())),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(job.source_url.clone()),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .when(matches!(job.status, DownloadStatus::Downloading | DownloadStatus::Queued), |el| {
                                        el.child(
                                            Button::new(SharedString::from(format!("job-pause-{id}")))
                                                .outline()
                                                .small()
                                                .icon(Icon::new(LucideIcon::Pause))
                                                .label("Pause")
                                                .on_click(cx.listener(move |this, _, _, _| {
                                                    this.download_manager.pause_job(id);
                                                })),
                                        )
                                    })
                                    .when(job.status.is_resumable(), |el| {
                                        el.child(
                                            Button::new(SharedString::from(format!("job-resume-{id}")))
                                                .primary()
                                                .small()
                                                .icon(Icon::new(LucideIcon::Play))
                                                .label("Resume")
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    if let Err(e) = this.download_manager.resume_job(id) {
                                                        window.push_notification(
                                                            Notification::error(e),
                                                            cx,
                                                        );
                                                    }
                                                })),
                                        )
                                    })
                                    .child(
                                        Button::new(SharedString::from(format!("job-reveal-{id}")))
                                            .ghost()
                                            .small()
                                            .icon(Icon::new(LucideIcon::FolderOpen))
                                            .tooltip("Reveal in file manager")
                                            .accessibility_label("Reveal output in file manager")
                                            .on_click(move |_, _, cx| {
                                                let target = if reveal_copy.exists() {
                                                    reveal_copy.clone()
                                                } else if let Some(parent) = reveal_copy.parent() {
                                                    parent.to_path_buf()
                                                } else {
                                                    reveal_copy.clone()
                                                };
                                                cx.reveal_path(&target);
                                            }),
                                    )
                                    .when(can_delete_files, |el| {
                                        el.child(
                                            Button::new(SharedString::from(format!("job-del-files-{id}")))
                                                .ghost()
                                                .small()
                                                .icon(Icon::new(LucideIcon::Trash))
                                                .tooltip("Remove and delete temp folder")
                                                .accessibility_label("Delete temporary files")
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.confirm_remove_job(
                                                        id,
                                                        delete_title.clone(),
                                                        true,
                                                        window,
                                                        cx,
                                                    );
                                                })),
                                        )
                                    })
                                    .child(
                                        Button::new(SharedString::from(format!("job-remove-{id}")))
                                            .ghost()
                                            .small()
                                            .icon(Icon::new(LucideIcon::Close))
                                            .tooltip("Remove from list")
                                            .accessibility_label("Remove download from list")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.confirm_remove_job(
                                                    id,
                                                    remove_title.clone(),
                                                    false,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        Progress::new(SharedString::from(format!("job-prog-{id}")))
                            .value(job.overall_percent)
                            .loading(is_muxing)
                            .color(progress_color)
                            .small(),
                    )
                    .child(
                        h_flex()
                            .gap_4()
                            .flex_wrap()
                            .child(Self::stat_chip("Progress", format!("{:.1}%", job.overall_percent), cx))
                            .child(Self::stat_chip("Size", bytes_label, cx))
                            .child(Self::stat_chip("Speed", speed_label, cx))
                            .child(Self::stat_chip("ETA", eta_label, cx))
                            .child(Self::stat_chip(
                                "Parts",
                                format!("{} / {}", job.parts_done, job.parts_total),
                                cx,
                            ))
                            .child(Self::stat_chip("Elapsed", Self::format_elapsed(job.elapsed_secs), cx)),
                    )
                    .child(
                        v_flex()
                            .gap_0p5()
                            .when_some(job.output_path.as_ref(), |el, out| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("Muxed output: {}", out.display())),
                                )
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("Temp / unmuxed folder: {}", job.temp_dir.display())),
                            ),
                    )
                    .when_some(job.error.as_ref(), |el, err| {
                        el.child(
                            Alert::error(
                                SharedString::from(format!("job-err-{id}")),
                                err.clone(),
                            )
                            .with_size(gpui_kit::component::Size::Small),
                        )
                    })
                    .when(!stream_rows.is_empty(), |el| {
                        el.child(
                            Collapsible::new()
                                .open(expanded)
                                .motion_id(SharedString::from(format!("job-streams-col-{id}")))
                                .child(
                                    h_flex()
                                        .id(SharedString::from(format!("job-streams-toggle-{id}")))
                                        .gap_1p5()
                                        .items_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.toggle_expand(id, cx);
                                        }))
                                        .child(Icon::new(chev).small())
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_medium()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(format!("Streams ({})", job.streams.len())),
                                        ),
                                )
                                .content(v_flex().gap_2().pt_2().children(stream_rows)),
                        )
                    }),
            );

        card_enter(card, SharedString::from(format!("dl-card-{id}")), cx)
    }
}

impl Render for DownloadsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let filter = DownloadFilter::from_ix(self.filter_ix);
        let filtered: Vec<&DownloadJobSnapshot> = self
            .snapshots
            .iter()
            .filter(|j| filter.matches(j.status))
            .collect();

        let body = if self.snapshots.is_empty() {
            Empty::new()
                .py_12()
                .header(
                    EmptyHeader::new()
                        .media(
                            EmptyMedia::new()
                                .with_variant(EmptyMediaVariant::Icon)
                                .child(Icon::new(LucideIcon::Download)),
                        )
                        .title(EmptyTitle::new().child("No downloads yet"))
                        .description(
                            EmptyDescription::new()
                                .child("Load a playlist in Save or Capture a stream to start downloading."),
                        ),
                )
                .into_any_element()
        } else if filtered.is_empty() {
            v_flex()
                .py_8()
                .items_center()
                .child(field_label("No downloads match the selected filter.", cx))
                .into_any_element()
        } else {
            let cards: Vec<AnyElement> = filtered
                .into_iter()
                .map(|job| self.render_job_card(job, window, cx))
                .collect();
            v_flex().gap_4().children(cards).into_any_element()
        };

        let scroll = v_flex()
            .id("downloads-view-scroll")
            .size_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p_6()
            .gap_5()
            .child(page_header(
                "Downloads",
                "Monitor live progress, speed, ETA, and per-stream stats. Pause, resume, or reveal completed files.",
                None,
                cx,
            ))
            .child(self.render_summary_bar(cx))
            .child(body);

        v_flex().size_full().flex_1().min_h_0().child(scroll)
    }
}
