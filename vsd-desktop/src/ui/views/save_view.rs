use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::Arc,
};

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        collapsible::Collapsible,
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState, TextareaState},
        notification::Notification,
        scroll::ScrollableElement as _,
        switch::Switch,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, rems,
};

use crate::{
    logic::{
        downloader::{
            DownloadJobRequest, DownloadManager, LoadedPlaylist, ParsePlaylistRequest,
            parse_and_inspect_playlist,
        },
        drm::{
            DrmSystem, EncryptionSummary, StreamEncryptionInfo, can_start_decrypted_download,
            parse_keys_str, summarize_selected_encryption,
        },
        format_select::{
            StreamSummary, format_duration_hms, select_default_streams, summarize_stream,
        },
        muxer::{
            MuxPlan, compute_selection_hash, default_container_ext, evaluate_mux_plan,
            validate_custom_output_filename,
        },
        settings::{format_headers_lines, merge_headers, parse_headers_lines},
    },
    ui::{
        SettingsGlobal,
        motion::card_enter,
        views::{
            DownloadQueuedEvent, SaveToLicenseEvent, field_label, input_paste_button, page_header,
            paste_clipboard_into_input, sync_default_cookies_input,
        },
    },
};
use vsd::{
    playlist::{KeyMethod, MediaPlaylist, MediaType},
    reqwest::Url,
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
        let output_input = cx.new(|cx| InputState::new(window, cx).placeholder("Output filename"));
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
        let query_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("key=value&token=abc123")
                .default_value(settings.defaults.query.clone().unwrap_or_default())
        });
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
        let sub_headers = cx.subscribe_in(&headers_input, window, |_this, _, event: &InputEvent, _window, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let sub_keys = cx.subscribe_in(&manual_keys_input, window, |_this, _, event: &InputEvent, _window, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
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
            merge: settings.defaults.merge,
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
            let count = raw
                .lines()
                .filter(|l| {
                    let t = l.trim();
                    !t.is_empty() && !t.starts_with('#')
                })
                .count();
            if count > 0 { Some((raw, count)) } else { None }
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
                    Some(MuxPlan::NoMux { .. }) => {
                        let folder = download_dir.join(compute_selection_hash(&selected));
                        std::path::absolute(&folder)
                            .unwrap_or(folder)
                            .display()
                            .to_string()
                    }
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

    fn paste_url_from_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if paste_clipboard_into_input(&self.url_input, window, cx) {
            self.load_error = None;
            cx.notify();
        }
    }

    fn browse_playlist_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select Playlist (.m3u8 / .mpd)".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.url_input.update(cx, |s, cx| {
                    s.set_value(path.display().to_string(), window, cx)
                });
                this.load_playlist(window, cx);
            });
        })
        .detach();
    }

    fn browse_cookies_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            let _ = this.update_in(cx, |this, window, cx| {
                this.cookies_file_input.update(cx, |s, cx| {
                    s.set_value(path.display().to_string(), window, cx)
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn load_playlist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading_playlist {
            return;
        }
        let input = self.url_input.read(cx).value().trim().to_string();
        if input.is_empty() {
            self.load_error =
                Some("Enter a playlist URL or local .m3u8/.mpd path first.".to_string());
            cx.notify();
            return;
        }

        let Ok(headers) = parse_headers_lines(&self.headers_input.read(cx).value()) else {
            self.options_open = true;
            self.headers_input.focus_handle(cx).focus(window, cx);
            cx.notify();
            return;
        };
        let proxy = match super::validated_global_proxy(cx) {
            Ok(p) => p,
            Err(e) => {
                self.load_error = Some(e);
                cx.notify();
                return;
            }
        };

        let base_url_raw = self.base_url_input.read(cx).value().trim().to_string();
        let base_url = if base_url_raw.is_empty() {
            None
        } else {
            if let Err(e) = Url::parse(&base_url_raw) {
                self.load_error = Some(format!("Invalid Base URL: {e}"));
                cx.notify();
                return;
            }
            Some(base_url_raw)
        };

        let query = Self::optional_non_empty(&self.query_input.read(cx).value());
        let (cookies_file, cookies_netscape) = self.collect_cookies(cx);
        let (threads, retries) = Self::global_threads_retries(cx);
        let clip = Self::optional_non_empty(&self.clip_input.read(cx).value());

        let req = ParsePlaylistRequest {
            input: input.clone(),
            base_url,
            headers,
            cookies_netscape,
            cookies_file,
            proxy,
            query,
            clip,
            retries,
            threads,
        };

        self.loading_playlist = true;
        self.load_error = None;
        cx.notify();

        let runtime = self.download_manager.runtime().clone();
        let (tx, rx) = async_channel::bounded::<Result<LoadedPlaylist, String>>(1);
        runtime.spawn(async move {
            let res = parse_and_inspect_playlist(req).await;
            let _ = tx.send(res).await;
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(res) = rx.recv().await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.loading_playlist = false;
                match res {
                    Ok(loaded) => {
                        this.loaded_source_input = input;
                        this.stream_summaries = loaded
                            .master
                            .streams
                            .iter()
                            .enumerate()
                            .map(|(i, s)| summarize_stream(i, s))
                            .collect();
                        let picked: BTreeSet<usize> =
                            select_default_streams(&loaded.master.streams)
                                .into_iter()
                                .collect();
                        this.default_selected_indices = picked.clone();
                        this.selected_indices = picked;
                        let settings = &cx.global::<SettingsGlobal>().0;
                        this.merge = settings.defaults.merge;
                        this.last_ffmpeg_path = settings.ffmpeg_path.clone();
                        this.ffmpeg_available = settings.resolved_ffmpeg().is_some();
                        this.output_user_edited = false;
                        this.stashed_output_name = None;
                        this.loaded = Some(loaded);
                        this.sync_default_output_name(window, cx);
                    }
                    Err(e) => {
                        this.load_error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_stream_selected(
        &mut self,
        index: usize,
        selected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if selected {
            self.selected_indices.insert(index);
        } else {
            self.selected_indices.remove(&index);
        }
        self.sync_default_output_name(window, cx);
        cx.notify();
    }

    fn toggle_stream(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_indices.remove(&index) {
            self.selected_indices.insert(index);
        }
        self.sync_default_output_name(window, cx);
        cx.notify();
    }

    fn select_all_streams(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.stream_summaries.len();
        self.selected_indices = (0..count).collect();
        self.sync_default_output_name(window, cx);
        cx.notify();
    }

    fn clear_selected_streams(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_indices.clear();
        self.sync_default_output_name(window, cx);
        cx.notify();
    }

    fn reset_selected_streams(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_indices = self.default_selected_indices.clone();
        self.sync_default_output_name(window, cx);
        cx.notify();
    }

    fn start_download_clicked(
        &mut self,
        decrypt: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loaded.is_none() || self.selected_indices.is_empty() {
            window.push_notification(
                Notification::warning("Load a playlist and select at least one stream first."),
                cx,
            );
            return;
        }

        let parsed_keys = if decrypt {
            let manual_keys_raw = self.manual_keys_input.read(cx).value().trim().to_string();
            let parsed_res = if manual_keys_raw.is_empty() {
                Ok(HashMap::new())
            } else {
                parse_keys_str(&manual_keys_raw)
            };
            if let Err(e) = &parsed_res {
                window.push_notification(Notification::error(e.clone()), cx);
                return;
            }

            let enc = self.encryption_summary();
            if !can_start_decrypted_download(&enc, Some(&parsed_res)) {
                if let Some(unsupported) = enc.has_unsupported {
                    window.push_notification(
                        Notification::warning(format!(
                            "Unsupported encryption ({unsupported}) detected on selected streams. Use 'Download Encrypted' to save raw segments."
                        )),
                        cx,
                    );
                    return;
                }
                window.push_notification(
                    Notification::warning(
                        "Enter all required decryption keys (KID:KEY) first, or use 'Download Encrypted'.",
                    ),
                    cx,
                );
                self.manual_keys_input.focus_handle(cx).focus(window, cx);
                return;
            }
            let Ok(keys) = parsed_res else {
                return;
            };
            keys
        } else {
            HashMap::new()
        };

        if decrypt && matches!(self.current_mux_plan(cx), Some(MuxPlan::Mux { .. })) {
            let user_out = self.output_input.read(cx).value().to_string();
            if let Err(e) = validate_custom_output_filename(&user_out) {
                window.push_notification(Notification::error(e), cx);
                self.output_input.focus_handle(cx).focus(window, cx);
                return;
            }
        }

        self.launch_download_job(parsed_keys, decrypt, self.merge, window, cx);
    }

    fn launch_download_job(
        &mut self,
        keys: HashMap<String, String>,
        decrypt: bool,
        merge: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loaded.is_none() {
            return;
        }
        let selected_streams = self.selected_streams();
        if selected_streams.is_empty() {
            return;
        }

        let Ok(headers) = parse_headers_lines(&self.headers_input.read(cx).value()) else {
            self.options_open = true;
            self.headers_input.focus_handle(cx).focus(window, cx);
            cx.notify();
            return;
        };
        let proxy = match super::validated_global_proxy(cx) {
            Ok(p) => p,
            Err(e) => {
                window.push_notification(Notification::error(e), cx);
                return;
            }
        };

        let settings = cx.global::<SettingsGlobal>().0.clone();
        let ffmpeg_path = settings.resolved_ffmpeg();
        let ffmpeg_available = ffmpeg_path.is_some();
        self.last_ffmpeg_path = settings.ffmpeg_path.clone();
        self.ffmpeg_available = ffmpeg_available;
        let effective_merge = merge && ffmpeg_available;
        let download_dir = settings.effective_download_dir();
        let output_filename = if effective_merge {
            self.output_input.read(cx).value().trim().to_string()
        } else {
            String::new()
        };
        let mux_plan = evaluate_mux_plan(
            &selected_streams,
            decrypt,
            effective_merge,
            &download_dir,
            &output_filename,
        );

        if let Some(conflict) = self.download_manager.check_download_conflict(
            &selected_streams,
            &mux_plan,
            &download_dir,
        ) {
            window.push_notification(Notification::warning(conflict), cx);
            return;
        }

        let selection_hash = compute_selection_hash(&selected_streams);
        let (threads, retries) = (settings.threads.clamp(1, 16), settings.retries.clamp(1, 20));
        let subs_codec = "copy".to_string();
        let base_url = Self::optional_non_empty(&self.base_url_input.read(cx).value());
        let query = Self::optional_non_empty(&self.query_input.read(cx).value());
        let clip = Self::optional_non_empty(&self.clip_input.read(cx).value());
        let (cookies_file, cookies_netscape) = self.collect_cookies(cx);
        let title = mux_plan
            .output_path()
            .and_then(|p| p.file_name().map(|f| f.to_string_lossy().to_string()))
            .unwrap_or_else(|| format!("Unmuxed ({selection_hash})"));

        let req = DownloadJobRequest {
            source_url: self.loaded_source_input.clone(),
            base_url,
            selected_streams,
            headers,
            cookies_netscape,
            cookies_file,
            proxy,
            query,
            clip,
            keys,
            decrypt,
            merge: effective_merge,
            retries,
            threads,
            subs_codec,
            download_dir,
            output_filename,
            ffmpeg_path,
        };

        match self.download_manager.start_job(req) {
            Ok(_) => {
                window.push_notification(
                    Notification::success(format!("Started download: {title}")),
                    cx,
                );
                cx.emit(DownloadQueuedEvent);
            }
            Err(e) => {
                window.push_notification(Notification::error(e), cx);
            }
        }
    }

    fn render_source_card(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let has_capture_cookies = self.attached_cookies_netscape.is_some();
        let has_capture_headers = self.attached_headers_count > 0;
        let attached_badge = (has_capture_cookies || has_capture_headers).then(|| {
            h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .when(has_capture_headers, |el| {
                    el.child(Tag::primary().small().child(format!(
                        "{} header(s) attached from Capture",
                        self.attached_headers_count
                    )))
                })
                .when_some(self.attached_cookies_netscape.as_ref(), |el, (_, count)| {
                    el.child(
                        Tag::primary()
                            .small()
                            .child(format!("{count} browser cookie(s) attached from Capture")),
                    )
                })
                .child(
                    Button::new("clear-attached-capture")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(LucideIcon::Trash))
                        .accessibility_label("Clear attached capture headers and cookies")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.attached_headers_count = 0;
                            this.attached_cookies_netscape = None;
                            let default_headers = format_headers_lines(
                                &cx.global::<SettingsGlobal>().0.defaults.headers,
                            );
                            this.headers_input
                                .update(cx, |s, cx| s.set_value(default_headers, window, cx));
                            cx.notify();
                        })),
                )
        });

        let headers_error = parse_headers_lines(&self.headers_input.read(cx).value()).err();
        let paste_btn = input_paste_button(
            "paste-save-url-btn",
            false,
            cx.listener(|this, _, window, cx| {
                this.paste_url_from_clipboard(window, cx);
            }),
        );

        let chev = if self.options_open {
            LucideIcon::ChevronDown
        } else {
            LucideIcon::ChevronRight
        };

        let options_toggle = h_flex()
            .id("save-options-toggle")
            .w_full()
            .justify_between()
            .items_center()
            .pt_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.options_open = !this.options_open;
                cx.notify();
            }))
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
                            .child("Extra Options"),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(if self.options_open { "Hide" } else { "Show" }),
            );

        let options_fields = v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .pt_3()
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(field_label("Base URL", cx))
                            .child(Input::new(&self.base_url_input).cleanable(true).small()),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(field_label("Clip Range", cx))
                            .child(Input::new(&self.clip_input).cleanable(true).small()),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(field_label("Query Parameters", cx))
                            .child(Input::new(&self.query_input).cleanable(true).small()),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(field_label("Cookies File", cx))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            Input::new(&self.cookies_file_input)
                                                .cleanable(true)
                                                .small(),
                                        ),
                                    )
                                    .child(
                                        Button::new("save-browse-cookies")
                                            .outline()
                                            .small()
                                            .label("Browse\u{2026}")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.browse_cookies_file(window, cx);
                                            })),
                                    ),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .child(field_label("HTTP Headers", cx))
                    .child(super::headers_textarea(&self.headers_input, false, window, cx))
                    .when_some(headers_error.clone(), |el, err| {
                        el.child(
                            div().pt_1p5().child(
                                Alert::error("save-headers-error", err)
                                    .with_size(gpui_kit::component::Size::Small),
                            ),
                        )
                    }),
            );

        let options_section = Collapsible::new()
            .open(self.options_open)
            .motion_id("save-options-collapsible")
            .child(options_toggle)
            .content(options_fields);

        GroupBox::new()
            .fill()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.url_input).suffix(paste_btn)),
                            )
                            .child(
                                Button::new("browse-playlist")
                                    .outline()
                                    .icon(Icon::new(LucideIcon::FolderOpen))
                                    .label("Browse\u{2026}")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse_playlist_file(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("load-playlist")
                                    .primary()
                                    .icon(Icon::new(LucideIcon::Search))
                                    .label(if self.loading_playlist {
                                        "Loading Streams"
                                    } else {
                                        "Load Streams"
                                    })
                                    .loading(self.loading_playlist)
                                    .disabled(self.loading_playlist || headers_error.is_some())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.load_playlist(window, cx);
                                    })),
                            ),
                    )
                    .when_some(attached_badge, |this, badge| this.child(badge))
                    .when_some(self.load_error.as_ref(), |this, err| {
                        this.child(
                            Alert::error("save-load-error", err.clone())
                                .with_size(gpui_kit::component::Size::Small),
                        )
                    })
                    .child(options_section),
            )
            .into_any_element()
    }

    fn render_streams_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(loaded) = &self.loaded else {
            return div().into_any_element();
        };

        let selected_count = self.selected_indices.len();
        let total_count = loaded.master.streams.len();
        let is_default_selection = self.selected_indices == self.default_selected_indices;

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .flex_wrap()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child("Available Streams"),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{selected_count} of {total_count} selected")),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("fmt-select-all")
                                    .ghost()
                                    .xsmall()
                                    .label("All")
                                    .disabled(total_count == 0 || selected_count == total_count)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.select_all_streams(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("fmt-select-none")
                                    .ghost()
                                    .xsmall()
                                    .label("None")
                                    .disabled(selected_count == 0)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.clear_selected_streams(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("fmt-select-reset")
                                    .ghost()
                                    .xsmall()
                                    .label("Reset")
                                    .disabled(total_count == 0 || is_default_selection)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.reset_selected_streams(window, cx);
                                    })),
                            ),
                    ),
            );

        let groups = [
            (MediaType::Video, "Video"),
            (MediaType::Audio, "Audio"),
            (MediaType::Subtitles, "Subtitles"),
            (MediaType::Undefined, "Other"),
        ];

        let mut group_blocks = Vec::new();
        for (media_type, label) in groups {
            let matching: Vec<&StreamSummary> = self
                .stream_summaries
                .iter()
                .filter(|s| s.media_type == media_type)
                .collect();
            if matching.is_empty() {
                continue;
            }

            let count = matching.len();
            let rows: Vec<AnyElement> = matching
                .into_iter()
                .map(|summary| {
                    let enc_info = loaded.encryption_infos.get(summary.index);
                    self.render_stream_row(summary, enc_info, cx)
                })
                .collect();

            group_blocks.push(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1p5()
                    .child(field_label(format!("{label} ({count})"), cx))
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().background)
                            .child(self.render_stream_group_header(&media_type, cx))
                            .children(rows),
                    )
                    .into_any_element(),
            );
        }

        let content = GroupBox::new().fill().child(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .child(header)
                .when(group_blocks.is_empty(), |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("No streams found in playlist."),
                    )
                })
                .children(group_blocks),
        );

        card_enter(content, "save-streams-card", cx)
    }

    const STREAM_COL_PRIMARY_W: f32 = 92.0;
    const STREAM_COL_BANDWIDTH_W: f32 = 88.0;
    const STREAM_COL_CODEC_W: f32 = 124.0;
    const STREAM_COL_RATE_W: f32 = 72.0;
    const STREAM_COL_DURATION_W: f32 = 120.0;

    fn render_stream_group_header(
        &self,
        media_type: &MediaType,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cells: Vec<AnyElement> = match media_type {
            MediaType::Video => vec![
                Self::stream_header_cell("Resolution", Some(Self::STREAM_COL_PRIMARY_W), false, cx),
                Self::stream_header_cell(
                    "Bandwidth",
                    Some(Self::STREAM_COL_BANDWIDTH_W),
                    false,
                    cx,
                ),
                Self::stream_header_cell("Codec", Some(Self::STREAM_COL_CODEC_W), false, cx),
                Self::stream_header_cell("FPS", Some(Self::STREAM_COL_RATE_W), false, cx),
                Self::stream_header_cell("Default KID", None, false, cx),
                Self::stream_header_cell("Duration", Some(Self::STREAM_COL_DURATION_W), true, cx),
            ],
            MediaType::Audio => vec![
                Self::stream_header_cell("Language", Some(Self::STREAM_COL_PRIMARY_W), false, cx),
                Self::stream_header_cell(
                    "Bandwidth",
                    Some(Self::STREAM_COL_BANDWIDTH_W),
                    false,
                    cx,
                ),
                Self::stream_header_cell("Codec", Some(Self::STREAM_COL_CODEC_W), false, cx),
                Self::stream_header_cell("Channels", Some(Self::STREAM_COL_RATE_W), false, cx),
                Self::stream_header_cell("Default KID", None, false, cx),
                Self::stream_header_cell("Duration", Some(Self::STREAM_COL_DURATION_W), true, cx),
            ],
            MediaType::Subtitles => vec![
                Self::stream_header_cell("Language", Some(Self::STREAM_COL_PRIMARY_W), false, cx),
                Self::stream_header_cell("Codec", None, false, cx),
                Self::stream_header_cell("Duration", Some(Self::STREAM_COL_DURATION_W), true, cx),
            ],
            MediaType::Undefined => vec![
                Self::stream_header_cell("Stream", None, false, cx),
                Self::stream_header_cell("Duration", Some(Self::STREAM_COL_DURATION_W), true, cx),
            ],
        };

        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .bg(cx.theme().group_box.opacity(0.6))
            .child(
                div()
                    .pl_3()
                    .py_1p5()
                    .flex_shrink_0()
                    .child(div().w(rems(1.)).h(rems(1.))),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .pl_2()
                    .pr_3()
                    .py_1p5()
                    .children(cells),
            )
            .into_any_element()
    }

    fn stream_header_cell(
        label: &'static str,
        width: Option<f32>,
        align_end: bool,
        cx: &App,
    ) -> AnyElement {
        let base = if let Some(w) = width {
            div().w(px(w)).flex_shrink_0()
        } else {
            div().flex_1().min_w_0()
        };
        let inner = h_flex()
            .w_full()
            .when(align_end, |el| el.justify_end())
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(cx.theme().muted_foreground)
                    .child(label),
            );
        base.child(inner).into_any_element()
    }

    fn stream_stat_cell(
        value: String,
        width: Option<f32>,
        is_primary: bool,
        is_mono: bool,
        cx: &App,
    ) -> AnyElement {
        let is_missing = value.is_empty() || value == "-";
        let display = if value.is_empty() {
            "-".to_owned()
        } else {
            value
        };
        let base = if let Some(w) = width {
            div().w(px(w)).flex_shrink_0()
        } else {
            div().flex_1().min_w_0()
        };
        let mut text = div()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(display);
        text = if is_primary {
            text.text_sm().font_medium().text_color(if is_missing {
                cx.theme().muted_foreground
            } else {
                cx.theme().foreground
            })
        } else {
            text.text_xs().text_color(if is_missing {
                cx.theme().muted_foreground
            } else {
                cx.theme().foreground.opacity(0.85)
            })
        };
        if is_mono && !is_missing {
            text = text.font_family(cx.theme().mono_font_family.clone());
        }
        base.child(text).into_any_element()
    }

    fn render_stream_row(
        &self,
        summary: &StreamSummary,
        enc_info: Option<&StreamEncryptionInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ix = summary.index;
        let checked = self.selected_indices.contains(&ix);
        let active_bg = cx.theme().list_active;
        let active_hover_bg = cx.theme().primary.alpha(0.20);
        let default_bg = cx.theme().background;
        let hover_bg = cx.theme().list_hover;

        let is_encrypted = enc_info.is_some_and(|e| !matches!(e.method, KeyMethod::None));
        let default_kid = enc_info
            .and_then(|e| e.default_kid.as_deref())
            .filter(|k| !k.is_empty())
            .unwrap_or("-")
            .to_owned();
        let has_default_kid = default_kid != "-";

        let duration_label = (!summary.live && summary.segment_count > 0)
            .then(|| format_duration_hms(summary.total_duration_secs));

        let trailing_cell = h_flex()
            .w(px(Self::STREAM_COL_DURATION_W))
            .flex_shrink_0()
            .items_center()
            .justify_end()
            .gap_2()
            .when(is_encrypted && !has_default_kid, |el| {
                el.child(Tag::secondary().small().child("Encrypted"))
            })
            .when(summary.live, |el| {
                el.child(Tag::danger().small().child("LIVE"))
            })
            .when_some(duration_label, |el, dur| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().foreground.opacity(0.85))
                        .child(dur),
                )
            })
            .into_any_element();

        let mut cells: Vec<AnyElement> = match summary.media_type {
            MediaType::Video => {
                let res = if summary.primary_label == "Video" {
                    "-".to_owned()
                } else {
                    summary.primary_label.clone()
                };
                vec![
                    Self::stream_stat_cell(res, Some(Self::STREAM_COL_PRIMARY_W), true, false, cx),
                    Self::stream_stat_cell(
                        summary.bandwidth_label.clone(),
                        Some(Self::STREAM_COL_BANDWIDTH_W),
                        false,
                        false,
                        cx,
                    ),
                    Self::stream_stat_cell(
                        summary.codecs_label.clone(),
                        Some(Self::STREAM_COL_CODEC_W),
                        false,
                        false,
                        cx,
                    ),
                    Self::stream_stat_cell(
                        summary.extra_label.clone(),
                        Some(Self::STREAM_COL_RATE_W),
                        false,
                        false,
                        cx,
                    ),
                    Self::stream_stat_cell(default_kid, None, false, true, cx),
                ]
            }
            MediaType::Audio => vec![
                Self::stream_stat_cell(
                    summary.primary_label.clone(),
                    Some(Self::STREAM_COL_PRIMARY_W),
                    true,
                    false,
                    cx,
                ),
                Self::stream_stat_cell(
                    summary.bandwidth_label.clone(),
                    Some(Self::STREAM_COL_BANDWIDTH_W),
                    false,
                    false,
                    cx,
                ),
                Self::stream_stat_cell(
                    summary.codecs_label.clone(),
                    Some(Self::STREAM_COL_CODEC_W),
                    false,
                    false,
                    cx,
                ),
                Self::stream_stat_cell(
                    summary.extra_label.clone(),
                    Some(Self::STREAM_COL_RATE_W),
                    false,
                    false,
                    cx,
                ),
                Self::stream_stat_cell(default_kid, None, false, true, cx),
            ],
            MediaType::Subtitles => vec![
                Self::stream_stat_cell(
                    summary.primary_label.clone(),
                    Some(Self::STREAM_COL_PRIMARY_W),
                    true,
                    false,
                    cx,
                ),
                Self::stream_stat_cell(summary.codecs_label.clone(), None, false, false, cx),
            ],
            MediaType::Undefined => vec![Self::stream_stat_cell(
                summary.primary_label.clone(),
                None,
                true,
                false,
                cx,
            )],
        };
        cells.push(trailing_cell);

        h_flex()
            .id(SharedString::from(format!(
                "stream-row-{}-{}",
                ix, summary.id
            )))
            .w_full()
            .min_w_0()
            .items_center()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(if checked { active_bg } else { default_bg })
            .hover(move |s| s.bg(if checked { active_hover_bg } else { hover_bg }))
            .child(
                div().pl_3().py_2().flex_shrink_0().cursor_pointer().child(
                    Checkbox::new(SharedString::from(format!(
                        "stream-cb-{}-{}",
                        ix, summary.id
                    )))
                    .checked(checked)
                    .on_change(cx.listener(
                        move |this, next_checked: &bool, window, cx| {
                            this.set_stream_selected(ix, *next_checked, window, cx);
                        },
                    )),
                ),
            )
            .child(
                h_flex()
                    .id(SharedString::from(format!(
                        "stream-body-{}-{}",
                        ix, summary.id
                    )))
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .pl_2()
                    .pr_3()
                    .py_2()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_stream(ix, window, cx);
                    }))
                    .children(cells),
            )
            .into_any_element()
    }

    fn preferred_pssh_box(
        boxes: &[(DrmSystem, String)],
        wv_ready: bool,
        pr_ready: bool,
    ) -> Option<(DrmSystem, String)> {
        if boxes.len() <= 1 {
            return boxes.first().cloned();
        }
        if pr_ready
            && !wv_ready
            && let Some(found) = boxes.iter().find(|(s, _)| *s == DrmSystem::PlayReady)
        {
            return Some(found.clone());
        }
        if wv_ready
            && !pr_ready
            && let Some(found) = boxes.iter().find(|(s, _)| *s == DrmSystem::Widevine)
        {
            return Some(found.clone());
        }
        boxes.first().cloned()
    }

    fn render_output_muxing_block(
        &self,
        selected: &[MediaPlaylist],
        mux_possible: bool,
        show_dl_encrypted_btn: bool,
        can_download: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let download_dir = cx.global::<SettingsGlobal>().0.effective_download_dir();
        let mux_plan = self.current_mux_plan(cx);
        let will_mux = matches!(mux_plan, Some(MuxPlan::Mux { .. }));
        let user_out = self.output_input.read(cx).value().to_string();
        let output_ext_error = if will_mux {
            validate_custom_output_filename(&user_out).err()
        } else {
            None
        };
        let conflict = if output_ext_error.is_none() {
            mux_plan.as_ref().and_then(|plan| {
                self.download_manager
                    .check_download_conflict(selected, plan, &download_dir)
            })
        } else {
            None
        };
        let headers_invalid = parse_headers_lines(&self.headers_input.read(cx).value()).is_err();
        let enc_blocked = show_dl_encrypted_btn
            && (headers_invalid
                || conflict.is_some()
                || self
                    .download_manager
                    .check_download_conflict(
                        selected,
                        &MuxPlan::NoMux {
                            reason: String::new(),
                        },
                        &download_dir,
                    )
                    .is_some());
        let can_start_download =
            !headers_invalid && can_download && output_ext_error.is_none() && conflict.is_none();

        let mode_tag: Option<AnyElement> = mux_plan.as_ref().map(|plan| {
            let label = match plan {
                MuxPlan::Mux { container_ext, .. } => container_ext.to_ascii_uppercase(),
                MuxPlan::NoMux { .. } => "Unmuxed".to_owned(),
            };
            Tag::secondary().small().child(label).into_any_element()
        });

        let mut filename_input = Input::new(&self.output_input)
            .cleanable(will_mux)
            .disabled(!will_mux);
        if will_mux && self.output_user_edited {
            filename_input = filename_input.suffix(
                Button::new("reset-output-hash")
                    .ghost()
                    .xsmall()
                    .tab_stop(false)
                    .icon(Icon::new(LucideIcon::RotateCcw))
                    .accessibility_label("Reset output filename")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.output_user_edited = false;
                        this.stashed_output_name = None;
                        this.sync_default_output_name(window, cx);
                        cx.notify();
                    })),
            );
        }

        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                                    .child("Output"),
                            )
                            .when_some(mode_tag, |el, tag| el.child(tag)),
                    )
                    .child(
                        div().flex_shrink_0().child(
                            Switch::new("opt-merge")
                                .checked(self.merge && mux_possible)
                                .disabled(!mux_possible)
                                .accessibility_label("Mux streams")
                                .on_change(cx.listener(|this, checked: &bool, window, cx| {
                                    this.merge = *checked;
                                    this.sync_default_output_name(window, cx);
                                    cx.notify();
                                })),
                        ),
                    ),
            )
            .child(div().w_full().min_w_0().child(filename_input))
            .when_some(output_ext_error, |el, err| {
                el.child(
                    Alert::error("output-ext-error", err)
                        .with_size(gpui_kit::component::Size::Small),
                )
            })
            .when(!self.ffmpeg_available, |el| {
                el.child(
                    Alert::warning(
                        "output-ffmpeg-warning",
                        "ffmpeg is unavailable. Install ffmpeg or set its path in Settings to enable muxing.",
                    )
                    .with_size(gpui_kit::component::Size::Small),
                )
            })
            .when_some(conflict, |el, conflict| {
                el.child(
                    Alert::warning("output-conflict-alert", conflict)
                        .with_size(gpui_kit::component::Size::Small),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_end()
                    .flex_wrap()
                    .gap_2()
                    .when(show_dl_encrypted_btn, |el| {
                        el.child(
                            Button::new("dl-encrypted")
                                .outline()
                                .icon(Icon::new(LucideIcon::Lock))
                                .label("Download Encrypted")
                                .disabled(enc_blocked)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.start_download_clicked(false, window, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("start-download-btn")
                            .primary()
                            .icon(Icon::new(LucideIcon::Download))
                            .label("Start Download")
                            .disabled(!can_start_download)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_download_clicked(true, window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn manual_keys_status(&self, cx: &App) -> Option<Result<HashMap<String, String>, String>> {
        let manual_raw = self.manual_keys_input.read(cx).value().to_string();
        if manual_raw.trim().is_empty() {
            None
        } else {
            Some(parse_keys_str(&manual_raw))
        }
    }

    fn render_decryption_section(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.loaded.as_ref()?;
        let enc = self.encryption_summary();
        if !enc.any_encrypted {
            return None;
        }

        let settings = &cx.global::<SettingsGlobal>().0;
        let wv_ready = settings
            .widevine_url
            .as_deref()
            .is_some_and(|u| !u.trim().is_empty())
            && settings
                .widevine_device
                .as_ref()
                .is_some_and(|p| !p.as_os_str().is_empty());
        let pr_ready = settings
            .playready_url
            .as_deref()
            .is_some_and(|u| !u.trim().is_empty())
            && settings
                .playready_device
                .as_ref()
                .is_some_and(|p| !p.as_os_str().is_empty());

        let manual_status = self.manual_keys_status(cx);
        let manual_error = manual_status
            .as_ref()
            .and_then(|r| r.as_ref().err().cloned());
        let ready_key_map = manual_status.as_ref().and_then(|r| r.as_ref().ok());

        let kid_rows: Vec<AnyElement> = enc
            .required_kids
            .iter()
            .enumerate()
            .map(|(row_idx, k)| {
                let sys_labels: Vec<&str> = k.systems.iter().map(|s| s.label()).collect();
                let key_ready = ready_key_map.is_some_and(|m| m.contains_key(&k.kid));
                let copy_kid = k.kid.clone();
                let preferred_pssh = Self::preferred_pssh_box(&k.pssh_boxes, wv_ready, pr_ready);

                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .when(row_idx > 0, |el| {
                        el.border_t_1().border_color(cx.theme().border)
                    })
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .when(!sys_labels.is_empty(), |el| {
                                let label = sys_labels.join(" + ");
                                el.child(div().flex_shrink_0().child(if key_ready {
                                    Tag::primary().small().child(label)
                                } else {
                                    Tag::secondary().small().child(label)
                                }))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_sm()
                                    .text_color(cx.theme().foreground)
                                    .child(k.kid.clone()),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .when_some(preferred_pssh, |el, (sys, b64)| {
                                el.child(
                                    Button::new(SharedString::from(format!("req-kid-{}", k.kid)))
                                        .ghost()
                                        .small()
                                        .icon(Icon::new(LucideIcon::KeyRound))
                                        .accessibility_label(format!(
                                            "Request {} keys in License page",
                                            sys.label()
                                        ))
                                        .on_click(cx.listener(move |_this, _, _window, cx| {
                                            cx.emit(SaveToLicenseEvent {
                                                pssh_base64: b64.clone(),
                                                system: sys,
                                            });
                                        })),
                                )
                            })
                            .child(
                                Button::new(SharedString::from(format!("copy-req-kid-{}", k.kid)))
                                    .ghost()
                                    .small()
                                    .icon(Icon::new(LucideIcon::Copy))
                                    .accessibility_label("Copy KID")
                                    .on_click(move |_, window, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copy_kid.clone(),
                                        ));
                                        window.push_notification(
                                            Notification::info("Copied KID to clipboard."),
                                            cx,
                                        );
                                    }),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        let show_manual_keys = enc.has_unsupported.is_none()
            && (enc.has_cenc || !enc.required_kids.is_empty() || manual_status.is_some());
        let kid_count = kid_rows.len();
        let manual_key_count = ready_key_map.map_or(0, |m| m.len());

        let box_el = GroupBox::new().fill().child(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("Decryption"),
                )
                .when_some(enc.has_unsupported.as_ref(), |el, unsupported| {
                    el.child(
                        Alert::warning(
                            "encrypted-unsupported-alert",
                            format!(
                                "Unsupported encryption ({unsupported}). Use 'Download Encrypted' to save raw segments."
                            ),
                        )
                        .with_size(gpui_kit::component::Size::Small),
                    )
                })
                .when(
                    enc.has_hls_aes && !enc.has_cenc && enc.has_unsupported.is_none(),
                    |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("HLS encryption will be decrypted automatically during download."),
                        )
                    },
                )
                .when(!kid_rows.is_empty(), |el| {
                    el.child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1p5()
                            .child(field_label(format!("Required Key IDs ({kid_count})"), cx))
                            .child(
                                v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .rounded(cx.theme().radius)
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .bg(cx.theme().background)
                                    .children(kid_rows),
                            ),
                    )
                })
                .when(!enc.probe_errors.is_empty(), |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("Note: {}", enc.probe_errors.join("; "))),
                    )
                })
                .when(show_manual_keys, |el| {
                    el.child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1()
                            .child(field_label(
                                format!("Decryption Keys ({manual_key_count})"),
                                cx,
                            ))
                            .child(super::multiline_textarea(
                                &self.manual_keys_input,
                                false,
                                window,
                                cx,
                            ))
                            .when_some(manual_error, |el, err| {
                                el.child(
                                    div().pt_1p5().child(
                                        Alert::error("manual-keys-error", err)
                                            .with_size(gpui_kit::component::Size::Small),
                                    ),
                                )
                            }),
                    )
                }),
        );

        Some(card_enter(box_el, "save-decryption-card", cx))
    }

    fn render_output_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.loaded.as_ref()?;

        let selected = self.selected_streams();
        let mux_possible = self.ffmpeg_available && default_container_ext(&selected).is_ok();
        let enc = self.encryption_summary();
        let show_dl_encrypted_btn = enc.any_encrypted && !selected.is_empty();
        let manual_status = self.manual_keys_status(cx);
        let can_download =
            !selected.is_empty() && can_start_decrypted_download(&enc, manual_status.as_ref());

        let output_block = self.render_output_muxing_block(
            &selected,
            mux_possible,
            show_dl_encrypted_btn,
            can_download,
            cx,
        );

        let box_el = GroupBox::new().fill().child(output_block);
        Some(card_enter(box_el, "save-output-card", cx))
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
