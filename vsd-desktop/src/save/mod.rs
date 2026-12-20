mod panels;
mod playlist;
mod streams;

use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::Arc,
};

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement, Render, Styled, Subscription, Window,
    component::{
        WindowExt as _,
        input::{InputEvent, InputState, TextareaState},
        notification::Notification,
        scroll::ScrollableElement as _,
        v_flex,
    },
    prelude::FluentBuilder as _,
};
use vsd::{
    playlist::MediaPlaylist,
    reqwest::Url,
    tokio::{runtime::Runtime, sync::oneshot},
};

use self::{
    panels::OutputState,
    playlist::{
        LoadedPlaylist, ParsePlaylistRequest, StreamSummary, parse_and_inspect_playlist,
        select_default_streams, summarize_stream,
    },
};
use crate::{
    core::{
        drm::{
            DrmSystem, EncryptionSummary, can_start_decrypted_download, parse_keys_str,
            summarize_selected_encryption,
        },
        http::{format_headers_lines, merge_headers, parse_headers_lines},
        muxer::{
            MuxPlan, compute_selection_hash, evaluate_mux_plan, format_download_target,
            validate_custom_output_filename,
        },
        non_empty_string, opt_path_string,
        settings::{SettingsGlobal, active_language},
    },
    downloads::{DownloadJobRequest, DownloadManager, StartJobError},
    i18n::{self, Language},
    ui::{new_input, page_header, paste_clipboard_into_input, pick_into_input, pick_path},
};

#[derive(Debug, Clone, Copy)]
pub struct DownloadQueuedEvent;

#[derive(Debug, Clone)]
pub struct SaveToLicenseEvent {
    pub pssh_base64: String,
    pub system: DrmSystem,
}

pub struct SaveView {
    runtime: Arc<Runtime>,
    download_manager: Arc<DownloadManager>,
    url_input: Entity<InputState>,
    base_url_input: Entity<InputState>,
    output_input: Entity<InputState>,
    output_user_edited: bool,
    stashed_output_name: Option<String>,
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
    attached_headers_count: usize,
    attached_cookies_netscape: Option<(String, usize)>,
    manual_keys_input: Entity<TextareaState>,
    manual_keys_result: Option<Result<HashMap<String, String>, String>>,
    loading_playlist: bool,
    load_error: Option<String>,
    loaded: Option<LoadedPlaylist>,
    loaded_source_input: String,
    stream_summaries: Vec<StreamSummary>,
    selected_indices: BTreeSet<usize>,
    default_selected_indices: BTreeSet<usize>,
    encryption_summary: EncryptionSummary,
    output_state: OutputState,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DownloadQueuedEvent> for SaveView {}
impl EventEmitter<SaveToLicenseEvent> for SaveView {}

impl SaveView {
    pub fn new(
        runtime: Arc<Runtime>,
        download_manager: Arc<DownloadManager>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let s = &cx.global::<SettingsGlobal>().0;
        let (l, initial_ffmpeg, initial_dir, initial_cookies) = (
            s.language,
            s.ffmpeg_path.clone(),
            s.effective_download_dir(),
            s.cookies_path.clone(),
        );
        let initial_ffmpeg_ok = s.resolved_ffmpeg().is_some();
        let default_headers = format_headers_lines(&s.headers);
        let headers_error = parse_headers_lines(&default_headers).err();

        let url_input = new_input(window, cx, i18n::save::url_placeholder(l), None);
        let base_url_input = new_input(window, cx, i18n::save::base_url_placeholder(l), None);
        let output_input = new_input(window, cx, i18n::save::output_placeholder_default(l), None);
        let cookies_file_input = new_input(
            window,
            cx,
            i18n::common::cookies_path_placeholder(l),
            Some(opt_path_string(initial_cookies.as_deref())),
        );
        let query_input = new_input(window, cx, i18n::save::query_placeholder(l), None);
        let clip_input = new_input(window, cx, i18n::save::clip_placeholder(l), None);
        let headers_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder(i18n::common::headers_placeholder(l))
                .default_value(default_headers)
        });
        let manual_keys_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder(i18n::save::manual_keys_placeholder(l))
        });

        let sub_url = cx.subscribe_in(&url_input, window, |this, _, ev: &InputEvent, w, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) && !this.loading_playlist {
                this.load_playlist(w, cx);
            }
            cx.notify();
        });
        let sub_out = cx.subscribe_in(&output_input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                if !this.output_user_edited && this.loaded.is_some() {
                    this.output_user_edited = true;
                }
                this.refresh_output_state(cx);
                cx.notify();
            }
        });
        let sub_headers = cx.subscribe_in(
            &headers_input,
            window,
            |this, inp, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.headers_error = parse_headers_lines(&inp.read(cx).value()).err();
                    cx.notify();
                }
            },
        );
        let sub_keys = cx.subscribe_in(
            &manual_keys_input,
            window,
            |this, inp, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    let raw = inp.read(cx).value().to_string();
                    this.manual_keys_result =
                        (!raw.trim().is_empty()).then(|| parse_keys_str(&raw));
                    cx.notify();
                }
            },
        );
        let sub_settings = cx.observe_global_in::<SettingsGlobal>(window, |this, w, cx| {
            let s = &cx.global::<SettingsGlobal>().0;
            let (cur_cookies, cur_dir, cur_ffmpeg, cur_lang) = (
                s.cookies_path.clone(),
                s.effective_download_dir(),
                s.ffmpeg_path.clone(),
                s.language,
            );
            let ffmpeg_changed = this.last_ffmpeg_path != cur_ffmpeg;
            let lang_changed = this.last_lang != cur_lang;
            let dir_changed = this.last_download_dir != cur_dir;
            let resolved_ok = ffmpeg_changed.then(|| s.resolved_ffmpeg().is_some());
            sync_default_cookies_input(
                &this.cookies_file_input,
                &mut this.last_default_cookies,
                cur_cookies,
                w,
                cx,
            );
            if let Some(ok) = resolved_ok {
                this.last_ffmpeg_path = cur_ffmpeg;
                this.ffmpeg_available = ok;
            }
            if lang_changed {
                this.last_lang = cur_lang;
                this.sync_placeholders(cur_lang, w, cx);
            }
            if dir_changed || ffmpeg_changed || lang_changed {
                this.last_download_dir = cur_dir;
                this.sync_default_output_name(w, cx);
            }
            cx.notify();
        });

        Self {
            runtime,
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
            last_download_dir: initial_dir,
            last_ffmpeg_path: initial_ffmpeg,
            last_lang: l,
            ffmpeg_available: initial_ffmpeg_ok,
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

    pub fn refresh_conflicts(&mut self, cx: &mut Context<Self>) {
        if self.loaded.is_some() {
            self.refresh_output_state(cx);
            cx.notify();
        }
    }

    pub fn apply_capture_payload(
        &mut self,
        url: String,
        headers: Vec<(String, String)>,
        cookies_netscape: Option<String>,
        cookies_file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let formatted = format_headers_lines(&merge_headers(
            &cx.global::<SettingsGlobal>().0.headers,
            &headers,
        ));
        self.headers_error = parse_headers_lines(&formatted).err();
        self.url_input
            .update(cx, |s, cx| s.set_value(url, window, cx));
        self.headers_input
            .update(cx, |s, cx| s.set_value(formatted, window, cx));
        if let Some(p) = cookies_file {
            self.cookies_file_input
                .update(cx, |s, cx| s.set_value(p.display().to_string(), window, cx));
        }
        self.attached_headers_count = headers.len();
        self.attached_cookies_netscape =
            cookies_netscape
                .filter(|r| !r.trim().is_empty())
                .map(|raw| {
                    let cnt = vsd::cookie::Cookies::parse(raw.trim().as_bytes())
                        .map(|c| c.len())
                        .unwrap_or(0);
                    (raw, cnt)
                });
        cx.notify();
        self.load_playlist(window, cx);
    }

    fn refresh_selection_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.encryption_summary = self
            .loaded
            .as_ref()
            .map(|l| {
                summarize_selected_encryption(
                    &l.encryption_infos,
                    self.selected_indices.iter().copied(),
                )
            })
            .unwrap_or_default();
        self.sync_default_output_name(window, cx);
    }

    fn sync_placeholders(&self, l: Language, w: &mut Window, cx: &mut App) {
        for (inp, ph) in [
            (&self.url_input, i18n::save::url_placeholder(l)),
            (&self.base_url_input, i18n::save::base_url_placeholder(l)),
            (
                &self.cookies_file_input,
                i18n::common::cookies_path_placeholder(l),
            ),
            (&self.query_input, i18n::save::query_placeholder(l)),
            (&self.clip_input, i18n::save::clip_placeholder(l)),
        ] {
            inp.update(cx, |s, cx| s.set_placeholder(ph, w, cx));
        }
        self.headers_input.update(cx, |s, cx| {
            s.set_placeholder(i18n::common::headers_placeholder(l), w, cx)
        });
        self.manual_keys_input.update(cx, |s, cx| {
            s.set_placeholder(i18n::save::manual_keys_placeholder(l), w, cx)
        });
        if self.loaded.is_none() {
            self.output_input.update(cx, |s, cx| {
                s.set_placeholder(i18n::save::output_placeholder_default(l), w, cx)
            });
        }
    }

    fn selected_stream_refs(&self) -> Vec<&MediaPlaylist> {
        self.loaded
            .as_ref()
            .map(|l| {
                self.selected_indices
                    .iter()
                    .filter_map(|ix| l.master.streams.get(*ix))
                    .collect()
            })
            .unwrap_or_default()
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

    fn parse_and_focus_headers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Vec<(String, String)>> {
        match parse_headers_lines(&self.headers_input.read(cx).value()) {
            Ok(h) => {
                self.headers_error = None;
                Some(h)
            }
            Err(err) => {
                self.headers_error = Some(err);
                self.options_open = true;
                self.headers_input.focus_handle(cx).focus(window, cx);
                cx.notify();
                None
            }
        }
    }

    fn paste_url_from_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if paste_clipboard_into_input(&self.url_input, window, cx) {
            self.load_error = None;
            cx.notify();
        }
    }

    fn browse_playlist_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        pick_path(
            i18n::save::pick_playlist_prompt(active_language(cx)),
            false,
            window,
            cx,
            move |p, w, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.url_input
                        .update(cx, |s, cx| s.set_value(p.display().to_string(), w, cx));
                    this.load_playlist(w, cx);
                });
            },
        );
    }

    fn browse_cookies_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        pick_into_input(
            i18n::common::pick_cookies_prompt(active_language(cx)),
            self.cookies_file_input.clone(),
            window,
            cx,
        );
    }

    fn load_playlist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading_playlist {
            return;
        }
        let input = self.url_input.read(cx).value().trim().to_string();
        if input.is_empty() {
            self.load_error =
                Some(i18n::save::err_empty_playlist_input(active_language(cx)).to_string());
            return cx.notify();
        }
        let Some(headers) = self.parse_and_focus_headers(window, cx) else {
            return;
        };
        let proxy = match cx.global::<SettingsGlobal>().0.validated_proxy() {
            Ok(p) => p,
            Err(e) => {
                self.load_error = Some(e);
                return cx.notify();
            }
        };
        let base_raw = self.base_url_input.read(cx).value().trim().to_string();
        if !base_raw.is_empty()
            && let Err(e) = Url::parse(&base_raw)
        {
            self.load_error = Some(format!("Invalid Base URL: {e}"));
            self.options_open = true;
            self.base_url_input.focus_handle(cx).focus(window, cx);
            return cx.notify();
        }
        let s = &cx.global::<SettingsGlobal>().0;
        let (cookies_file, cookies_netscape) = self.collect_cookies(cx);
        let req = ParsePlaylistRequest {
            input: input.clone(),
            base_url: non_empty_string(&base_raw),
            headers,
            cookies_netscape,
            cookies_file,
            proxy,
            query: non_empty_string(&self.query_input.read(cx).value()),
            clip: non_empty_string(&self.clip_input.read(cx).value()),
            retries: s.effective_retries(),
            threads: s.effective_threads(),
        };
        self.loading_playlist = true;
        self.load_error = None;
        cx.notify();

        let (tx, rx) = oneshot::channel();
        self.runtime.spawn(async move {
            let _ = tx.send(parse_and_inspect_playlist(req).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(res) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |this, w, cx| {
                this.loading_playlist = false;
                match res {
                    Ok(loaded) => {
                        this.loaded_source_input = input;
                        this.stream_summaries = loaded
                            .master
                            .streams
                            .iter()
                            .enumerate()
                            .map(|(i, st)| summarize_stream(i, st))
                            .collect();
                        let picked: BTreeSet<usize> =
                            select_default_streams(&loaded.master.streams)
                                .into_iter()
                                .collect();
                        this.default_selected_indices = picked.clone();
                        this.selected_indices = picked;
                        let st = &cx.global::<SettingsGlobal>().0;
                        this.merge = true;
                        this.last_ffmpeg_path = st.ffmpeg_path.clone();
                        this.ffmpeg_available = st.resolved_ffmpeg().is_some();
                        this.output_user_edited = false;
                        this.stashed_output_name = None;
                        this.loaded = Some(loaded);
                        this.refresh_selection_state(w, cx);
                    }
                    Err(e) => this.load_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_stream_selected(
        &mut self,
        ix: usize,
        selected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if selected {
            self.selected_indices.insert(ix);
        } else {
            self.selected_indices.remove(&ix);
        }
        self.refresh_selection_state(window, cx);
        cx.notify();
    }

    fn toggle_stream(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_indices.remove(&ix) {
            self.selected_indices.insert(ix);
        }
        self.refresh_selection_state(window, cx);
        cx.notify();
    }

    fn start_download_clicked(
        &mut self,
        decrypt: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let l = active_language(cx);
        if self.loaded.is_none() || self.selected_indices.is_empty() {
            return window.push_notification(
                Notification::warning(i18n::save::warn_select_stream_first(l)),
                cx,
            );
        }
        let keys = if decrypt {
            let raw = self.manual_keys_input.read(cx).value().trim().to_string();
            let parsed = if raw.is_empty() {
                Ok(HashMap::new())
            } else {
                parse_keys_str(&raw)
            };
            self.manual_keys_result = (!raw.is_empty()).then(|| parsed.clone());
            if let Err(e) = &parsed {
                window.push_notification(Notification::error(e.clone()), cx);
                return cx.notify();
            }
            if !can_start_decrypted_download(&self.encryption_summary, Some(&parsed)) {
                if let Some(u) = &self.encryption_summary.has_unsupported {
                    return window.push_notification(
                        Notification::warning(i18n::save::unsupported_encryption_toast(l, u)),
                        cx,
                    );
                }
                window.push_notification(
                    Notification::warning(i18n::save::warn_enter_required_keys(l)),
                    cx,
                );
                return self.manual_keys_input.focus_handle(cx).focus(window, cx);
            }
            parsed.unwrap_or_default()
        } else {
            HashMap::new()
        };

        let Some(headers) = self.parse_and_focus_headers(window, cx) else {
            return;
        };
        let proxy = match cx.global::<SettingsGlobal>().0.validated_proxy() {
            Ok(p) => p,
            Err(e) => return window.push_notification(Notification::error(e), cx),
        };
        let (ffmpeg_path, download_dir, threads, retries) = {
            let s = &cx.global::<SettingsGlobal>().0;
            self.last_ffmpeg_path = s.ffmpeg_path.clone();
            (
                s.resolved_ffmpeg(),
                s.effective_download_dir(),
                s.effective_threads(),
                s.effective_retries(),
            )
        };
        self.ffmpeg_available = ffmpeg_path.is_some();
        let effective_merge = self.merge && self.ffmpeg_available;
        let output_filename = if effective_merge {
            self.output_input.read(cx).value().trim().to_string()
        } else {
            String::new()
        };
        let refs = self.selected_stream_refs();
        let mux_plan = evaluate_mux_plan(
            &refs,
            decrypt,
            effective_merge,
            &download_dir,
            &output_filename,
        );
        if decrypt
            && matches!(mux_plan, MuxPlan::Mux { .. })
            && let Err(e) = validate_custom_output_filename(&output_filename)
        {
            window.push_notification(Notification::error(e), cx);
            return self.output_input.focus_handle(cx).focus(window, cx);
        }
        let target =
            format_download_target(&mux_plan, &download_dir.join(compute_selection_hash(&refs)));
        let (cookies_file, cookies_netscape) = self.collect_cookies(cx);
        let req = DownloadJobRequest {
            source_url: self.loaded_source_input.clone(),
            selected_streams: refs.into_iter().cloned().collect(),
            headers,
            cookies_netscape,
            cookies_file,
            proxy,
            query: non_empty_string(&self.query_input.read(cx).value()),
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
                    Notification::success(i18n::common::download_started(l, &target)),
                    cx,
                );
                cx.emit(DownloadQueuedEvent);
            }
            Err(StartJobError::Conflict(msg)) => {
                window.push_notification(Notification::warning(msg), cx)
            }
            Err(StartJobError::Other(msg)) => {
                window.push_notification(Notification::error(msg), cx)
            }
        }
    }
}

impl Render for SaveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = active_language(cx);
        v_flex().size_full().flex_1().min_h_0().child(
            v_flex()
                .id("save-view-scroll")
                .size_full()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_6()
                .gap_5()
                .child(page_header(
                    i18n::save::page_title(l),
                    i18n::save::page_subtitle(l),
                    None,
                    cx,
                ))
                .child(self.render_source_card(window, cx))
                .child(self.render_streams_section(cx))
                .when_some(self.render_decryption_section(window, cx), |el, c| {
                    el.child(c)
                })
                .when_some(self.render_output_section(cx), |el, c| el.child(c)),
        )
    }
}

fn sync_default_cookies_input(
    input: &Entity<InputState>,
    last: &mut Option<PathBuf>,
    cur: Option<PathBuf>,
    window: &mut Window,
    cx: &mut App,
) {
    if *last == cur {
        return;
    }
    let (prev, next) = (
        opt_path_string(last.as_deref()),
        opt_path_string(cur.as_deref()),
    );
    let val = input.read(cx).value().trim().to_string();
    if (val == prev || val.is_empty()) && val != next {
        input.update(cx, |inp, cx| inp.set_value(next, window, cx));
    }
    *last = cur;
}
