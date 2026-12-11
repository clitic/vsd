pub mod about_view;
pub mod capture_view;
pub mod downloads_view;
pub mod license_view;
pub mod save_view;
pub mod settings_view;

use std::path::PathBuf;

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, IntoElement, ParentElement, SharedString, Styled,
    Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{InputState, TextareaState},
        notification::Notification,
        tag::Tag,
        v_flex,
    },
    div,
};

use crate::logic::{
    capture::count_netscape_cookies_in_file, drm::DrmSystem, settings::validate_proxy_url,
};
use crate::ui::SettingsGlobal;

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

/// Reusable page header with crisp typographic hierarchy.
pub fn page_header(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let title: SharedString = title.into();
    let subtitle: SharedString = subtitle.into();

    div()
        .w_full()
        .flex()
        .flex_row()
        .items_start()
        .justify_between()
        .gap_4()
        .child(
            v_flex()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(div().text_xl().font_semibold().child(title))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(subtitle),
                ),
        )
        .children(trailing)
        .into_any_element()
}

/// Shared muted uppercase/compact form field label.
pub fn field_label(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    let text: SharedString = text.into();
    div()
        .text_xs()
        .font_medium()
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

/// Keep a per-view cookies file `InputState` aligned with global default cookies
/// whenever Settings changes, while respecting manual per-view overrides.
pub fn sync_default_cookies_input(
    input: &Entity<InputState>,
    last_default: &mut Option<PathBuf>,
    current_default: Option<PathBuf>,
    window: &mut Window,
    cx: &mut App,
) {
    if *last_default == current_default {
        return;
    }

    let prev_str = last_default
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let next_str = current_default
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let current_val = input.read(cx).value().trim().to_string();

    if (current_val == prev_str || current_val.is_empty()) && current_val != next_str {
        input.update(cx, |inp, cx| inp.set_value(next_str, window, cx));
    }
    *last_default = current_default;
}

/// Trim clipboard text and replace `input`'s value, showing an informational
/// notice when the clipboard has no non-empty text. Returns `true` if updated.
pub fn paste_clipboard_into_input(
    input: &Entity<InputState>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
        let trimmed = text.trim().to_string();
        if !trimmed.is_empty() {
            input.update(cx, |state, cx| state.set_value(trimmed, window, cx));
            return true;
        }
    }
    window.push_notification(Notification::info("Clipboard has no text to paste."), cx);
    false
}

/// Trailing clipboard paste icon button shared by primary URL/source inputs.
pub fn input_paste_button(
    id: impl Into<SharedString>,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let id: SharedString = id.into();
    Button::new(id)
        .ghost()
        .xsmall()
        .tab_stop(false)
        .icon(Icon::new(LucideIcon::ClipboardPaste))
        .accessibility_label("Paste from clipboard")
        .disabled(disabled)
        .on_click(on_click)
}

/// Tracks an attached Netscape cookies file, its parsed cookie count, and
/// synchronization with global Settings defaults while preserving manual edits.
#[derive(Clone, Debug)]
pub struct CookiesFileSelection {
    pub path: Option<PathBuf>,
    pub status: Option<Result<usize, String>>,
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

/// Render the attached cookies status chip (`Attached N cookies from ...` or
/// orange parse warning) paired with a dustbin clear button.
pub fn render_cookies_badge(
    selection: &CookiesFileSelection,
    clear_btn_id: impl Into<SharedString>,
    disabled: bool,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Option<AnyElement> {
    let path = selection.path.as_ref()?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());
    let tag = match &selection.status {
        Some(Ok(count)) => {
            let noun = if *count == 1 { "cookie" } else { "cookies" };
            Tag::primary()
                .small()
                .child(format!("Attached {count} {noun} from {file_name}"))
        }
        Some(Err(_)) => Tag::warning()
            .small()
            .child(format!("Could not parse cookies from {file_name}")),
        None => Tag::primary()
            .small()
            .child(format!("Attached cookies from {file_name}")),
    };
    let clear_id: SharedString = clear_btn_id.into();
    Some(
        h_flex()
            .gap_1p5()
            .items_center()
            .child(tag)
            .child(
                Button::new(clear_id)
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(LucideIcon::Trash))
                    .accessibility_label("Remove attached cookies")
                    .disabled(disabled)
                    .on_click(on_clear),
            )
            .into_any_element(),
    )
}

/// Secondary outline `Load Cookies` button shared between Capture and License views.
pub fn load_cookies_button(
    id: impl Into<SharedString>,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let id: SharedString = id.into();
    Button::new(id)
        .outline()
        .icon(Icon::new(LucideIcon::Cookie))
        .label("Load Cookies")
        .accessibility_label("Attach Netscape cookies file")
        .disabled(disabled)
        .on_click(on_click)
}

/// Validate and return the normalized global proxy URL from `SettingsGlobal`.
pub fn validated_global_proxy(cx: &App) -> Result<Option<String>, String> {
    validate_proxy_url(cx.global::<SettingsGlobal>().0.proxy.as_deref())
}

/// Open a file picker for Netscape `cookies.txt` and apply the chosen path to `V`.
pub fn browse_cookies_file_into<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    apply: impl FnOnce(&mut V, PathBuf, &mut Context<V>) + 'static,
) {
    let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Select Netscape cookies.txt".into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = rx.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = this.update_in(cx, |view, _, cx| {
            apply(view, path, cx);
            cx.notify();
        });
    })
    .detach();
}

/// Multi-line textarea wrapped in a dedicated overflow-clipping content container
/// so vertically scrolled lines stay clear of the top and bottom borders while
/// the outer border and focus ring remain unclipped.
pub fn multiline_textarea(
    state: &gpui_kit::Entity<TextareaState>,
    disabled: bool,
    window: &gpui_kit::Window,
    cx: &gpui_kit::App,
) -> gpui_kit::AnyElement {
    use gpui_kit::{
        Focusable as _, InteractiveElement as _, MouseButton,
        component::{Colorize as _, ThemeStyled as _, input::Textarea},
        prelude::FluentBuilder as _,
    };

    let focus_handle = state.read(cx).focus_handle(cx).clone();
    let is_focused = !disabled && focus_handle.is_focused(window);
    let theme = cx.theme();
    let bg = if disabled {
        theme.input.mix_oklab(theme.transparent, 0.8)
    } else {
        theme.input_background()
    };

    v_flex()
        .relative()
        .w_full()
        .min_w_0()
        .h_24()
        .rounded(theme.radius)
        .border_1()
        .border_color(if is_focused { theme.ring } else { theme.input })
        .bg(bg)
        .py_1p5()
        .when(is_focused, |el| el.focus_ring_style(window, cx))
        .when(!disabled, |el| {
            el.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                focus_handle.focus(window, cx);
            })
        })
        .child(
            div()
                .flex_1()
                .w_full()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .child(
                    Textarea::new(state)
                        .appearance(false)
                        .small()
                        .disabled(disabled)
                        .size_full()
                        .min_w_0(),
                ),
        )
        .into_any_element()
}

pub fn headers_textarea(
    state: &gpui_kit::Entity<TextareaState>,
    disabled: bool,
    window: &gpui_kit::Window,
    cx: &gpui_kit::App,
) -> gpui_kit::AnyElement {
    multiline_textarea(state, disabled, window, cx)
}

/// Shared `HTTP Headers` label, multi-line textarea, and inline parse error alert.
pub fn headers_field(
    state: &gpui_kit::Entity<TextareaState>,
    error_id: impl Into<SharedString>,
    error: Option<String>,
    window: &gpui_kit::Window,
    cx: &gpui_kit::App,
) -> gpui_kit::AnyElement {
    use gpui_kit::{component::alert::Alert, prelude::FluentBuilder as _};

    let error_id: SharedString = error_id.into();
    v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(field_label("HTTP Headers", cx))
        .child(headers_textarea(state, false, window, cx))
        .when_some(error, |el, err| {
            el.child(
                div()
                    .pt_1p5()
                    .child(Alert::error(error_id, err).with_size(gpui_kit::component::Size::Small)),
            )
        })
        .into_any_element()
}

/// Collapsible toggle row and content container shared across forms and job cards.
pub fn collapsible_section(
    title: impl Into<SharedString>,
    toggle_id: impl Into<SharedString>,
    motion_id: impl Into<SharedString>,
    open: bool,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    content: AnyElement,
    cx: &App,
) -> AnyElement {
    use gpui_kit::{
        InteractiveElement as _, StatefulInteractiveElement as _,
        component::collapsible::Collapsible,
    };

    let title: SharedString = title.into();
    let toggle_id: SharedString = toggle_id.into();
    let motion_id: SharedString = motion_id.into();
    let chev = if open {
        LucideIcon::ChevronDown
    } else {
        LucideIcon::ChevronRight
    };

    let toggle = h_flex()
        .id(toggle_id)
        .w_full()
        .justify_between()
        .items_center()
        .pt_2()
        .border_t_1()
        .border_color(cx.theme().border)
        .cursor_pointer()
        .on_click(on_toggle)
        .child(
            h_flex()
                .gap_1p5()
                .items_center()
                .child(
                    Icon::new(chev)
                        .small()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .child(title),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(if open { "Hide" } else { "Show" }),
        );

    Collapsible::new()
        .open(open)
        .motion_id(motion_id)
        .child(toggle)
        .content(content)
        .into_any_element()
}

/// Format a byte count with a space between value and binary unit (e.g. `25.5 MiB`).
pub fn format_bytes(bytes: usize) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;

    let value = bytes as f64;
    if value >= GIB {
        format!("{:.1} GiB", value / GIB)
    } else if value >= MIB {
        format!("{:.1} MiB", value / MIB)
    } else if value >= KIB {
        format!("{:.1} KiB", value / KIB)
    } else {
        format!("{bytes} B")
    }
}
