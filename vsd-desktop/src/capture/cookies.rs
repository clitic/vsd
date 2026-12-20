use std::path::PathBuf;

use gpui_kit::{
    AnyElement, App, ClickEvent, IntoElement, ParentElement, SharedString, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        Disableable as _, Icon, Sizable as _, Size,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        h_flex,
        tag::Tag,
    },
};

use super::browser::count_netscape_cookies_in_file;
use crate::i18n::{self, lang};

/// Tracks an attached Netscape cookies file, its parsed cookie count, and
/// synchronization with global Settings defaults while preserving manual edits.
#[derive(Clone, Debug)]
pub(super) struct CookiesFileSelection {
    path: Option<PathBuf>,
    status: Option<Result<usize, String>>,
    last_default: Option<PathBuf>,
}

impl CookiesFileSelection {
    pub fn from_default(default_path: Option<PathBuf>) -> Self {
        let status = default_path.as_deref().map(count_netscape_cookies_in_file);
        Self {
            path: default_path.clone(),
            status,
            last_default: default_path,
        }
    }

    pub fn valid_path(&self) -> Option<PathBuf> {
        if matches!(self.status, Some(Err(_))) {
            return None;
        }
        self.path.clone()
    }

    pub fn set_path(&mut self, path: Option<PathBuf>) {
        self.status = path.as_deref().map(count_netscape_cookies_in_file);
        self.path = path;
    }

    pub fn sync_default(&mut self, current_default: Option<PathBuf>) -> bool {
        if self.last_default == current_default {
            return false;
        }
        if self.path == self.last_default || self.path.is_none() {
            self.set_path(current_default.clone());
        }
        self.last_default = current_default;
        true
    }
}

/// Render the attached cookies status chip (`Attached N cookies from ...`) with
/// a clear button, or a standalone error alert when the file cannot be read or parsed.
pub(super) fn render_cookies_badge(
    selection: &CookiesFileSelection,
    clear_btn_id: impl Into<SharedString>,
    disabled: bool,
    cx: &App,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Option<AnyElement> {
    let path = selection.path.as_ref()?;
    if let Some(Err(err)) = &selection.status {
        return Some(
            Alert::error("cap-cookies-error-alert", err.clone())
                .with_size(Size::Small)
                .into_any_element(),
        );
    }

    let l = lang(cx);
    let clear_id: SharedString = clear_btn_id.into();
    let clear_btn = Button::new(clear_id)
        .ghost()
        .xsmall()
        .icon(Icon::new(LucideIcon::Trash))
        .accessibility_label(i18n::capture_remove_cookies_a11y(l))
        .disabled(disabled)
        .on_click(on_clear);

    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());
    let tag = match &selection.status {
        Some(Ok(count)) => Tag::primary()
            .small()
            .child(i18n::capture_attached_cookies_count(l, *count, &file_name)),
        Some(Err(_)) => unreachable!(),
        None => Tag::primary()
            .small()
            .child(i18n::capture_attached_cookies(l, &file_name)),
    };
    Some(
        h_flex()
            .gap_1p5()
            .items_center()
            .child(tag)
            .child(clear_btn)
            .into_any_element(),
    )
}

/// Secondary outline `Load Cookies` button for selecting a Netscape cookies file.
pub(super) fn load_cookies_button(
    id: impl Into<SharedString>,
    disabled: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let l = lang(cx);
    let id: SharedString = id.into();
    Button::new(id)
        .outline()
        .icon(Icon::new(LucideIcon::Cookie))
        .label(i18n::capture_load_cookies(l))
        .accessibility_label(i18n::capture_load_cookies_a11y(l))
        .disabled(disabled)
        .on_click(on_click)
}
