use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, Styled,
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
    drm::can_start_decrypted_download,
    i18n::{self, lang},
    motion::card_enter,
    muxer::MuxPlan,
    widgets::card_title,
};

impl SaveView {
    pub(super) fn render_output_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.loaded.as_ref()?;
        let l = lang(cx);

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
                MuxPlan::NoMux => i18n::unmuxed(l).to_owned(),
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
                    .accessibility_label(i18n::save_reset_filename_a11y(l))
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
                            .child(card_title(i18n::save_output_title(l), cx))
                            .when_some(mode_tag, |el, tag| el.child(tag)),
                    )
                    .child(
                        div().flex_shrink_0().child(
                            Switch::new("opt-merge")
                                .checked(self.merge && state.mux_possible)
                                .disabled(!state.mux_possible)
                                .accessibility_label(i18n::save_mux_streams_a11y(l))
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
                    Alert::warning("output-ffmpeg-warning", i18n::save_ffmpeg_unavailable(l))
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
                                .label(i18n::save_download_encrypted(l))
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
                            .label(i18n::save_start_download(l))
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
