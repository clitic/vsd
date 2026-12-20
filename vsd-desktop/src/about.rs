use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement,
    Render, SharedString, StatefulInteractiveElement as _, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex,
        scroll::ScrollableElement as _, tag::Tag, v_flex,
    },
    div,
};

use crate::{
    core::settings::active_language,
    i18n,
    ui::widgets::{grouped_card, page_header},
};

pub struct AboutView;

impl AboutView {
    pub fn new() -> Self {
        Self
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

    fn external_link(
        id: &'static str,
        label: impl Into<SharedString>,
        href: impl Into<SharedString>,
        cx: &App,
    ) -> AnyElement {
        let href: SharedString = href.into();
        let link_color = cx.theme().link;
        let link_active = cx.theme().link_active;
        div()
            .id(id)
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .cursor_pointer()
            .hover(move |s| s.text_color(link_color))
            .active(move |s| s.text_color(link_active))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(move |_, _, cx| {
                cx.open_url(&href);
            })
            .child(label.into())
            .into_any_element()
    }

    fn link_row(
        id: &'static str,
        icon: LucideIcon,
        label: &'static str,
        url: &'static str,
        cx: &App,
    ) -> AnyElement {
        Self::info_row(icon, label, Self::external_link(id, url, url, cx), cx)
    }
}

impl Render for AboutView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = active_language(cx);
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
                            .child(i18n::common::app_title(l)),
                    )
                    .child(Tag::secondary().small().child(format!("v{}", vsd::VERSION))),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(i18n::about::description(l)),
            )
            .into_any_element();

        let muted_value = |value: SharedString| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(value)
                .into_any_element()
        };

        let authors = env!("CARGO_PKG_AUTHORS");
        let author_value = if let Some((name, rest)) = authors.split_once('<')
            && let Some((email, tail)) = rest.split_once('>')
        {
            let name = name.trim();
            let email = email.trim();
            h_flex()
                .items_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(Self::external_link(
                    "about-link-author-profile",
                    name.to_owned(),
                    format!("https://github.com/{name}"),
                    cx,
                ))
                .child(" <")
                .child(Self::external_link(
                    "about-link-author-email",
                    email.to_owned(),
                    format!("mailto:{email}"),
                    cx,
                ))
                .child(format!(">{tail}"))
                .into_any_element()
        } else {
            muted_value(authors.into())
        };

        let license_value = h_flex()
            .items_center()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(Self::external_link(
                "about-link-license-mit",
                "MIT",
                "https://opensource.org/licenses/MIT",
                cx,
            ))
            .child(" OR ")
            .child(Self::external_link(
                "about-link-license-apache",
                "Apache-2.0",
                "https://www.apache.org/licenses/LICENSE-2.0",
                cx,
            ))
            .into_any_element();

        let mut rows = vec![
            overview_header,
            Self::info_row(LucideIcon::User, i18n::about::author(l), author_value, cx),
            Self::info_row(
                LucideIcon::Scale,
                i18n::about::license(l),
                license_value,
                cx,
            ),
        ];
        rows.extend(
            [
                (
                    "about-link-docs",
                    LucideIcon::BookOpen,
                    i18n::about::docs(l),
                    "https://clitic.github.io/vsd",
                ),
                (
                    "about-link-releases",
                    LucideIcon::Tag,
                    i18n::about::releases(l),
                    "https://github.com/clitic/vsd/releases",
                ),
                (
                    "about-link-repo",
                    LucideIcon::Github,
                    i18n::about::repo(l),
                    "https://github.com/clitic/vsd",
                ),
                (
                    "about-link-issues",
                    LucideIcon::CircleAlert,
                    i18n::about::issues(l),
                    "https://github.com/clitic/vsd/issues",
                ),
            ]
            .into_iter()
            .map(|(id, icon, label, url)| Self::link_row(id, icon, label, url, cx)),
        );
        let about_card = grouped_card(None, rows, cx);

        let content = v_flex()
            .id("about-view-scroll")
            .size_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p_6()
            .gap_5()
            .child(page_header(
                i18n::about::title(l),
                i18n::about::subtitle(l),
                None,
                cx,
            ))
            .child(about_card);

        v_flex().size_full().flex_1().min_h_0().child(content)
    }
}
