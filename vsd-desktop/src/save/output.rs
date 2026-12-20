use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement, Styled, Window,
    assets::IconName as LucideIcon,
    component::{
        Disableable as _, Icon, Sizable as _, Size,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        group_box::{GroupBox, GroupBoxVariants as _},
        h_flex,
        input::Input,
        switch::Switch,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use super::SaveView;
use crate::{
    core::{
        drm::can_start_decrypted_download,
        muxer::{
            MuxPlan, compute_selection_hash, default_container_ext, evaluate_mux_plan,
            format_download_target, validate_custom_output_filename,
        },
        settings::{SettingsGlobal, active_language},
    },
    i18n,
    ui::widgets::{card_enter, card_title},
};

#[derive(Default)]
pub(super) struct OutputState {
    mux_possible: bool,
    mux_plan: Option<MuxPlan>,
    ext_error: Option<String>,
    decrypt_conflict: Option<String>,
    encrypted_conflict: Option<String>,
}

impl SaveView {
    pub(super) fn sync_default_output_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                    _ => i18n::save::select_stream_hint(active_language(cx)).to_owned(),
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

    pub(super) fn refresh_output_state(&mut self, cx: &App) {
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

    pub(super) fn render_output_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.loaded.as_ref()?;
        let l = active_language(cx);

        let has_selection = !self.selected_indices.is_empty();
        let show_dl_encrypted_btn = self.encryption_summary.any_encrypted && has_selection;
        let can_download = has_selection
            && can_start_decrypted_download(
                &self.encryption_summary,
                self.manual_keys_result.as_ref(),
            );

        let state = &self.output_state;
        let will_mux = state.mux_plan.as_ref().is_some_and(MuxPlan::will_mux);
        let headers_invalid = self.headers_error.is_some();
        let enc_blocked =
            show_dl_encrypted_btn && (headers_invalid || state.encrypted_conflict.is_some());
        let can_start_download = !headers_invalid
            && can_download
            && state.ext_error.is_none()
            && state.decrypt_conflict.is_none();

        let mode_tag: Option<AnyElement> = state.mux_plan.as_ref().map(|plan| {
            let label = match plan {
                MuxPlan::Mux { container_ext, .. } => container_ext.to_ascii_uppercase(),
                MuxPlan::NoMux => i18n::common::unmuxed(l).to_owned(),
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
                    .accessibility_label(i18n::save::reset_filename_a11y(l))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.output_user_edited = false;
                        this.stashed_output_name = None;
                        this.sync_default_output_name(window, cx);
                        cx.notify();
                    })),
            );
        }

        let output_block = v_flex()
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
                            .child(card_title(i18n::save::output_title(l), cx))
                            .when_some(mode_tag, |el, tag| el.child(tag)),
                    )
                    .child(
                        div().flex_shrink_0().child(
                            Switch::new("opt-merge")
                                .checked(self.merge && state.mux_possible)
                                .disabled(!state.mux_possible)
                                .accessibility_label(i18n::save::mux_streams_a11y(l))
                                .on_change(cx.listener(|this, checked: &bool, window, cx| {
                                    this.merge = *checked;
                                    this.sync_default_output_name(window, cx);
                                    cx.notify();
                                })),
                        ),
                    ),
            )
            .child(div().w_full().min_w_0().child(filename_input))
            .when_some(state.ext_error.as_ref(), |el, err| {
                el.child(Alert::error("output-ext-error", err.clone()).with_size(Size::Small))
            })
            .when(!self.ffmpeg_available, |el| {
                el.child(
                    Alert::warning("output-ffmpeg-warning", i18n::save::ffmpeg_unavailable(l))
                        .with_size(Size::Small),
                )
            })
            .when_some(state.decrypt_conflict.as_ref(), |el, conflict| {
                el.child(
                    Alert::warning("output-conflict-alert", conflict.clone())
                        .with_size(Size::Small),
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
                                .label(i18n::save::download_encrypted(l))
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
                            .label(i18n::save::start_download(l))
                            .disabled(!can_start_download)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_download_clicked(true, window, cx);
                            })),
                    ),
            );

        let box_el = GroupBox::new().fill().child(output_block);
        Some(card_enter(box_el, "save-output-card", cx))
    }
}
