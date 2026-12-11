mod actions;
mod decryption;
mod output;
mod playlist;
mod source_card;
mod streams;

pub use playlist::format_stream_label;

use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement, Render, Styled, Window,
    component::{
        input::{InputEvent, InputState, TextareaState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    prelude::FluentBuilder as _,
};
use vsd::playlist::MediaPlaylist;

use self::playlist::{LoadedPlaylist, StreamSummary};
use crate::{
    app::{DownloadQueuedEvent, SaveToLicenseEvent},
    downloads::DownloadManager,
    drm::{EncryptionSummary, summarize_selected_encryption},
    muxer::{MuxPlan, compute_selection_hash, evaluate_mux_plan, format_download_target},
    settings::{SettingsGlobal, format_headers_lines, merge_headers},
    widgets::page_header,
};

pub struct SaveView {
    download_manager: Arc<DownloadManager>,

    // Primary source & action inputs
    url_input: Entity<InputState>,
    base_url_input: Entity<InputState>,
    output_input: Entity<InputState>,
    output_user_edited: bool,
    stashed_output_name: Option<String>,

    // Inline extra request options (collapsed by default inside source card)
    options_open: bool,
    headers_input: Entity<TextareaState>,
    cookies_file_input: Entity<InputState>,
    last_default_cookies: Option<PathBuf>,
    last_download_dir: PathBuf,
    last_ffmpeg_path: Option<PathBuf>,
    ffmpeg_available: bool,
    query_input: Entity<InputState>,
    clip_input: Entity<InputState>,
    merge: bool,

    // Captured headers & browser cookies attached via Capture -> Download
    attached_headers_count: usize,
    attached_cookies_netscape: Option<(String, usize)>,

    // Manual DRM keys input
    manual_keys_input: Entity<TextareaState>,

    // Loaded playlist & stream state
    loading_playlist: bool,
    load_error: Option<String>,
    loaded: Option<LoadedPlaylist>,
    loaded_source_input: String,
    stream_summaries: Vec<StreamSummary>,
    selected_indices: BTreeSet<usize>,
    default_selected_indices: BTreeSet<usize>,

    _subscriptions: Vec<gpui_kit::Subscription>,
}

impl EventEmitter<DownloadQueuedEvent> for SaveView {}
impl EventEmitter<SaveToLicenseEvent> for SaveView {}

impl SaveView {
    pub fn new(
        download_manager: Arc<DownloadManager>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = cx.global::<SettingsGlobal>().0.clone();
        let initial_ffmpeg_path = settings.ffmpeg_path.clone();
        let initial_ffmpeg_available = settings.resolved_ffmpeg().is_some();
        let default_headers = format_headers_lines(&settings.defaults.headers);

        let url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://example.com/playlist.m3u8, .mpd URL, or local playlist file")
        });
        let base_url_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("https://cdn.example.com/streams/"));
        let output_input = cx.new(|cx| InputState::new(window, cx).placeholder("vsd-output.mp4"));
        let headers_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder("Key: Value (one per line)")
                .default_value(default_headers)
        });
        let cookies_file_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Path to Netscape cookies.txt")
                .default_value(
                    settings
                        .defaults
                        .cookies_file
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                )
        });
        let query_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("key=value&token=abc123"));
        let clip_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("01:00-05:30 or 30-90"));
        let manual_keys_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder("KID:KEY in hex (one per line)")
        });

        let sub_url = cx.subscribe_in(
            &url_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && !this.loading_playlist {
                    this.load_playlist(window, cx);
                }
                cx.notify();
            },
        );
        let sub_out = cx.subscribe_in(
            &output_input,
            window,
            |this, _, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    if !this.output_user_edited && this.loaded.is_some() {
                        this.output_user_edited = true;
                    }
                    cx.notify();
                }
            },
        );
        let sub_headers = cx.subscribe_in(
            &headers_input,
            window,
            |_this, _, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        let sub_keys = cx.subscribe_in(
            &manual_keys_input,
            window,
            |_this, _, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        let sub_settings = cx.observe_global::<SettingsGlobal>(|_, cx| {
            cx.notify();
        });

        Self {
            download_manager,
            url_input,
            base_url_input,
            output_input,
            output_user_edited: false,
            stashed_output_name: None,
            options_open: false,
            headers_input,
            cookies_file_input,
            last_default_cookies: settings.defaults.cookies_file.clone(),
            last_download_dir: settings.effective_download_dir(),
            last_ffmpeg_path: initial_ffmpeg_path,
            ffmpeg_available: initial_ffmpeg_available,
            query_input,
            clip_input,
            merge: true,
            attached_headers_count: 0,
            attached_cookies_netscape: None,
            manual_keys_input,
            loading_playlist: false,
            load_error: None,
            loaded: None,
            loaded_source_input: String::new(),
            stream_summaries: Vec::new(),
            selected_indices: BTreeSet::new(),
            default_selected_indices: BTreeSet::new(),
            _subscriptions: vec![sub_url, sub_out, sub_headers, sub_keys, sub_settings],
        }
    }

    /// Receive URL + headers + captured browser cookies from `CaptureView` and
    /// immediately inspect the playlist.
    pub fn apply_capture_payload(
        &mut self,
        url: String,
        headers: Vec<(String, String)>,
        cookies_netscape: Option<String>,
        cookies_file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let defaults = &cx.global::<SettingsGlobal>().0.defaults;
        let merged_headers = merge_headers(&defaults.headers, &headers);
        let formatted_headers = format_headers_lines(&merged_headers);

        self.url_input
            .update(cx, |s, cx| s.set_value(url, window, cx));
        self.headers_input
            .update(cx, |s, cx| s.set_value(formatted_headers, window, cx));
        if let Some(path) = cookies_file {
            self.cookies_file_input.update(cx, |s, cx| {
                s.set_value(path.display().to_string(), window, cx)
            });
        }
        self.attached_headers_count = headers.len();
        self.attached_cookies_netscape = cookies_netscape.and_then(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                let count = vsd::cookie::Cookies::parse(trimmed.as_bytes())
                    .map(|c| c.len())
                    .unwrap_or(0);
                Some((raw, count))
            }
        });
        cx.notify();
        self.load_playlist(window, cx);
    }

    fn sync_default_output_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loaded.is_none() {
            return;
        }
        let selected = self.selected_streams();
        let settings = &cx.global::<SettingsGlobal>().0;
        let download_dir = settings.effective_download_dir();

        let mux_plan = if selected.is_empty() {
            None
        } else {
            Some(evaluate_mux_plan(
                &selected,
                true,
                self.merge && self.ffmpeg_available,
                &download_dir,
                "",
            ))
        };

        match mux_plan {
            Some(MuxPlan::Mux {
                output_filename, ..
            }) => {
                if self.output_user_edited {
                    let restored = self.stashed_output_name.take();
                    self.output_input.update(cx, |s, cx| {
                        s.set_placeholder(output_filename, window, cx);
                        if let Some(val) = restored {
                            s.set_value(val, window, cx);
                        }
                    });
                    return;
                }

                self.stashed_output_name = None;
                self.output_input.update(cx, |s, cx| {
                    s.set_placeholder(output_filename.clone(), window, cx);
                    s.set_value(output_filename, window, cx);
                });
                self.output_user_edited = false;
            }
            other => {
                let placeholder = match &other {
                    Some(plan @ MuxPlan::NoMux) => format_download_target(
                        plan,
                        &download_dir.join(compute_selection_hash(&selected)),
                    ),
                    _ => "Select at least one stream above to enable download.".to_owned(),
                };
                let current_val = self.output_input.read(cx).value().to_string();
                if self.output_user_edited
                    && self.stashed_output_name.is_none()
                    && !current_val.is_empty()
                {
                    self.stashed_output_name = Some(current_val);
                }
                self.output_input.update(cx, |s, cx| {
                    s.set_placeholder(placeholder, window, cx);
                    if !s.value().is_empty() {
                        s.set_value("", window, cx);
                    }
                });
            }
        }
    }

    fn selected_streams(&self) -> Vec<MediaPlaylist> {
        let Some(loaded) = &self.loaded else {
            return Vec::new();
        };
        self.selected_indices
            .iter()
            .filter_map(|ix| loaded.master.streams.get(*ix).cloned())
            .collect()
    }

    fn selected_vec(&self) -> Vec<usize> {
        self.selected_indices.iter().copied().collect()
    }

    fn current_mux_plan(&self, cx: &App) -> Option<MuxPlan> {
        let selected = self.selected_streams();
        if selected.is_empty() {
            return None;
        }
        let settings = &cx.global::<SettingsGlobal>().0;
        let download_dir = settings.effective_download_dir();
        let effective_merge = self.merge && self.ffmpeg_available;
        let user_out = if effective_merge {
            self.output_input.read(cx).value().to_string()
        } else {
            String::new()
        };
        Some(evaluate_mux_plan(
            &selected,
            true,
            effective_merge,
            &download_dir,
            &user_out,
        ))
    }

    fn encryption_summary(&self) -> EncryptionSummary {
        let Some(loaded) = &self.loaded else {
            return EncryptionSummary::default();
        };
        let indices = self.selected_vec();
        summarize_selected_encryption(&loaded.encryption_infos, &indices)
    }

    fn collect_cookies(&self, cx: &App) -> (Option<PathBuf>, Option<String>) {
        let path_str = self.cookies_file_input.read(cx).value().trim().to_string();
        let file = if path_str.is_empty() {
            None
        } else {
            Some(PathBuf::from(path_str))
        };
        let netscape = self
            .attached_cookies_netscape
            .as_ref()
            .map(|(raw, _)| raw.clone())
            .filter(|s| !s.trim().is_empty());
        (file, netscape)
    }

    fn optional_non_empty(value: &str) -> Option<String> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    fn global_threads_retries(cx: &App) -> (u8, u8) {
        let settings = &cx.global::<SettingsGlobal>().0;
        (settings.threads.clamp(1, 16), settings.retries.clamp(1, 20))
    }
}

impl Render for SaveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = &cx.global::<SettingsGlobal>().0;
        let current_default = settings.defaults.cookies_file.clone();
        let current_download_dir = settings.effective_download_dir();
        let current_ffmpeg_path = settings.ffmpeg_path.clone();
        let ffmpeg_path_changed = self.last_ffmpeg_path != current_ffmpeg_path;
        let resolved_ffmpeg_available =
            ffmpeg_path_changed.then(|| settings.resolved_ffmpeg().is_some());
        sync_default_cookies_input(
            &self.cookies_file_input,
            &mut self.last_default_cookies,
            current_default,
            window,
            cx,
        );
        let dir_changed = self.last_download_dir != current_download_dir;
        if let Some(available) = resolved_ffmpeg_available {
            self.last_ffmpeg_path = current_ffmpeg_path;
            self.ffmpeg_available = available;
        }
        if dir_changed || ffmpeg_path_changed {
            self.last_download_dir = current_download_dir;
            self.sync_default_output_name(window, cx);
        }

        let content = v_flex()
            .id("save-view-scroll")
            .size_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p_6()
            .gap_5()
            .child(page_header(
                "Save Streams",
                "Load .m3u, .m3u8, or .mpd playlists, pick streams to download, and supply decryption keys when needed.",
                None,
                cx,
            ))
            .child(self.render_source_card(window, cx))
            .child(self.render_streams_section(cx))
            .when_some(self.render_decryption_section(window, cx), |el, card| {
                el.child(card)
            })
            .when_some(self.render_output_section(cx), |el, card| el.child(card));

        v_flex().size_full().flex_1().min_h_0().child(content)
    }
}

/// Keep a per-view cookies file `InputState` aligned with global default cookies
/// whenever Settings changes, while respecting manual per-view overrides.
fn sync_default_cookies_input(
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
