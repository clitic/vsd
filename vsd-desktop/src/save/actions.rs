use std::collections::{BTreeSet, HashMap};

use gpui_kit::{
    Context, Focusable as _, Window,
    component::{WindowExt as _, notification::Notification},
};
use vsd::{reqwest::Url, tokio::sync::oneshot};

use super::{
    SaveView,
    playlist::{
        ParsePlaylistRequest, parse_and_inspect_playlist, select_default_streams, summarize_stream,
    },
};
use crate::{
    app::DownloadQueuedEvent,
    downloads::DownloadJobRequest,
    drm::{can_start_decrypted_download, parse_keys_str},
    muxer::{
        MuxPlan, compute_selection_hash, evaluate_mux_plan, format_download_target,
        validate_custom_output_filename,
    },
    settings::{SettingsGlobal, parse_headers_lines},
    widgets::{paste_clipboard_into_input, validated_global_proxy},
};

impl SaveView {
    pub(super) fn paste_url_from_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if paste_clipboard_into_input(&self.url_input, window, cx) {
            self.load_error = None;
            cx.notify();
        }
    }

    pub(super) fn browse_playlist_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn browse_cookies_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn load_playlist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading_playlist {
            return;
        }
        let input = self.url_input.read(cx).value().trim().to_string();
        if input.is_empty() {
            self.load_error = Some("Enter a playlist URL or select a local file.".to_string());
            cx.notify();
            return;
        }

        let Ok(headers) = parse_headers_lines(&self.headers_input.read(cx).value()) else {
            self.options_open = true;
            self.headers_input.focus_handle(cx).focus(window, cx);
            cx.notify();
            return;
        };

        let proxy = match validated_global_proxy(cx) {
            Ok(p) => p,
            Err(e) => {
                self.load_error = Some(e);
                cx.notify();
                return;
            }
        };

        let base_url_raw = self.base_url_input.read(cx).value().trim().to_string();
        if !base_url_raw.is_empty()
            && let Err(e) = Url::parse(&base_url_raw)
        {
            self.load_error = Some(format!("Invalid Base URL: {e}"));
            self.options_open = true;
            self.base_url_input.focus_handle(cx).focus(window, cx);
            cx.notify();
            return;
        }

        let (threads, retries) = Self::global_threads_retries(cx);
        let (cookies_file, cookies_netscape) = self.collect_cookies(cx);
        let req = ParsePlaylistRequest {
            input: input.clone(),
            base_url: Self::optional_non_empty(&base_url_raw),
            headers,
            cookies_netscape,
            cookies_file,
            proxy,
            query: Self::optional_non_empty(&self.query_input.read(cx).value()),
            clip: Self::optional_non_empty(&self.clip_input.read(cx).value()),
            retries,
            threads,
        };

        self.loading_playlist = true;
        self.load_error = None;
        cx.notify();

        let runtime = self.download_manager.runtime().clone();
        let (tx, rx) = oneshot::channel();
        runtime.spawn(async move {
            let res = parse_and_inspect_playlist(req).await;
            let _ = tx.send(res);
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(res) = rx.await else {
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
                        this.merge = true;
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

    pub(super) fn set_stream_selected(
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

    pub(super) fn toggle_stream(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selected_indices.remove(&index) {
            self.selected_indices.insert(index);
        }
        self.sync_default_output_name(window, cx);
        cx.notify();
    }

    pub(super) fn select_all_streams(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.stream_summaries.len();
        self.selected_indices = (0..count).collect();
        self.sync_default_output_name(window, cx);
        cx.notify();
    }

    pub(super) fn clear_selected_streams(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_indices.clear();
        self.sync_default_output_name(window, cx);
        cx.notify();
    }

    pub(super) fn reset_selected_streams(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_indices = self.default_selected_indices.clone();
        self.sync_default_output_name(window, cx);
        cx.notify();
    }

    pub(super) fn start_download_clicked(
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
        let proxy = match validated_global_proxy(cx) {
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
        let query = Self::optional_non_empty(&self.query_input.read(cx).value());
        let (cookies_file, cookies_netscape) = self.collect_cookies(cx);
        let target = format_download_target(&mux_plan, &download_dir.join(&selection_hash));

        let req = DownloadJobRequest {
            source_url: self.loaded_source_input.clone(),
            selected_streams,
            headers,
            cookies_netscape,
            cookies_file,
            proxy,
            query,
            keys,
            decrypt,
            merge: effective_merge,
            retries,
            threads,
            download_dir,
            output_filename,
            ffmpeg_path,
        };

        match self.download_manager.start_job(req) {
            Ok(_) => {
                window.push_notification(
                    Notification::success(format!("{target} download started.")),
                    cx,
                );
                cx.emit(DownloadQueuedEvent);
            }
            Err(e) => {
                window.push_notification(Notification::error(e), cx);
            }
        }
    }
}
