#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;
mod i18n;
mod ui;

use std::rc::Rc;

use gpui_kit::{
    AppContext as _, Bounds, TaskExt as _, WindowBounds, WindowOptions,
    component::{Theme, ThemeConfig, TitleBar},
    px, size,
};

use crate::{
    core::settings::{SettingsGlobal, load_settings},
    ui::app::VsdApp,
};

fn main() {
    let settings = load_settings();

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_global(SettingsGlobal(settings));

            let config: ThemeConfig = serde_json::from_str(include_str!("ui/dracula.json"))
                .expect("failed to parse dracula.json");
            let config = Rc::new(config);
            Theme::update(cx, |theme| theme.apply_config(&config));

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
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
