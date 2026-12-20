#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod app;
mod capture;
mod core;
mod downloads;
mod i18n;
mod license;
mod save;
mod settings;
mod ui;

use gpui_kit::{
    AppContext as _, TaskExt as _, WindowBounds, WindowOptions, component::TitleBar, px, size,
};

use crate::{
    app::VsdApp,
    core::settings::{SettingsGlobal, load_settings},
    ui::theme::apply_dracula_theme,
};

fn main() {
    let settings = load_settings();

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_global(SettingsGlobal(settings));
            apply_dracula_theme(cx);

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                    None,
                    size(px(1180.), px(780.)),
                    cx,
                ))),
                window_min_size: Some(size(px(960.), px(640.))),
                ..TitleBar::window_options()
            };

            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| VsdApp::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}
