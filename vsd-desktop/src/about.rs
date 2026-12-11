use std::path::PathBuf;

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement, Render,
    SharedString, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _,
        button::Button,
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        link::Link,
        notification::Notification,
        scroll::ScrollableElement as _,
        tag::Tag,
        v_flex,
    },
    div,
};

use crate::{
    settings::{SettingsGlobal, data_dir_path},
    widgets::page_header,
};

pub struct AboutView;

impl AboutView {
    pub fn new() -> Self {
        Self
    }

    fn open_directory(path: PathBuf, window: &mut Window, cx: &mut App) {
        if path.is_dir() {
            cx.open_with_system(&path);
        } else {
            window.push_notification(
                Notification::warning(format!(
                    "Directory '{}' does not exist yet.",
                    path.display()
                )),
                cx,
            );
        }
    }

    fn info_row(icon: LucideIcon, label: &'static str, right: AnyElement, cx: &App) -> AnyElement {
        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(icon)
                            .small()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(cx.theme().foreground)
                            .child(label),
                    ),
            )
            .child(div().min_w_0().child(right))
            .into_any_element()
    }

    fn path_row(
        id: &'static str,
        icon: LucideIcon,
        label: &'static str,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let display_path = path.display().to_string();
        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_6()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(icon)
                            .small()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(div().text_sm().font_medium().child(label))
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(display_path),
                            ),
                    ),
            )
            .child(
                div().flex_shrink_0().child(
                    Button::new(id)
                        .outline()
                        .small()
                        .icon(Icon::new(LucideIcon::FolderOpen))
                        .label("Open Folder")
                        .on_click(move |_, window, cx| {
                            Self::open_directory(path.clone(), window, cx);
                        }),
                ),
            )
            .into_any_element()
    }

    fn link_row(
        id: &'static str,
        icon: LucideIcon,
        label: &'static str,
        url: &'static str,
        cx: &App,
    ) -> AnyElement {
        let link = Link::new(id)
            .href(url)
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(url)
                    .child(Icon::new(LucideIcon::ExternalLink).xsmall()),
            )
            .into_any_element();

        Self::info_row(icon, label, link, cx)
    }

    fn grouped_card(title: Option<&'static str>, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
        let divider_color = cx.theme().border.opacity(0.35);
        let mut stack = v_flex().gap_3().w_full().min_w_0();
        for (idx, row) in rows.into_iter().enumerate() {
            if idx > 0 {
                stack = stack.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .pt_3()
                        .border_t_1()
                        .border_color(divider_color)
                        .child(row),
                );
            } else {
                stack = stack.child(row);
            }
        }

        let box_el = GroupBox::new().fill();
        match title {
            Some(title) => box_el.title(title).child(stack).into_any_element(),
            None => box_el.child(stack).into_any_element(),
        }
    }
}

impl Render for AboutView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<SettingsGlobal>().0.clone();
        let data_dir = data_dir_path();
        let download_dir = settings.effective_download_dir();

        let overview_header = v_flex()
            .w_full()
            .min_w_0()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(LucideIcon::Film)
                            .small()
                            .text_color(cx.theme().primary),
                    )
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("Video Stream Downloader"),
                    )
                    .child(
                        Tag::secondary()
                            .small()
                            .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(env!("CARGO_PKG_DESCRIPTION")),
            )
            .into_any_element();

        let muted_value = |value: SharedString| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(value)
                .into_any_element()
        };

        let overview_card = Self::grouped_card(
            None,
            vec![
                overview_header,
                Self::info_row(
                    LucideIcon::User,
                    "Author",
                    muted_value(env!("CARGO_PKG_AUTHORS").into()),
                    cx,
                ),
                Self::info_row(
                    LucideIcon::Scale,
                    "License",
                    muted_value(env!("CARGO_PKG_LICENSE").into()),
                    cx,
                ),
            ],
            cx,
        );

        let storage_card = Self::grouped_card(
            Some("Storage"),
            vec![
                Self::path_row(
                    "about-open-data-dir",
                    LucideIcon::Database,
                    "Data Directory",
                    data_dir,
                    cx,
                ),
                Self::path_row(
                    "about-open-download-dir",
                    LucideIcon::HardDrive,
                    "Downloads Directory",
                    download_dir,
                    cx,
                ),
            ],
            cx,
        );

        let resources_card = Self::grouped_card(
            Some("Resources"),
            vec![
                Self::link_row(
                    "about-link-repo",
                    LucideIcon::Github,
                    "Source Repository",
                    "https://github.com/clitic/vsd",
                    cx,
                ),
                Self::link_row(
                    "about-link-docs",
                    LucideIcon::BookOpen,
                    "Documentation",
                    "https://clitic.github.io/vsd",
                    cx,
                ),
                Self::link_row(
                    "about-link-releases",
                    LucideIcon::Tag,
                    "Releases",
                    "https://github.com/clitic/vsd/releases",
                    cx,
                ),
                Self::link_row(
                    "about-link-issues",
                    LucideIcon::CircleAlert,
                    "Issue Tracker",
                    "https://github.com/clitic/vsd/issues",
                    cx,
                ),
            ],
            cx,
        );

        let content = v_flex()
            .id("about-view-scroll")
            .size_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p_6()
            .gap_5()
            .child(page_header(
                "About",
                "Application details, local storage locations, and project resources.",
                None,
                cx,
            ))
            .child(overview_card)
            .child(storage_card)
            .child(resources_card);

        v_flex().size_full().flex_1().min_h_0().child(content)
    }
}
