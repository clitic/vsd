use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, Styled,
    assets::IconName as LucideIcon,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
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
use vsd::playlist::MediaPlaylist;

use super::SaveView;
use crate::{
    drm::can_start_decrypted_download,
    motion::card_enter,
    muxer::{MuxPlan, default_container_ext, validate_custom_output_filename},
    settings::{SettingsGlobal, parse_headers_lines},
};

impl SaveView {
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
        let will_mux = mux_plan.as_ref().is_some_and(MuxPlan::will_mux);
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
                    .check_download_conflict(selected, &MuxPlan::NoMux, &download_dir)
                    .is_some());
        let can_start_download =
            !headers_invalid && can_download && output_ext_error.is_none() && conflict.is_none();

        let mode_tag: Option<AnyElement> = mux_plan.as_ref().map(|plan| {
            let label = match plan {
                MuxPlan::Mux { container_ext, .. } => container_ext.to_ascii_uppercase(),
                MuxPlan::NoMux => "Unmuxed".to_owned(),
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

    pub(super) fn render_output_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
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
