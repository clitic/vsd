use std::{collections::BTreeSet, sync::Arc};

use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement, Render,
    SharedString, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _,
        WindowExt as _,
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
    core::{format_bytes, settings::active_language, split_hms},
    downloads::{
        DownloadJobSnapshot, DownloadManager, DownloadStatus, StreamDownloadStatus,
        StreamProgressSnapshot,
    },
    i18n::{self, Language},
    ui::{
        bordered_list, card_enter, col, collapsible_section, ellipsis_div, error_alert,
        icon_button, page_header, row,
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
    fn matches(self, s: DownloadStatus) -> bool {
        match self {
            Self::All => true,
            Self::Active => matches!(
                s,
                DownloadStatus::Queued
                    | DownloadStatus::Downloading
                    | DownloadStatus::Pausing
                    | DownloadStatus::Paused
                    | DownloadStatus::Muxing
            ),
            Self::Finished => matches!(s, DownloadStatus::Completed | DownloadStatus::Failed),
        }
    }
    fn empty_title(self, l: Language) -> &'static str {
        match self {
            Self::All => i18n::downloads::empty_all(l),
            Self::Active => i18n::downloads::empty_active(l),
            Self::Finished => i18n::downloads::empty_finished(l),
        }
    }
}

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

fn media_icon(mt: &MediaType) -> LucideIcon {
    match mt {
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
    h_flex()
        .flex_shrink_0()
        .gap_1()
        .items_center()
        .child(Icon::new(icon).xsmall().text_color(icon_color))
        .child(div().text_xs().text_color(text_color).child(text.into()))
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
        .or(Some((total - 1, &job.streams[total - 1])))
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

    fn open_job_target(&self, job_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self.snapshots.iter().find(|j| j.id == job_id) else {
            return;
        };
        let muxed = job
            .mux_plan
            .will_mux()
            .then(|| job.output_path.as_ref().or(job.mux_plan.output_path()))
            .flatten();
        if job.status == DownloadStatus::Completed
            && let Some(file) = muxed.filter(|p| p.is_file())
        {
            return cx.open_with_system(file);
        }
        let dir = if job.temp_dir.is_dir() {
            Some(job.temp_dir.clone())
        } else if let Some(p) = muxed.and_then(|p| p.parent()).filter(|p| p.is_dir()) {
            Some(p.to_path_buf())
        } else if job.download_dir.is_dir() {
            Some(job.download_dir.clone())
        } else {
            None
        };
        match dir {
            Some(d) => cx.open_with_system(&d),
            None => window.push_notification(
                Notification::warning(i18n::downloads::target_missing_warning(active_language(cx))),
                cx,
            ),
        }
    }

    fn confirm_remove_job(&self, job_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self.snapshots.iter().find(|j| j.id == job_id) else {
            return;
        };
        let l = active_language(cx);
        let title = job.title.clone();
        let can_delete = job.status.is_active()
            || job.temp_dir.exists()
            || job.mux_plan.output_path().is_some_and(|p| p.exists())
            || job.output_path.as_ref().is_some_and(|p| p.exists());
        let (dlg_title, desc, cancel, rm_list, rm_files) = (
            i18n::downloads::remove_dialog_title(l, &title),
            i18n::downloads::remove_dialog_desc(l, &title, can_delete, job.mux_plan.will_mux()),
            i18n::common::cancel(l),
            i18n::downloads::remove_from_list(l),
            i18n::downloads::delete_files(l),
        );
        let mgr = self.download_manager.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (m1, m2, t1, t2) = (mgr.clone(), mgr.clone(), title.clone(), title.clone());
            alert
                .title(dlg_title.clone())
                .description(desc.clone())
                .width(px(520.))
                .on_ok(|_, _, _| false)
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("dl-del-cancel")
                                .outline()
                                .label(cancel)
                                .on_click(|_, w, cx| w.close_dialog(cx)),
                        )
                        .child(
                            Button::new("dl-del-list-only")
                                .outline()
                                .label(rm_list)
                                .on_click(move |_, w, cx| {
                                    m1.remove_job(job_id, false);
                                    w.close_dialog(cx);
                                    w.push_notification(
                                        Notification::info(i18n::downloads::removed_from_list(
                                            active_language(cx),
                                            &t1,
                                        )),
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new("dl-del-all-files")
                                .primary()
                                .label(rm_files)
                                .disabled(!can_delete)
                                .on_click(move |_, w, cx| {
                                    m2.remove_job(job_id, true);
                                    w.close_dialog(cx);
                                    w.push_notification(
                                        Notification::info(i18n::downloads::deleted_files(
                                            active_language(cx),
                                            &t2,
                                        )),
                                        cx,
                                    );
                                }),
                        ),
                )
        });
    }

    fn render_toolbar(
        &self,
        active_cnt: usize,
        finished_cnt: usize,
        has_active: bool,
        has_resumable: bool,
        has_completed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let l = active_language(cx);
        let selected = self.filter_ix.min(2);
        let tab = |label: &'static str, cnt: usize, sel: bool| {
            let col = if sel {
                cx.theme().foreground.opacity(0.7)
            } else {
                cx.theme().muted_foreground
            };
            Tab::new().label(label).suffix(
                div()
                    .ml_1()
                    .text_xs()
                    .text_color(col)
                    .child(cnt.to_string()),
            )
        };
        let queue_btn = if !has_active && has_resumable {
            Button::new("dl-resume-all")
                .ghost()
                .small()
                .icon(Icon::new(LucideIcon::Play))
                .label(i18n::downloads::resume_all(l))
                .on_click(cx.listener(|this, _, _, _| this.download_manager.resume_all()))
        } else {
            Button::new("dl-pause-all")
                .ghost()
                .small()
                .icon(Icon::new(LucideIcon::Pause))
                .label(i18n::downloads::pause_all(l))
                .disabled(!has_active)
                .on_click(cx.listener(|this, _, _, _| this.download_manager.pause_all()))
        };
        let actions = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .child(queue_btn)
            .child(div().mx_1().w(px(1.)).h_3p5().bg(cx.theme().border))
            .child(
                Button::new("dl-clear-finished")
                    .ghost()
                    .small()
                    .icon(Icon::new(LucideIcon::Trash))
                    .label(i18n::downloads::clear_finished(l))
                    .disabled(!has_completed)
                    .on_click(cx.listener(|this, _, _, _| this.download_manager.clear_finished())),
            );
        TabBar::new("downloads-filter-tabs")
            .underline()
            .small()
            .selected_index(selected)
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                this.filter_ix = (*ix).min(2);
                cx.notify();
            }))
            .child(tab(
                i18n::downloads::tab_all(l),
                self.snapshots.len(),
                selected == 0,
            ))
            .child(tab(
                i18n::downloads::tab_active(l),
                active_cnt,
                selected == 1,
            ))
            .child(tab(
                i18n::downloads::tab_finished(l),
                finished_cnt,
                selected == 2,
            ))
            .suffix(actions)
            .into_any_element()
    }

    fn render_progress(job: &DownloadJobSnapshot, cx: &App) -> AnyElement {
        let (l, id, muxing, muted, fg) = (
            active_language(cx),
            job.id,
            job.status == DownloadStatus::Muxing,
            cx.theme().muted_foreground,
            cx.theme().foreground,
        );
        let overall_color = match job.status {
            DownloadStatus::Muxing => cx.theme().info,
            DownloadStatus::Paused | DownloadStatus::Pausing => cx.theme().warning,
            DownloadStatus::Completed => cx.theme().success,
            DownloadStatus::Failed => cx.theme().danger,
            _ => cx.theme().primary,
        };
        let overall_icon = match job.status {
            DownloadStatus::Completed => LucideIcon::CircleCheck,
            DownloadStatus::Muxing => LucideIcon::Clapperboard,
            DownloadStatus::Paused | DownloadStatus::Pausing => LucideIcon::Pause,
            DownloadStatus::Failed => LucideIcon::CircleAlert,
            _ => LucideIcon::Download,
        };
        let overall_row = col()
            .gap_1()
            .child(
                row()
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
                                    .child(i18n::downloads::overall(l)),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .font_medium()
                            .text_color(fg.opacity(0.9))
                            .child(if muxing {
                                DownloadStatus::Muxing.label(l).to_owned()
                            } else {
                                format!("{:.1}%", job.overall_percent)
                            }),
                    ),
            )
            .child(
                Progress::new(("job-overall-prog", id))
                    .value(job.overall_percent)
                    .loading(muxing)
                    .color(overall_color)
                    .accessibility_label(i18n::downloads::overall_prog_a11y(l))
                    .small(),
            );

        let sub = (!matches!(
            job.status,
            DownloadStatus::Muxing | DownloadStatus::Completed
        ))
        .then(|| {
            focused_stream(job).map(|(ix, st)| {
                let total = job.streams.len();
                let all_done = total > 1
                    && job
                        .streams
                        .iter()
                        .all(|s| s.status == StreamDownloadStatus::Completed);
                let (icon, label, parts, pct, val, color) = if all_done {
                    (
                        LucideIcon::ListChecks,
                        i18n::downloads::all_streams_done(l, total),
                        None,
                        "100.0%".to_owned(),
                        100.0,
                        cx.theme().success,
                    )
                } else {
                    let lbl = if total > 1 {
                        i18n::downloads::stream_item_label(l, ix + 1, total, &st.label)
                    } else {
                        st.label.clone()
                    };
                    let c = match st.status {
                        StreamDownloadStatus::Paused => cx.theme().warning,
                        StreamDownloadStatus::Completed => cx.theme().success,
                        StreamDownloadStatus::Failed => cx.theme().danger,
                        _ => cx.theme().primary,
                    };
                    (
                        media_icon(&st.media_type),
                        lbl,
                        (st.total_parts > 0)
                            .then(|| format!("{}/{}", st.downloaded_parts, st.total_parts)),
                        format!("{:.1}%", st.percent),
                        st.percent,
                        c,
                    )
                };
                col()
                    .gap_1()
                    .child(
                        row()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1p5()
                                    .items_center()
                                    .child(Icon::new(icon).xsmall().text_color(muted))
                                    .child(ellipsis_div(label).text_xs().text_color(muted)),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .gap_3()
                                    .items_center()
                                    .when_some(parts, |el, p| {
                                        el.child(stat_item(LucideIcon::Layers, p, muted, muted))
                                    })
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(fg.opacity(0.85))
                                            .child(pct),
                                    ),
                            ),
                    )
                    .child(
                        Progress::new(("job-stream-subprog", id))
                            .value(val)
                            .color(color)
                            .accessibility_label(i18n::downloads::stream_prog_a11y(l))
                            .with_size(Size::XSmall),
                    )
            })
        })
        .flatten();

        col()
            .gap_2()
            .child(overall_row)
            .children(sub)
            .into_any_element()
    }

    fn render_job_card(&self, job: &DownloadJobSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let (l, id, muted, fg) = (
            active_language(cx),
            job.id,
            cx.theme().muted_foreground,
            cx.theme().foreground,
        );
        let (open_icon, open_a11y) =
            if job.mux_plan.will_mux() && job.status == DownloadStatus::Completed {
                (LucideIcon::ExternalLink, i18n::downloads::open_file_a11y(l))
            } else {
                (LucideIcon::FolderOpen, i18n::downloads::open_folder_a11y(l))
            };
        let live = matches!(
            job.status,
            DownloadStatus::Queued | DownloadStatus::Downloading | DownloadStatus::Pausing
        );
        let dl_now = job.status == DownloadStatus::Downloading;
        let size_text = if job.estimated_bytes > 0 && job.status != DownloadStatus::Completed {
            format!(
                "{} / {}",
                format_bytes(job.downloaded_bytes),
                format_bytes(job.estimated_bytes)
            )
        } else {
            format_bytes(job.downloaded_bytes)
        };
        let tc = fg.opacity(0.88);
        let stats = row()
            .flex_wrap()
            .gap_x_4()
            .gap_y_1()
            .items_center()
            .child(stat_item(LucideIcon::HardDrive, size_text, muted, tc))
            .when(live, |el| {
                el.child(stat_item(
                    LucideIcon::Gauge,
                    format!(
                        "{}/s",
                        format_bytes(if dl_now {
                            job.speed_bps.max(0.0) as usize
                        } else {
                            0
                        })
                    ),
                    muted,
                    tc,
                ))
            })
            .child(stat_item(
                LucideIcon::Clock,
                format_elapsed(job.elapsed_secs),
                muted,
                tc,
            ))
            .when(live, |el| {
                el.child(stat_item(
                    LucideIcon::Hourglass,
                    format!("ETA {}", Eta(if dl_now { job.eta_seconds } else { 0 })),
                    muted,
                    tc,
                ))
            });

        let stream_rows: Vec<AnyElement> = job
            .streams
            .iter()
            .enumerate()
            .map(|(ix, st)| {
                row()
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
                            .when(st.status == StreamDownloadStatus::Failed, |el| {
                                el.child(
                                    div().flex_shrink_0().child(
                                        Tag::danger()
                                            .small()
                                            .child(i18n::downloads::stream_failed(l)),
                                    ),
                                )
                            })
                            .child(
                                Icon::new(media_icon(&st.media_type))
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
                            .child(stat_item(
                                LucideIcon::HardDrive,
                                format_bytes(st.downloaded_bytes),
                                muted,
                                muted,
                            ))
                            .child(stat_item(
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
            .collect();

        let header = row()
            .justify_between()
            .items_start()
            .gap_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        row()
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
                                    .text_color(fg)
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
                            .text_color(muted),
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
                                icon_button(
                                    ("job-pause", id),
                                    LucideIcon::Pause,
                                    i18n::downloads::pause_a11y(l),
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, _| this.download_manager.pause_job(id),
                                )),
                            )
                        },
                    )
                    .when(job.status.is_resumable(), |el| {
                        el.child(
                            icon_button(
                                ("job-resume", id),
                                LucideIcon::Play,
                                i18n::downloads::resume_a11y(l),
                            )
                            .on_click(cx.listener(
                                move |this, _, w, cx| {
                                    if let Err(e) = this.download_manager.resume_job(id) {
                                        w.push_notification(Notification::error(e), cx);
                                    }
                                },
                            )),
                        )
                    })
                    .child(
                        icon_button(("job-open", id), open_icon, open_a11y).on_click(
                            cx.listener(move |this, _, w, cx| this.open_job_target(id, w, cx)),
                        ),
                    )
                    .child(
                        icon_button(
                            ("job-remove", id),
                            LucideIcon::Trash,
                            i18n::downloads::remove_a11y(l),
                        )
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.confirm_remove_job(id, w, cx)),
                        ),
                    ),
            );

        let card = GroupBox::new().id(("job-card", id)).fill().child(
            col()
                .gap_3()
                .child(header)
                .child(Self::render_progress(job, cx))
                .child(stats)
                .when_some(job.error.as_ref(), |el, err| {
                    el.child(error_alert(
                        SharedString::from(format!("job-err-{id}")),
                        err.clone(),
                    ))
                })
                .when(!stream_rows.is_empty(), |el| {
                    let count = stream_rows.len();
                    el.child(collapsible_section(
                        i18n::downloads::streams_count(l, count),
                        SharedString::from(format!("job-streams-toggle-{id}")),
                        SharedString::from(format!("job-streams-col-{id}")),
                        self.expanded_jobs.contains(&id),
                        cx.listener(move |this, _, _, cx| {
                            if !this.expanded_jobs.remove(&id) {
                                this.expanded_jobs.insert(id);
                            }
                            cx.notify();
                        }),
                        col()
                            .pt_3()
                            .child(bordered_list(stream_rows, cx))
                            .into_any_element(),
                        cx,
                    ))
                }),
        );
        card_enter(card, ("dl-card", id), cx)
    }
}

impl Render for DownloadsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = active_language(cx);
        let filter = DownloadFilter::from_ix(self.filter_ix);
        let (
            mut active_cnt,
            mut finished_cnt,
            mut has_active,
            mut has_resumable,
            mut has_completed,
        ) = (0, 0, false, false, false);
        let mut filtered = Vec::with_capacity(self.snapshots.len());
        for job in &self.snapshots {
            if DownloadFilter::Active.matches(job.status) {
                active_cnt += 1;
            } else if DownloadFilter::Finished.matches(job.status) {
                finished_cnt += 1;
            }
            has_active |= job.status.is_active();
            has_resumable |= job.status.is_resumable();
            has_completed |= job.status == DownloadStatus::Completed;
            if filter.matches(job.status) {
                filtered.push(job);
            }
        }
        let body = if filtered.is_empty() {
            let ef = if self.snapshots.is_empty() {
                DownloadFilter::All
            } else {
                filter
            };
            let desc = if ef == DownloadFilter::All {
                i18n::downloads::empty_desc_all(l)
            } else {
                i18n::downloads::empty_desc_filtered(l)
            };
            div()
                .w_full()
                .flex_1()
                .min_h_0()
                .px_6()
                .pb_6()
                .child(
                    GroupBox::new().id("downloads-empty-card").fill().child(
                        Empty::new().py_10().header(
                            EmptyHeader::new()
                                .media(
                                    EmptyMedia::new()
                                        .with_variant(EmptyMediaVariant::Icon)
                                        .child(Icon::new(LucideIcon::Download)),
                                )
                                .title(EmptyTitle::new().child(ef.empty_title(l)))
                                .description(EmptyDescription::new().child(desc)),
                        ),
                    ),
                )
                .into_any_element()
        } else {
            let cards: Vec<AnyElement> = filtered
                .into_iter()
                .map(|j| self.render_job_card(j, cx))
                .collect();
            col()
                .id("downloads-list-scroll")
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
                        i18n::downloads::page_title(l),
                        i18n::downloads::page_subtitle(l),
                        None,
                        cx,
                    ))
                    .child(self.render_toolbar(
                        active_cnt,
                        finished_cnt,
                        has_active,
                        has_resumable,
                        has_completed,
                        cx,
                    )),
            )
            .child(body)
    }
}
