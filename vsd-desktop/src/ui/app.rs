use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _, TitleBar, WindowExt as _,
        badge::Badge,
        button::{Button, ButtonVariants as _},
        h_flex,
        notification::Notification,
        sidebar::{Sidebar, SidebarCollapsible, SidebarMenu, SidebarMenuItem},
        status_bar::StatusBar,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    rems,
};

use crate::{
    logic::downloader::{DownloadManager, DownloadManagerEvent},
    ui::{
        SettingsGlobal,
        motion::page_enter,
        views::{
            ActiveSection, CaptureToSaveEvent, DownloadQueuedEvent, SaveToLicenseEvent,
            capture_view::CaptureView, downloads_view::DownloadsView, format_bytes,
            license_view::LicenseView, save_view::SaveView, settings_view::SettingsView,
        },
    },
};

pub struct VsdApp {
    active_section: ActiveSection,

    save_view: Entity<SaveView>,
    capture_view: Entity<CaptureView>,
    license_view: Entity<LicenseView>,
    downloads_view: Entity<DownloadsView>,
    settings_view: Entity<SettingsView>,

    active_downloads_count: usize,
    total_speed_bps: f64,

    _subscriptions: Vec<Subscription>,
}

impl VsdApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (dl_tx, dl_rx) = async_channel::unbounded::<DownloadManagerEvent>();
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
            while let Ok(ev) = dl_rx.recv().await {
                let keep_going = this.update_in(cx, |this, window, cx| match ev {
                    DownloadManagerEvent::JobsChanged(snapshots) => {
                        this.active_downloads_count =
                            snapshots.iter().filter(|j| j.status.is_active()).count();
                        this.total_speed_bps = snapshots
                            .iter()
                            .filter(|j| j.status.is_active())
                            .map(|j| j.speed_bps)
                            .sum();
                        this.downloads_view.update(cx, |view, cx| {
                            view.set_snapshots(snapshots, cx);
                        });
                        this.save_view.update(cx, |_, cx| {
                            cx.notify();
                        });
                        cx.notify();
                    }
                    DownloadManagerEvent::JobCompleted { title, output, .. } => {
                        let msg = format!("Completed '{title}' -> {}", output.display());
                        window.push_notification(Notification::success(msg), cx);
                    }
                    DownloadManagerEvent::JobFailed { title, error, .. } => {
                        window.push_notification(
                            Notification::error(format!("Download failed for '{title}': {error}")),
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
            active_downloads_count: 0,
            total_speed_bps: 0.0,
            _subscriptions: vec![sub_settings, sub_capture, sub_queued, sub_license],
        }
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> Sidebar<SidebarMenu> {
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

        Sidebar::new("app-sidebar")
            .w(rems(11.))
            .collapsible(SidebarCollapsible::None)
            .child(SidebarMenu::new().children([
                nav_item(ActiveSection::Save, LucideIcon::Download),
                nav_item(ActiveSection::Capture, LucideIcon::Radar),
                nav_item(ActiveSection::License, LucideIcon::KeyRound),
                downloads_item,
                nav_item(ActiveSection::Settings, LucideIcon::Settings),
            ]))
    }
}

impl Render for VsdApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<SettingsGlobal>().0.clone();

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
                                    .label(format!(
                                        "{}/s",
                                        format_bytes(self.total_speed_bps.max(0.0) as usize)
                                    ))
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
        };

        let page_id = SharedString::from(format!("active-page-{:?}", self.active_section));
        let animated_content = page_enter(
            div()
                .size_full()
                .flex()
                .flex_col()
                .min_h_0()
                .child(main_view),
            page_id,
            cx,
        );

        let workspace = h_flex()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .child(self.render_sidebar(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .bg(cx.theme().background)
                    .child(animated_content),
            );

        let download_dir = settings.effective_download_dir();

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
