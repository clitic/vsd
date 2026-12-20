use std::{path::PathBuf, sync::Arc};

use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription,
    Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _, TitleBar, WindowExt as _,
        badge::Badge,
        button::{Button, ButtonVariants as _},
        h_flex,
        notification::Notification,
        sidebar::{SidebarItem as _, SidebarMenu, SidebarMenuItem},
        status_bar::StatusBar,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    rems,
};
use vsd::tokio::sync::mpsc;

use crate::{
    about::AboutView,
    capture::CaptureView,
    downloads::{DownloadManager, DownloadManagerEvent, DownloadStatus, DownloadsView},
    drm::DrmSystem,
    license::LicenseView,
    motion::page_enter,
    save::SaveView,
    settings::{SettingsGlobal, SettingsView},
    util::format_bytes,
};

/// Top-level workspace sections shown in the primary sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActiveSection {
    Save,
    Capture,
    License,
    Downloads,
    Settings,
    About,
}

impl ActiveSection {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Save => "Save",
            Self::Capture => "Capture",
            Self::License => "License",
            Self::Downloads => "Downloads",
            Self::Settings => "Settings",
            Self::About => "About",
        }
    }

    pub fn page_id(self) -> &'static str {
        match self {
            Self::Save => "active-page-save",
            Self::Capture => "active-page-capture",
            Self::License => "active-page-license",
            Self::Downloads => "active-page-downloads",
            Self::Settings => "active-page-settings",
            Self::About => "active-page-about",
        }
    }
}

/// Event emitted when `CaptureView` forwards a captured request to `SaveView`.
#[derive(Debug, Clone)]
pub struct CaptureToSaveEvent {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub cookies_netscape: Option<String>,
    pub cookies_file: Option<PathBuf>,
}

/// Event emitted when `SaveView` queues a new download and wants to switch to
/// the Downloads view.
#[derive(Debug, Clone, Copy)]
pub struct DownloadQueuedEvent;

/// Event emitted when `SaveView` requests license keys for a specific PSSH box
/// in `LicenseView`.
#[derive(Debug, Clone)]
pub struct SaveToLicenseEvent {
    pub pssh_base64: String,
    pub system: DrmSystem,
}

pub struct VsdApp {
    active_section: ActiveSection,

    save_view: Entity<SaveView>,
    capture_view: Entity<CaptureView>,
    license_view: Entity<LicenseView>,
    downloads_view: Entity<DownloadsView>,
    settings_view: Entity<SettingsView>,
    about_view: Entity<AboutView>,

    active_downloads_count: usize,
    total_speed_label: String,
    jobs_status_sig: Vec<(u64, DownloadStatus)>,

    _subscriptions: Vec<Subscription>,
}

impl VsdApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (dl_tx, mut dl_rx) = mpsc::unbounded_channel::<DownloadManagerEvent>();
        let initial_max_concurrent = cx
            .global::<SettingsGlobal>()
            .0
            .effective_max_concurrent_downloads();
        let download_manager = Arc::new(
            DownloadManager::new(dl_tx, initial_max_concurrent)
                .expect("failed to initialize download manager"),
        );

        let dm_settings = download_manager.clone();
        let sub_settings = cx.observe_global::<SettingsGlobal>(move |_, cx| {
            let limit = cx
                .global::<SettingsGlobal>()
                .0
                .effective_max_concurrent_downloads();
            dm_settings.set_max_concurrent(limit);
            cx.notify();
        });

        let save_view = cx.new(|cx| SaveView::new(download_manager.clone(), window, cx));
        let capture_view = cx.new(|cx| CaptureView::new(download_manager.clone(), window, cx));
        let license_view = cx.new(|cx| LicenseView::new(download_manager.clone(), window, cx));
        let downloads_view = cx.new(|_| DownloadsView::new(download_manager.clone()));
        let settings_view = cx.new(|cx| SettingsView::new(window, cx));
        let about_view = cx.new(|_| AboutView::new());

        let sub_capture = cx.subscribe_in(
            &capture_view,
            window,
            |this, _, event: &CaptureToSaveEvent, window, cx| {
                let url = event.url.clone();
                let headers = event.headers.clone();
                let cookies = event.cookies_netscape.clone();
                let cookies_file = event.cookies_file.clone();
                this.active_section = ActiveSection::Save;
                this.save_view.update(cx, |save, cx| {
                    save.apply_capture_payload(url, headers, cookies, cookies_file, window, cx);
                });
                cx.notify();
            },
        );

        let sub_queued = cx.subscribe_in(
            &save_view,
            window,
            |this, _, _event: &DownloadQueuedEvent, _window, cx| {
                this.active_section = ActiveSection::Downloads;
                cx.notify();
            },
        );

        let sub_license = cx.subscribe_in(
            &save_view,
            window,
            |this, _, event: &SaveToLicenseEvent, window, cx| {
                let pssh = event.pssh_base64.clone();
                let system = event.system;
                this.active_section = ActiveSection::License;
                this.license_view.update(cx, |license, cx| {
                    license.apply_pssh_payload(pssh, system, window, cx);
                });
                cx.notify();
            },
        );

        cx.spawn_in(window, async move |this, cx| {
            while let Some(ev) = dl_rx.recv().await {
                let keep_going = this.update_in(cx, |this, window, cx| match ev {
                    DownloadManagerEvent::JobsChanged(snapshots) => {
                        let mut active_count = 0usize;
                        let mut total_speed = 0.0f64;
                        let mut status_sig = Vec::with_capacity(snapshots.len());
                        for job in &snapshots {
                            status_sig.push((job.id, job.status));
                            if job.status.is_active() {
                                active_count += 1;
                                total_speed += job.speed_bps;
                            }
                        }
                        let speed_label =
                            format!("{}/s", format_bytes(total_speed.max(0.0) as usize));
                        let chrome_changed = this.active_downloads_count != active_count
                            || this.total_speed_label != speed_label;
                        let conflicts_changed = this.jobs_status_sig != status_sig;

                        this.active_downloads_count = active_count;
                        this.total_speed_label = speed_label;
                        this.jobs_status_sig = status_sig;

                        this.downloads_view.update(cx, |view, cx| {
                            view.set_snapshots(snapshots, cx);
                        });
                        if conflicts_changed {
                            this.save_view.update(cx, |save, cx| {
                                save.refresh_conflicts(cx);
                            });
                        }
                        if chrome_changed {
                            cx.notify();
                        }
                    }
                    DownloadManagerEvent::JobCompleted { target } => {
                        window.push_notification(
                            Notification::success(format!("{target} download finished.")),
                            cx,
                        );
                    }
                });
                if keep_going.is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            active_section: ActiveSection::Save,
            save_view,
            capture_view,
            license_view,
            downloads_view,
            settings_view,
            about_view,
            active_downloads_count: 0,
            total_speed_label: "0 B/s".to_owned(),
            jobs_status_sig: Vec::new(),
            _subscriptions: vec![sub_settings, sub_capture, sub_queued, sub_license],
        }
    }

    fn render_sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.active_section;
        let active_count = self.active_downloads_count;

        let nav_item = |section: ActiveSection, icon: LucideIcon| {
            SidebarMenuItem::new(section.title())
                .icon(Icon::new(icon))
                .active(active == section)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.active_section = section;
                    cx.notify();
                }))
        };

        let downloads_item = SidebarMenuItem::new(ActiveSection::Downloads.title())
            .icon(Icon::new(LucideIcon::ArrowDownToLine))
            .active(active == ActiveSection::Downloads)
            .when(active_count > 0, |item| {
                item.suffix(move |_, _| {
                    Tag::primary()
                        .small()
                        .rounded_full()
                        .child(active_count.to_string())
                        .into_any_element()
                })
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.active_section = ActiveSection::Downloads;
                cx.notify();
            }));

        let save_item = nav_item(ActiveSection::Save, LucideIcon::Download);
        let capture_item = nav_item(ActiveSection::Capture, LucideIcon::Radar);
        let license_item = nav_item(ActiveSection::License, LucideIcon::KeyRound);
        let settings_item = nav_item(ActiveSection::Settings, LucideIcon::Settings);
        let about_item = nav_item(ActiveSection::About, LucideIcon::Info);

        let top_menu = SidebarMenu::new()
            .children([save_item, capture_item, license_item, downloads_item])
            .render("sidebar-main-menu", window, cx)
            .into_any_element();

        let bottom_menu = SidebarMenu::new()
            .children([settings_item, about_item])
            .render("sidebar-bottom-menu", window, cx)
            .into_any_element();

        let theme = cx.theme();
        let sidebar_bg = theme.sidebar;
        let sidebar_fg = theme.sidebar_foreground;
        let sidebar_border = theme.sidebar_border;

        v_flex()
            .w(rems(11.))
            .h_full()
            .flex_shrink_0()
            .bg(sidebar_bg)
            .text_color(sidebar_fg)
            .border_r_1()
            .border_color(sidebar_border)
            .p_2()
            .justify_between()
            .gap_2()
            .child(div().flex_1().min_h_0().child(top_menu))
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(sidebar_border)
                    .child(bottom_menu),
            )
    }
}

impl Render for VsdApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let download_dir = cx.global::<SettingsGlobal>().0.effective_download_dir();

        let title_bar = TitleBar::new().child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .pr_3()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(Icon::new(LucideIcon::Film).small())
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child("Video Stream Downloader"),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child("/"),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(self.active_section.title()),
                        ),
                )
                .child(h_flex().gap_2().items_center().when(
                    self.active_downloads_count > 0,
                    |el| {
                        el.child(
                            Badge::new().count(self.active_downloads_count).child(
                                Button::new("titlebar-downloads-jump")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(LucideIcon::Download))
                                    .label(self.total_speed_label.clone())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_section = ActiveSection::Downloads;
                                        cx.notify();
                                    })),
                            ),
                        )
                    },
                )),
        );

        let main_view = match self.active_section {
            ActiveSection::Save => self.save_view.clone().into_any_element(),
            ActiveSection::Capture => self.capture_view.clone().into_any_element(),
            ActiveSection::License => self.license_view.clone().into_any_element(),
            ActiveSection::Downloads => self.downloads_view.clone().into_any_element(),
            ActiveSection::Settings => self.settings_view.clone().into_any_element(),
            ActiveSection::About => self.about_view.clone().into_any_element(),
        };

        let animated_content = page_enter(
            div()
                .size_full()
                .flex()
                .flex_col()
                .min_h_0()
                .child(main_view),
            self.active_section.page_id(),
            cx,
        );

        let workspace = h_flex()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .child(self.render_sidebar(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .bg(cx.theme().background)
                    .child(animated_content),
            );

        let status_left = h_flex().items_center().child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(download_dir.display().to_string()),
        );

        let status_right = h_flex().items_center().child(
            Button::new("footer-github")
                .ghost()
                .xsmall()
                .icon(Icon::new(LucideIcon::Github))
                .accessibility_label("Open vsd repository on GitHub")
                .on_click(|_, _, cx| {
                    cx.open_url("https://github.com/clitic/vsd");
                }),
        );

        let status_bar = StatusBar::new().left(status_left).right(status_right);

        v_flex()
            .size_full()
            .child(title_bar)
            .child(workspace)
            .child(status_bar)
    }
}
