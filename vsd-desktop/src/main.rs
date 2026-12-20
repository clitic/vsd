#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod core;
mod i18n;
mod pages;
mod ui;

use gpui_kit::{
    AppContext as _, Bounds, Hsla, TaskExt as _, WindowBounds, WindowOptions,
    component::{Colorize as _, Theme, ThemeColor, ThemeMode, TitleBar},
    px, rgb, size, transparent_black,
};

use crate::{
    app::VsdApp,
    core::settings::{SettingsGlobal, load_settings},
};

fn main() {
    let settings = load_settings();

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_global(SettingsGlobal(settings));

            let hex = |v: u32| -> Hsla { rgb(v).into() };
            let mut c = *ThemeColor::dark();
    let (bg, chrome, surface, alt_row) =
        (hex(0x282a36), hex(0x21222c), hex(0x313442), hex(0x2d303d));
    let (muted, line, line_active, comment) =
        (hex(0x3a3e50), hex(0x44475a), hex(0x4d5066), hex(0x6272a4));
    let (fg, white, muted_fg, trans) = (
        hex(0xf8f8f2),
        hex(0xffffff),
        hex(0x9ea8d1),
        transparent_black(),
    );
    let (purple, purple_h, purple_a) = (hex(0xbd93f9), hex(0xcaa9fa), hex(0xab7df6));
    let (cyan, green, orange, red, yellow, pink) = (
        hex(0x8be9fd),
        hex(0x50fa7b),
        hex(0xffb86c),
        hex(0xff5555),
        hex(0xf1fa8c),
        hex(0xff79c6),
    );

    c.background = bg;
    c.foreground = fg;
    c.border = line;
    c.input = hex(0x565a72);
    c.ring = purple;
    c.caret = purple;
    c.selection = comment.alpha(0.3);
    c.drag_border = purple;
    c.drop_target = purple.alpha(0.15);
    c.overlay = hex(0x191a21).alpha(0.7);
    c.window_border = line;
    c.group_box = surface;
    c.group_box_foreground = fg;
    c.popover = chrome;
    c.popover_foreground = fg;
    c.accordion = muted;
    c.skeleton = hex(0x383a4d);
    c.description_list_label = muted;
    c.description_list_label_foreground = muted_fg;
    c.accent = line;
    c.accent_foreground = fg;
    c.muted = muted;
    c.muted_foreground = muted_fg;
    c.secondary = muted;
    c.secondary_hover = line;
    c.secondary_active = line_active;
    c.secondary_foreground = fg;
    c.primary = purple;
    c.primary_hover = purple_h;
    c.primary_active = purple_a;
    c.primary_foreground = white;
    c.button = line.mix_oklab(trans, 0.3);
    c.button_hover = line.mix_oklab(trans, 0.5);
    c.button_active = line.mix_oklab(trans, 0.7);
    c.button_foreground = fg;
    c.button_primary = purple;
    c.button_primary_hover = purple_h;
    c.button_primary_active = purple_a;
    c.button_primary_foreground = white;
    c.button_secondary = muted;
    c.button_secondary_hover = line;
    c.button_secondary_active = line_active;
    c.button_secondary_foreground = fg;
    macro_rules! status_color {
        ($base:ident, $hov:ident, $act:ident, $fg_f:ident, $btn:ident, $btn_h:ident, $btn_a:ident, $btn_fg:ident, $col:expr, $ch:expr, $ca:expr, $text:expr) => {
            c.$base = $col;
            c.$hov = $ch;
            c.$act = $ca;
            c.$fg_f = $text;
            c.$btn = $col.mix_oklab(trans, 0.2);
            c.$btn_h = $col.mix_oklab(trans, 0.3);
            c.$btn_a = $col.mix_oklab(trans, 0.4);
            c.$btn_fg = $col;
        };
    }
    status_color!(
        info,
        info_hover,
        info_active,
        info_foreground,
        button_info,
        button_info_hover,
        button_info_active,
        button_info_foreground,
        cyan,
        hex(0xa4f0fe),
        hex(0x6be1fb),
        bg
    );
    status_color!(
        success,
        success_hover,
        success_active,
        success_foreground,
        button_success,
        button_success_hover,
        button_success_active,
        button_success_foreground,
        green,
        hex(0x69fb8f),
        hex(0x38f567),
        bg
    );
    status_color!(
        warning,
        warning_hover,
        warning_active,
        warning_foreground,
        button_warning,
        button_warning_hover,
        button_warning_active,
        button_warning_foreground,
        orange,
        hex(0xffc68a),
        hex(0xffa94d),
        bg
    );
    status_color!(
        danger,
        danger_hover,
        danger_active,
        danger_foreground,
        button_danger,
        button_danger_hover,
        button_danger_active,
        button_danger_foreground,
        red,
        hex(0xff6e6e),
        hex(0xf03e3e),
        white
    );
    c.link = purple;
    c.link_hover = purple_h;
    c.link_active = purple_a;
    c.sidebar = chrome;
    c.sidebar_foreground = fg;
    c.sidebar_border = line;
    c.sidebar_accent = line;
    c.sidebar_accent_foreground = fg;
    c.sidebar_primary = purple;
    c.sidebar_primary_foreground = white;
    c.title_bar = chrome;
    c.title_bar_border = line;
    c.status_bar = chrome;
    c.status_bar_border = line;
    c.tab = trans;
    c.tab_active = bg;
    c.tab_active_foreground = fg;
    c.tab_bar = muted;
    c.tab_bar_segmented = muted;
    c.tab_foreground = muted_fg;
    c.switch = line;
    c.switch_thumb = fg;
    c.progress_bar = purple;
    c.slider_bar = purple;
    c.slider_thumb = fg;
    c.scrollbar = muted;
    c.scrollbar_thumb = line;
    c.scrollbar_thumb_hover = comment;
    c.table = bg;
    c.table_active = purple.alpha(0.14);
    c.table_active_border = purple;
    c.table_even = alt_row;
    c.table_head = muted;
    c.table_head_foreground = fg;
    c.table_foot = muted;
    c.table_foot_foreground = muted_fg;
    c.table_hover = line.alpha(0.35);
    c.table_row_border = line;
    c.list = bg;
    c.list_active = purple.alpha(0.14);
    c.list_active_border = purple;
    c.list_even = alt_row;
    c.list_head = muted;
    c.list_hover = line.alpha(0.35);
    c.list_highlight_foreground = fg;
    c.red = red;
    c.red_light = hex(0xff6e6e);
    c.green = green;
    c.green_light = hex(0x69fb8f);
    c.blue = purple;
    c.blue_light = purple_h;
    c.yellow = yellow;
    c.yellow_light = hex(0xf5fcab);
    c.magenta = pink;
    c.magenta_light = hex(0xff92d0);
    c.cyan = cyan;
    c.cyan_light = hex(0xa4f0fe);
    c.chart_1 = purple;
    c.chart_2 = cyan;
    c.chart_3 = green;
    c.chart_4 = pink;
    c.chart_5 = orange;
    c.chart_bullish = green;
    c.chart_bearish = red;
    c.chart_grid = line.alpha(0.6);

    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| theme.colors = c);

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
