use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::Arc,
};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, EventEmitter, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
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
use vsd::{
    PlaylistDownloader,
    playlist::{KeyMethod, MasterPlaylist, MediaPlaylist, MediaType},
    reqwest::Url,
    tokio::{runtime::Runtime, sync::oneshot},
};

use crate::{
    core::{
        STREAM_TYPE_ORDER,
        drm::{
            DrmSystem, EncryptionSummary, StreamEncryptionInfo, can_start_decrypted_download,
            inspect_streams_encryption, parse_keys_str, summarize_selected_encryption,
        },
        fmt_bandwidth_kbps, fmt_channels, fmt_frame_rate, format_media_group,
        http::{build_http_client, format_headers_lines, merge_headers, parse_headers_lines},
        muxer::{
            MuxPlan, compute_selection_hash, default_container_ext, evaluate_mux_plan,
            format_download_target, validate_custom_output_filename,
        },
        non_empty_str, non_empty_string, opt_path_string,
        settings::{
            MAX_RETRIES, MAX_THREADS, MIN_RETRIES, MIN_THREADS, SettingsGlobal, active_language,
        },
        split_hms,
    },
    downloads::{DownloadJobRequest, DownloadManager, StartJobError},
    i18n::{self, Language},
    ui::{
        bordered_list, card_enter, card_title, col, collapsible_section, copy_button, ellipsis_div,
        error_alert, field_label, headers_field, icon_button, input_paste_button, labeled_field,
        multiline_textarea, new_input, page_header, paste_clipboard_into_input, pick_into_input,
        pick_path, row, warn_alert,
    },
};

const COL_PRIMARY: Option<f32> = Some(92.0);
const COL_BANDWIDTH: Option<f32> = Some(88.0);
const COL_CODEC: Option<f32> = Some(124.0);
const COL_RATE: Option<f32> = Some(72.0);
const COL_DURATION: f32 = 120.0;

#[derive(Debug, Clone, Copy)]
pub struct DownloadQueuedEvent;

#[derive(Debug, Clone)]
pub struct SaveToLicenseEvent {
    pub pssh_base64: String,
    pub system: DrmSystem,
}

#[derive(Default)]
struct OutputState {
    mux_possible: bool,
    mux_plan: Option<MuxPlan>,
    ext_error: Option<String>,
    decrypt_conflict: Option<String>,
    encrypted_conflict: Option<String>,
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

    fn sync_default_output_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loaded.is_none() {
            self.output_state = OutputState::default();
            return;
        }
        let selected = self.selected_stream_refs();
        let dir = cx.global::<SettingsGlobal>().0.effective_download_dir();
        let plan = (!selected.is_empty()).then(|| {
            evaluate_mux_plan(
                &selected,
                true,
                self.merge && self.ffmpeg_available,
                &dir,
                "",
            )
        });
        match plan {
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
                let ph = match &other {
                    Some(p @ MuxPlan::NoMux) => {
                        format_download_target(p, &dir.join(compute_selection_hash(&selected)))
                    }
                    _ => i18n::save::select_stream_hint(active_language(cx)).to_owned(),
                };
                let cur = self.output_input.read(cx).value().to_string();
                if self.output_user_edited && self.stashed_output_name.is_none() && !cur.is_empty()
                {
                    self.stashed_output_name = Some(cur);
                }
                self.output_input.update(cx, |s, cx| {
                    s.set_placeholder(ph, window, cx);
                    if !s.value().is_empty() {
                        s.set_value("", window, cx);
                    }
                });
            }
        }
        self.refresh_output_state(cx);
    }

    fn refresh_output_state(&mut self, cx: &App) {
        let selected = self.selected_stream_refs();
        if self.loaded.is_none() || selected.is_empty() {
            self.output_state = OutputState::default();
            return;
        }
        let dir = cx.global::<SettingsGlobal>().0.effective_download_dir();
        let mux_possible = self.ffmpeg_available && default_container_ext(&selected).is_ok();
        let merge = self.merge && self.ffmpeg_available;
        let user_out = if merge {
            self.output_input.read(cx).value().to_string()
        } else {
            String::new()
        };
        let mux_plan = evaluate_mux_plan(&selected, true, merge, &dir, &user_out);
        let will_mux = mux_plan.will_mux();
        let ext_error = will_mux
            .then(|| validate_custom_output_filename(&user_out).err())
            .flatten();
        let decrypt_conflict = ext_error
            .is_none()
            .then(|| {
                self.download_manager
                    .check_download_conflict(&selected, &mux_plan, &dir)
            })
            .flatten();
        let encrypted_conflict = if will_mux {
            self.download_manager
                .check_download_conflict(&selected, &MuxPlan::NoMux, &dir)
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

    fn render_source_card(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let l = active_language(cx);
        let has_headers = self.attached_headers_count > 0;
        let attached = (self.attached_cookies_netscape.is_some() || has_headers).then(|| {
            h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .when(has_headers, |el| {
                    el.child(
                        Tag::primary()
                            .small()
                            .child(i18n::save::attached_headers(l, self.attached_headers_count)),
                    )
                })
                .when_some(self.attached_cookies_netscape.as_ref(), |el, (_, cnt)| {
                    el.child(
                        Tag::primary()
                            .small()
                            .child(i18n::save::attached_browser_cookies(l, *cnt)),
                    )
                })
                .child(
                    Button::new("clear-attached-capture")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(LucideIcon::Trash))
                        .accessibility_label(i18n::save::clear_attached_a11y(l))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.attached_headers_count = 0;
                            this.attached_cookies_netscape = None;
                            let def =
                                format_headers_lines(&cx.global::<SettingsGlobal>().0.headers);
                            this.headers_error = parse_headers_lines(&def).err();
                            this.headers_input
                                .update(cx, |s, cx| s.set_value(def, w, cx));
                            cx.notify();
                        })),
                )
        });
        let paste_btn = input_paste_button(
            "paste-save-url-btn",
            false,
            cx,
            cx.listener(|this, _, w, cx| this.paste_url_from_clipboard(w, cx)),
        );
        let opts = col()
            .gap_3()
            .pt_3()
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(labeled_field(
                        i18n::save::base_url_label(l),
                        Input::new(&self.base_url_input).cleanable(true).small(),
                        cx,
                    ))
                    .child(labeled_field(
                        i18n::save::clip_range_label(l),
                        Input::new(&self.clip_input).cleanable(true).small(),
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(labeled_field(
                        i18n::save::query_params_label(l),
                        Input::new(&self.query_input).cleanable(true).small(),
                        cx,
                    ))
                    .child(labeled_field(
                        i18n::common::cookies_file(l),
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(
                                Input::new(&self.cookies_file_input).cleanable(true).small(),
                            ))
                            .child(
                                Button::new("save-browse-cookies")
                                    .outline()
                                    .small()
                                    .label(i18n::common::browse(l))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.browse_cookies_file(w, cx)
                                    })),
                            ),
                        cx,
                    )),
            )
            .child(headers_field(
                &self.headers_input,
                "save-headers-error",
                self.headers_error.clone(),
                window,
                cx,
            ))
            .into_any_element();

        GroupBox::new()
            .fill()
            .child(
                col()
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
                                    .label(i18n::common::browse(l))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.browse_playlist_file(w, cx)
                                    })),
                            )
                            .child(
                                Button::new("load-playlist")
                                    .primary()
                                    .icon(Icon::new(LucideIcon::Search))
                                    .label(if self.loading_playlist {
                                        i18n::save::loading_streams(l)
                                    } else {
                                        i18n::save::load_streams(l)
                                    })
                                    .loading(self.loading_playlist)
                                    .disabled(self.loading_playlist || self.headers_error.is_some())
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.load_playlist(w, cx)),
                                    ),
                            ),
                    )
                    .when_some(attached, |el, b| el.child(b))
                    .when_some(self.load_error.as_ref(), |el, e| {
                        el.child(error_alert("save-load-error", e.clone()))
                    })
                    .child(collapsible_section(
                        i18n::common::extra_options(l),
                        "save-options-toggle",
                        "save-options-collapsible",
                        self.options_open,
                        cx.listener(|this, _, _, cx| {
                            this.options_open = !this.options_open;
                            cx.notify();
                        }),
                        opts,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_streams_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(loaded) = &self.loaded else {
            return div().into_any_element();
        };
        let l = active_language(cx);
        let selected_count = self.selected_indices.len();
        let total_count = loaded.master.streams.len();
        let is_default = self.selected_indices == self.default_selected_indices;

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .flex_wrap()
            .child(card_title(i18n::save::available_streams(l), cx))
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(i18n::save::selected_count(l, selected_count, total_count)),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("fmt-select-all")
                                    .ghost()
                                    .xsmall()
                                    .label(i18n::save::select_all(l))
                                    .disabled(total_count == 0 || selected_count == total_count)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.selected_indices =
                                            (0..this.stream_summaries.len()).collect();
                                        this.refresh_selection_state(w, cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("fmt-select-none")
                                    .ghost()
                                    .xsmall()
                                    .label(i18n::save::select_none(l))
                                    .disabled(selected_count == 0)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.selected_indices.clear();
                                        this.refresh_selection_state(w, cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("fmt-select-reset")
                                    .ghost()
                                    .xsmall()
                                    .label(i18n::save::select_reset(l))
                                    .disabled(total_count == 0 || is_default)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.selected_indices =
                                            this.default_selected_indices.clone();
                                        this.refresh_selection_state(w, cx);
                                        cx.notify();
                                    })),
                            ),
                    ),
            );

        let group_blocks: Vec<AnyElement> = STREAM_TYPE_ORDER
            .iter()
            .filter_map(|mt| {
                let matching: Vec<&StreamSummary> = self
                    .stream_summaries
                    .iter()
                    .filter(|s| s.media_type == *mt)
                    .collect();
                if matching.is_empty() {
                    return None;
                }
                let count = matching.len();
                let mut rows = Vec::with_capacity(count + 1);
                rows.push(Self::render_group_header(mt, cx));
                for summary in matching {
                    rows.push(self.render_stream_row(
                        summary,
                        loaded.encryption_infos.get(summary.index),
                        cx,
                    ));
                }
                Some(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_1p5()
                        .child(field_label(format_media_group(l, mt, count), cx))
                        .child(bordered_list(rows, cx))
                        .into_any_element(),
                )
            })
            .collect();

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
                            .child(i18n::save::no_streams_found(l)),
                    )
                })
                .children(group_blocks),
        );
        card_enter(content, "save-streams-card", cx)
    }

    fn render_group_header(media_type: &MediaType, cx: &App) -> AnyElement {
        let l = active_language(cx);
        let dur_col = (i18n::save::col_duration(l), Some(COL_DURATION), true);
        let cols: Vec<(&'static str, Option<f32>, bool)> = match media_type {
            MediaType::Video => vec![
                (i18n::save::col_resolution(l), COL_PRIMARY, false),
                (i18n::save::col_bandwidth(l), COL_BANDWIDTH, false),
                (i18n::save::col_codec(l), COL_CODEC, false),
                (i18n::save::col_fps(l), COL_RATE, false),
                (i18n::save::col_default_kid(l), None, false),
                dur_col,
            ],
            MediaType::Audio => vec![
                (i18n::save::col_language(l), COL_PRIMARY, false),
                (i18n::save::col_bandwidth(l), COL_BANDWIDTH, false),
                (i18n::save::col_codec(l), COL_CODEC, false),
                (i18n::save::col_channels(l), COL_RATE, false),
                (i18n::save::col_default_kid(l), None, false),
                dur_col,
            ],
            MediaType::Subtitles => vec![
                (i18n::save::col_language(l), COL_PRIMARY, false),
                (i18n::save::col_codec(l), None, false),
                dur_col,
            ],
            MediaType::Undefined => vec![(i18n::save::col_stream(l), None, false), dur_col],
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
                    .children(
                        cols.into_iter()
                            .map(|(label, w, end)| header_cell(label, w, end, cx)),
                    ),
            )
            .into_any_element()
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
            .unwrap_or("-");
        let duration_label = (!summary.live && summary.segment_count > 0)
            .then(|| format_duration_hms(summary.total_duration_secs));
        let l = active_language(cx);

        let trailing = h_flex()
            .w(px(COL_DURATION))
            .flex_shrink_0()
            .items_center()
            .justify_end()
            .gap_2()
            .when(is_encrypted && default_kid == "-", |el| {
                el.child(Tag::secondary().small().child(i18n::save::tag_encrypted(l)))
            })
            .when(summary.live, |el| {
                el.child(Tag::danger().small().child(i18n::save::tag_live(l)))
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
            MediaType::Video | MediaType::Audio => {
                let primary =
                    if summary.media_type == MediaType::Video && summary.primary_label == "Video" {
                        "-"
                    } else {
                        summary.primary_label.as_str()
                    };
                vec![
                    stat_cell(primary, COL_PRIMARY, true, false, cx),
                    stat_cell(&summary.bandwidth_label, COL_BANDWIDTH, false, false, cx),
                    stat_cell(&summary.codecs_label, COL_CODEC, false, false, cx),
                    stat_cell(&summary.extra_label, COL_RATE, false, false, cx),
                    stat_cell(default_kid, None, false, true, cx),
                ]
            }
            MediaType::Subtitles => vec![
                stat_cell(&summary.primary_label, COL_PRIMARY, true, false, cx),
                stat_cell(&summary.codecs_label, None, false, false, cx),
            ],
            MediaType::Undefined => vec![stat_cell(&summary.primary_label, None, true, false, cx)],
        };
        cells.push(trailing);

        h_flex()
            .id(summary.row_id.clone())
            .w_full()
            .min_w_0()
            .items_center()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(if checked { active_bg } else { default_bg })
            .hover(move |s| s.bg(if checked { active_hover_bg } else { hover_bg }))
            .child(
                div().pl_3().py_2().flex_shrink_0().cursor_pointer().child(
                    Checkbox::new(summary.cb_id.clone())
                        .checked(checked)
                        .on_change(cx.listener(move |this, next, w, cx| {
                            this.set_stream_selected(ix, *next, w, cx)
                        })),
                ),
            )
            .child(
                h_flex()
                    .id(summary.body_id.clone())
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .pl_2()
                    .pr_3()
                    .py_2()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, w, cx| this.toggle_stream(ix, w, cx)))
                    .children(cells),
            )
            .into_any_element()
    }

    fn render_decryption_section(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.loaded.as_ref()?;
        let enc = &self.encryption_summary;
        if !enc.any_encrypted {
            return None;
        }
        let l = active_language(cx);
        let s = &cx.global::<SettingsGlobal>().0;
        let (wv_ready, pr_ready) = (s.has_widevine_device(), s.has_playready_device());
        let manual_err = self
            .manual_keys_result
            .as_ref()
            .and_then(|r| r.as_ref().err().cloned());
        let key_map = self
            .manual_keys_result
            .as_ref()
            .and_then(|r| r.as_ref().ok());

        let kid_rows: Vec<AnyElement> = enc
            .required_kids
            .iter()
            .enumerate()
            .map(|(ix, k)| {
                let sys_labels: Vec<&str> = k.systems.iter().map(|sys| sys.label(l)).collect();
                let ready = key_map.is_some_and(|m| m.contains_key(&k.kid));
                let preferred = if k.pssh_boxes.len() <= 1 {
                    k.pssh_boxes.first().cloned()
                } else if pr_ready && !wv_ready {
                    k.pssh_boxes
                        .iter()
                        .find(|(sys, _)| *sys == DrmSystem::PlayReady)
                        .or_else(|| k.pssh_boxes.first())
                        .cloned()
                } else if wv_ready && !pr_ready {
                    k.pssh_boxes
                        .iter()
                        .find(|(sys, _)| *sys == DrmSystem::Widevine)
                        .or_else(|| k.pssh_boxes.first())
                        .cloned()
                } else {
                    k.pssh_boxes.first().cloned()
                };
                row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .when(ix > 0, |el| el.border_t_1().border_color(cx.theme().border))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .when(!sys_labels.is_empty(), |el| {
                                let lbl = sys_labels.join(" + ");
                                el.child(
                                    div().flex_shrink_0().child(
                                        if ready {
                                            Tag::primary()
                                        } else {
                                            Tag::secondary()
                                        }
                                        .small()
                                        .child(lbl),
                                    ),
                                )
                            })
                            .child(
                                ellipsis_div(k.kid.clone())
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_sm()
                                    .text_color(cx.theme().foreground),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .when_some(preferred, |el, (sys, b64)| {
                                el.child(
                                    icon_button(
                                        SharedString::from(format!("req-kid-{}", k.kid)),
                                        LucideIcon::KeyRound,
                                        i18n::save::request_keys_in_license_a11y(l, sys.label(l)),
                                    )
                                    .on_click(cx.listener(
                                        move |_, _, _, cx| {
                                            cx.emit(SaveToLicenseEvent {
                                                pssh_base64: b64.clone(),
                                                system: sys,
                                            })
                                        },
                                    )),
                                )
                            })
                            .child(copy_button(
                                SharedString::from(format!("copy-req-kid-{}", k.kid)),
                                k.kid.clone(),
                                i18n::save::copy_kid_a11y(l),
                                i18n::save::copied_kid,
                                false,
                            )),
                    )
                    .into_any_element()
            })
            .collect();

        let show_keys = enc.has_unsupported.is_none()
            && (enc.has_cenc || !enc.required_kids.is_empty() || self.manual_keys_result.is_some());
        let box_el = GroupBox::new().fill().child(
            col()
                .gap_3()
                .child(card_title(i18n::save::decryption_title(l), cx))
                .when_some(enc.has_unsupported.as_ref(), |el, u| {
                    el.child(warn_alert(
                        "encrypted-unsupported-alert",
                        i18n::save::unsupported_encryption_alert(l, u),
                    ))
                })
                .when(
                    enc.has_hls_aes && !enc.has_cenc && enc.has_unsupported.is_none(),
                    |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(i18n::save::hls_auto_decrypt(l)),
                        )
                    },
                )
                .when(!kid_rows.is_empty(), |el| {
                    el.child(labeled_field(
                        i18n::save::required_kids(l, kid_rows.len()),
                        bordered_list(kid_rows, cx),
                        cx,
                    ))
                })
                .when(!enc.probe_errors.is_empty(), |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(i18n::save::probe_note(l, &enc.probe_errors.join("; "))),
                    )
                })
                .when(show_keys, |el| {
                    el.child(labeled_field(
                        i18n::save::decryption_keys(l, key_map.map_or(0, |m| m.len())),
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .child(multiline_textarea(
                                &self.manual_keys_input,
                                false,
                                window,
                                cx,
                            ))
                            .when_some(manual_err, |el, e| {
                                el.child(div().pt_1p5().child(error_alert("manual-keys-error", e)))
                            }),
                        cx,
                    ))
                }),
        );
        Some(card_enter(box_el, "save-decryption-card", cx))
    }

    fn render_output_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.loaded.as_ref()?;
        let l = active_language(cx);
        let has_sel = !self.selected_indices.is_empty();
        let show_enc = self.encryption_summary.any_encrypted && has_sel;
        let can_dl = has_sel
            && can_start_decrypted_download(
                &self.encryption_summary,
                self.manual_keys_result.as_ref(),
            );
        let st = &self.output_state;
        let will_mux = st.mux_plan.as_ref().is_some_and(MuxPlan::will_mux);
        let bad_headers = self.headers_error.is_some();
        let can_start =
            !bad_headers && can_dl && st.ext_error.is_none() && st.decrypt_conflict.is_none();

        let mode_tag = st.mux_plan.as_ref().map(|p| match p {
            MuxPlan::Mux { container_ext, .. } => container_ext.to_ascii_uppercase(),
            MuxPlan::NoMux => i18n::common::unmuxed(l).to_owned(),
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
                    .accessibility_label(i18n::save::reset_filename_a11y(l))
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.output_user_edited = false;
                        this.stashed_output_name = None;
                        this.sync_default_output_name(w, cx);
                        cx.notify();
                    })),
            );
        }
        let box_el = GroupBox::new().fill().child(
            col()
                .gap_3()
                .child(
                    row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(card_title(i18n::save::output_title(l), cx))
                                .when_some(mode_tag, |el, t| {
                                    el.child(Tag::secondary().small().child(t))
                                }),
                        )
                        .child(
                            div().flex_shrink_0().child(
                                Switch::new("opt-merge")
                                    .checked(self.merge && st.mux_possible)
                                    .disabled(!st.mux_possible)
                                    .accessibility_label(i18n::save::mux_streams_a11y(l))
                                    .on_change(cx.listener(|this, checked: &bool, w, cx| {
                                        this.merge = *checked;
                                        this.sync_default_output_name(w, cx);
                                        cx.notify();
                                    })),
                            ),
                        ),
                )
                .child(col().child(filename_input))
                .when_some(st.ext_error.as_ref(), |el, e| {
                    el.child(error_alert("output-ext-error", e.clone()))
                })
                .when(!self.ffmpeg_available, |el| {
                    el.child(warn_alert(
                        "output-ffmpeg-warning",
                        i18n::save::ffmpeg_unavailable(l),
                    ))
                })
                .when_some(st.decrypt_conflict.as_ref(), |el, c| {
                    el.child(warn_alert("output-conflict-alert", c.clone()))
                })
                .child(
                    row()
                        .items_center()
                        .justify_end()
                        .flex_wrap()
                        .gap_2()
                        .when(show_enc, |el| {
                            el.child(
                                Button::new("dl-encrypted")
                                    .outline()
                                    .icon(Icon::new(LucideIcon::Lock))
                                    .label(i18n::save::download_encrypted(l))
                                    .disabled(bad_headers || st.encrypted_conflict.is_some())
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.start_download_clicked(false, w, cx)
                                    })),
                            )
                        })
                        .child(
                            Button::new("start-download-btn")
                                .primary()
                                .icon(Icon::new(LucideIcon::Download))
                                .label(i18n::save::start_download(l))
                                .disabled(!can_start)
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.start_download_clicked(true, w, cx)
                                })),
                        ),
                ),
        );
        Some(card_enter(box_el, "save-output-card", cx))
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

fn col_slot(width: Option<f32>) -> Div {
    match width {
        Some(w) => div().w(px(w)).flex_shrink_0(),
        None => div().flex_1().min_w_0(),
    }
}

fn header_cell(label: &'static str, width: Option<f32>, align_end: bool, cx: &App) -> AnyElement {
    col_slot(width)
        .child(
            h_flex()
                .w_full()
                .when(align_end, |el| el.justify_end())
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .child(label),
                ),
        )
        .into_any_element()
}

fn stat_cell(value: &str, width: Option<f32>, primary: bool, mono: bool, cx: &App) -> AnyElement {
    let missing = value.is_empty() || value == "-";
    let display = if value.is_empty() { "-" } else { value }.to_owned();
    let fg = if missing {
        cx.theme().muted_foreground
    } else if primary {
        cx.theme().foreground
    } else {
        cx.theme().foreground.opacity(0.85)
    };
    let text = div()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_color(fg)
        .map(|el| {
            if primary {
                el.text_sm().font_medium()
            } else {
                el.text_xs()
            }
        })
        .when(mono && !missing, |el| {
            el.font_family(cx.theme().mono_font_family.clone())
        })
        .child(display);
    col_slot(width).child(text).into_any_element()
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

#[derive(Clone, Debug)]
struct ParsePlaylistRequest {
    input: String,
    base_url: Option<String>,
    headers: Vec<(String, String)>,
    cookies_netscape: Option<String>,
    cookies_file: Option<PathBuf>,
    proxy: Option<String>,
    query: Option<String>,
    clip: Option<String>,
    retries: u8,
    threads: u8,
}

#[derive(Clone, Debug)]
struct LoadedPlaylist {
    master: MasterPlaylist,
    encryption_infos: Vec<StreamEncryptionInfo>,
}

async fn parse_and_inspect_playlist(req: ParsePlaylistRequest) -> Result<LoadedPlaylist, String> {
    let client = build_http_client(
        &req.headers,
        req.cookies_netscape.as_deref(),
        req.cookies_file.as_deref(),
        req.proxy.as_deref(),
    )?;
    let mut dl = PlaylistDownloader::new(&client)
        .retries(req.retries.clamp(MIN_RETRIES, MAX_RETRIES))
        .threads(req.threads.clamp(MIN_THREADS, MAX_THREADS));
    if let Some(base) = non_empty_str(req.base_url.as_deref()) {
        dl = dl.base_url(
            base.parse::<Url>()
                .map_err(|e| format!("Invalid base URL '{base}': {e}"))?,
        );
    }
    if let Some(q) = non_empty_str(req.query.as_deref()) {
        dl = dl.query(q);
    }
    if let Some(clip) = non_empty_str(req.clip.as_deref()) {
        dl = dl.clip(clip).map_err(|e| e.to_string())?;
    }
    let master = dl
        .parse(req.input.trim(), false)
        .await
        .map_err(|e| format!("Failed to parse playlist: {e}"))?;
    let encryption_infos = inspect_streams_encryption(dl.get_config(), &master.streams).await;
    Ok(LoadedPlaylist {
        master,
        encryption_infos,
    })
}

fn select_default_streams(streams: &[MediaPlaylist]) -> Vec<usize> {
    let mut out = Vec::new();
    for target in [MediaType::Video, MediaType::Audio, MediaType::Subtitles] {
        if let Some(ix) = streams.iter().position(|s| s.media_type == target) {
            out.push(ix);
        }
    }
    for (ix, s) in streams.iter().enumerate() {
        if s.media_type == MediaType::Undefined && !out.contains(&ix) {
            out.push(ix);
        }
    }
    out
}

#[derive(Clone, Debug)]
struct StreamSummary {
    index: usize,
    row_id: SharedString,
    cb_id: SharedString,
    body_id: SharedString,
    media_type: MediaType,
    primary_label: String,
    bandwidth_label: String,
    codecs_label: String,
    extra_label: String,
    segment_count: usize,
    total_duration_secs: f32,
    live: bool,
}

fn summarize_stream(index: usize, s: &MediaPlaylist) -> StreamSummary {
    let primary_label = match s.media_type {
        MediaType::Video => s
            .resolution
            .map(|(w, h)| format!("{w}x{h}"))
            .unwrap_or_else(|| "Video".to_owned()),
        MediaType::Audio | MediaType::Subtitles => {
            s.language.clone().unwrap_or_else(|| "und".to_owned())
        }
        MediaType::Undefined => s.uri.clone(),
    };
    let extra_label = match s.media_type {
        MediaType::Video => fmt_frame_rate(s.frame_rate),
        MediaType::Audio => fmt_channels(s.channels),
        MediaType::Subtitles => Some(s.extension().to_owned()),
        MediaType::Undefined => None,
    }
    .unwrap_or_else(|| "-".to_owned());

    StreamSummary {
        index,
        row_id: SharedString::from(format!("stream-row-{index}-{}", s.id)),
        cb_id: SharedString::from(format!("stream-cb-{index}-{}", s.id)),
        body_id: SharedString::from(format!("stream-body-{index}-{}", s.id)),
        media_type: s.media_type.clone(),
        primary_label,
        bandwidth_label: fmt_bandwidth_kbps(s.bandwidth).unwrap_or_else(|| "-".to_owned()),
        codecs_label: non_empty_str(s.codecs.as_deref())
            .map(str::to_owned)
            .unwrap_or_else(|| "-".to_owned()),
        extra_label,
        segment_count: s.segments.len(),
        total_duration_secs: s.segments.iter().map(|seg| seg.duration).sum(),
        live: s.live,
    }
}

fn format_duration_hms(secs: f32) -> String {
    let (h, m, s) = split_hms(secs.max(0.0).round() as u64);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}
