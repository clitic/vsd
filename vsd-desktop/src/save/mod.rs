mod actions;
mod decryption;
mod output;
mod playlist;
mod source;
mod streams;

pub use playlist::format_stream_label;

use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::Arc,
};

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
    drm::{EncryptionSummary, parse_keys_str, summarize_selected_encryption},
    i18n::{self, Language, lang},
    muxer::{
        MuxPlan, compute_selection_hash, default_container_ext, evaluate_mux_plan,
        format_download_target, validate_custom_output_filename,
    },
    settings::{SettingsGlobal, format_headers_lines, merge_headers, parse_headers_lines},
    util::{non_empty_string, opt_path_string},
    widgets::page_header,
};

#[derive(Default)]
struct OutputState {
    mux_possible: bool,
    mux_plan: Option<MuxPlan>,
    ext_error: Option<String>,
    decrypt_conflict: Option<String>,
    encrypted_conflict: Option<String>,
}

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
    headers_error: Option<String>,
    cookies_file_input: Entity<InputState>,
    last_default_cookies: Option<PathBuf>,
    last_download_dir: PathBuf,
    last_ffmpeg_path: Option<PathBuf>,
    last_lang: Language,
    ffmpeg_available: bool,
    query_input: Entity<InputState>,
    clip_input: Entity<InputState>,
    merge: bool,

    // Captured headers & browser cookies attached via Capture -> Download
    attached_headers_count: usize,
    attached_cookies_netscape: Option<(String, usize)>,

    // Manual DRM keys input and cached parse state
    manual_keys_input: Entity<TextareaState>,
    manual_keys_result: Option<Result<HashMap<String, String>, String>>,

    // Loaded playlist & cached derived stream/output state
    loading_playlist: bool,
    load_error: Option<String>,
    loaded: Option<LoadedPlaylist>,
    loaded_source_input: String,
    stream_summaries: Vec<StreamSummary>,
    selected_indices: BTreeSet<usize>,
    default_selected_indices: BTreeSet<usize>,
    encryption_summary: EncryptionSummary,
    output_state: OutputState,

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
        let settings = &cx.global::<SettingsGlobal>().0;
        let initial_ffmpeg_path = settings.ffmpeg_path.clone();
        let initial_ffmpeg_available = settings.resolved_ffmpeg().is_some();
        let initial_download_dir = settings.effective_download_dir();
        let initial_cookies = settings.cookies_path.clone();
        let default_headers = format_headers_lines(&settings.headers);
        let headers_error = parse_headers_lines(&default_headers).err();
        let l = settings.language;

        let url_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n::save_url_placeholder(l)));
        let base_url_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(i18n::save_base_url_placeholder(l)));
        let output_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(i18n::save_output_placeholder_default(l))
        });
        let headers_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder(i18n::headers_placeholder(l))
                .default_value(default_headers)
        });
        let cookies_file_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(i18n::cookies_path_placeholder(l))
                .default_value(opt_path_string(initial_cookies.as_deref()))
        });
        let query_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n::save_query_placeholder(l)));
        let clip_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n::save_clip_placeholder(l)));
        let manual_keys_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder(i18n::save_manual_keys_placeholder(l))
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
                    this.refresh_output_state(cx);
                    cx.notify();
                }
            },
        );
        let sub_headers = cx.subscribe_in(
            &headers_input,
            window,
            |this, input, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.headers_error = parse_headers_lines(&input.read(cx).value()).err();
                    cx.notify();
                }
            },
        );
        let sub_keys = cx.subscribe_in(
            &manual_keys_input,
            window,
            |this, input, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    let raw = input.read(cx).value().to_string();
                    this.manual_keys_result = if raw.trim().is_empty() {
                        None
                    } else {
                        Some(parse_keys_str(&raw))
                    };
                    cx.notify();
                }
            },
        );
        let sub_settings = cx.observe_global_in::<SettingsGlobal>(window, |this, window, cx| {
            let settings = &cx.global::<SettingsGlobal>().0;
            let current_default = settings.cookies_path.clone();
            let current_download_dir = settings.effective_download_dir();
            let current_ffmpeg_path = settings.ffmpeg_path.clone();
            let current_lang = settings.language;
            let ffmpeg_path_changed = this.last_ffmpeg_path != current_ffmpeg_path;
            let lang_changed = this.last_lang != current_lang;
            let resolved_ffmpeg_available =
                ffmpeg_path_changed.then(|| settings.resolved_ffmpeg().is_some());

            sync_default_cookies_input(
                &this.cookies_file_input,
                &mut this.last_default_cookies,
                current_default,
                window,
                cx,
            );

            let dir_changed = this.last_download_dir != current_download_dir;
            if let Some(available) = resolved_ffmpeg_available {
                this.last_ffmpeg_path = current_ffmpeg_path;
                this.ffmpeg_available = available;
            }
            if lang_changed {
                this.last_lang = current_lang;
                this.sync_placeholders(current_lang, window, cx);
            }
            if dir_changed || ffmpeg_path_changed || lang_changed {
                this.last_download_dir = current_download_dir;
                this.sync_default_output_name(window, cx);
            }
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
            headers_error,
            cookies_file_input,
            last_default_cookies: initial_cookies,
            last_download_dir: initial_download_dir,
            last_ffmpeg_path: initial_ffmpeg_path,
            last_lang: l,
            ffmpeg_available: initial_ffmpeg_available,
            query_input,
            clip_input,
            merge: true,
            attached_headers_count: 0,
            attached_cookies_netscape: None,
            manual_keys_input,
            manual_keys_result: None,
            loading_playlist: false,
            load_error: None,
            loaded: None,
            loaded_source_input: String::new(),
            stream_summaries: Vec::new(),
            selected_indices: BTreeSet::new(),
            default_selected_indices: BTreeSet::new(),
            encryption_summary: EncryptionSummary::default(),
            output_state: OutputState::default(),
            _subscriptions: vec![sub_url, sub_out, sub_headers, sub_keys, sub_settings],
        }
    }

    /// Re-check disk and active-job conflicts when job membership or statuses change.
    pub fn refresh_conflicts(&mut self, cx: &mut Context<Self>) {
        if self.loaded.is_none() {
            return;
        }
        self.refresh_output_state(cx);
        cx.notify();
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
        let default_headers = &cx.global::<SettingsGlobal>().0.headers;
        let merged_headers = merge_headers(default_headers, &headers);
        let formatted_headers = format_headers_lines(&merged_headers);
        self.headers_error = parse_headers_lines(&formatted_headers).err();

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

    fn refresh_selection_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.encryption_summary = if let Some(loaded) = &self.loaded {
            summarize_selected_encryption(
                &loaded.encryption_infos,
                self.selected_indices.iter().copied(),
            )
        } else {
            EncryptionSummary::default()
        };
        self.sync_default_output_name(window, cx);
    }

    fn sync_default_output_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loaded.is_none() {
            self.output_state = OutputState::default();
            return;
        }
        let selected = self.selected_stream_refs();
        let download_dir = cx.global::<SettingsGlobal>().0.effective_download_dir();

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
                } else {
                    self.stashed_output_name = None;
                    self.output_input.update(cx, |s, cx| {
                        s.set_placeholder(output_filename.clone(), window, cx);
                        s.set_value(output_filename, window, cx);
                    });
                    self.output_user_edited = false;
                }
            }
            other => {
                let placeholder = match &other {
                    Some(plan @ MuxPlan::NoMux) => format_download_target(
                        plan,
                        &download_dir.join(compute_selection_hash(&selected)),
                    ),
                    _ => i18n::save_select_stream_hint(lang(cx)).to_owned(),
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
        self.refresh_output_state(cx);
    }

    fn refresh_output_state(&mut self, cx: &App) {
        if self.loaded.is_none() {
            self.output_state = OutputState::default();
            return;
        }
        let selected = self.selected_stream_refs();
        if selected.is_empty() {
            self.output_state = OutputState::default();
            return;
        }
        let download_dir = cx.global::<SettingsGlobal>().0.effective_download_dir();
        let mux_possible = self.ffmpeg_available && default_container_ext(&selected).is_ok();
        let effective_merge = self.merge && self.ffmpeg_available;
        let user_out = if effective_merge {
            self.output_input.read(cx).value().to_string()
        } else {
            String::new()
        };
        let mux_plan =
            evaluate_mux_plan(&selected, true, effective_merge, &download_dir, &user_out);
        let will_mux = mux_plan.will_mux();
        let ext_error = if will_mux {
            validate_custom_output_filename(&user_out).err()
        } else {
            None
        };
        let decrypt_conflict = if ext_error.is_none() {
            self.download_manager
                .check_download_conflict(&selected, &mux_plan, &download_dir)
        } else {
            None
        };
        let encrypted_conflict = if will_mux {
            self.download_manager
                .check_download_conflict(&selected, &MuxPlan::NoMux, &download_dir)
        } else {
            decrypt_conflict.clone()
        };

        self.output_state = OutputState {
            mux_possible,
            mux_plan: Some(mux_plan),
            ext_error,
            decrypt_conflict,
            encrypted_conflict,
        };
    }

    fn sync_placeholders(&self, l: Language, window: &mut Window, cx: &mut App) {
        self.url_input.update(cx, |s, cx| {
            s.set_placeholder(i18n::save_url_placeholder(l), window, cx);
        });
        self.base_url_input.update(cx, |s, cx| {
            s.set_placeholder(i18n::save_base_url_placeholder(l), window, cx);
        });
        self.headers_input.update(cx, |s, cx| {
            s.set_placeholder(i18n::headers_placeholder(l), window, cx);
        });
        self.cookies_file_input.update(cx, |s, cx| {
            s.set_placeholder(i18n::cookies_path_placeholder(l), window, cx);
        });
        self.query_input.update(cx, |s, cx| {
            s.set_placeholder(i18n::save_query_placeholder(l), window, cx);
        });
        self.clip_input.update(cx, |s, cx| {
            s.set_placeholder(i18n::save_clip_placeholder(l), window, cx);
        });
        self.manual_keys_input.update(cx, |s, cx| {
            s.set_placeholder(i18n::save_manual_keys_placeholder(l), window, cx);
        });
        if self.loaded.is_none() {
            self.output_input.update(cx, |s, cx| {
                s.set_placeholder(i18n::save_output_placeholder_default(l), window, cx);
            });
        }
    }

    fn selected_stream_refs(&self) -> Vec<&MediaPlaylist> {
        let Some(loaded) = &self.loaded else {
            return Vec::new();
        };
        self.selected_indices
            .iter()
            .filter_map(|ix| loaded.master.streams.get(*ix))
            .collect()
    }

    fn collect_cookies(&self, cx: &App) -> (Option<PathBuf>, Option<String>) {
        let file = non_empty_string(&self.cookies_file_input.read(cx).value()).map(PathBuf::from);
        let netscape = self
            .attached_cookies_netscape
            .as_ref()
            .map(|(raw, _)| raw.clone())
            .filter(|s| !s.trim().is_empty());
        (file, netscape)
    }
}

impl Render for SaveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = lang(cx);
        let content = v_flex()
            .id("save-view-scroll")
            .size_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p_6()
            .gap_5()
            .child(page_header(
                i18n::save_page_title(l),
                i18n::save_page_subtitle(l),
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

    let prev_str = opt_path_string(last_default.as_deref());
    let next_str = opt_path_string(current_default.as_deref());
    let current_val = input.read(cx).value().trim().to_string();

    if (current_val == prev_str || current_val.is_empty()) && current_val != next_str {
        input.update(cx, |inp, cx| inp.set_value(next_str, window, cx));
    }
    *last_default = current_default;
}
