use gpui_kit::{
    App, Hsla,
    component::{Colorize as _, Theme, ThemeColor, ThemeMode},
    rgb, transparent_black,
};

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

/// Build the full Dracula `ThemeColor` palette directly in code without JSON.
pub fn dracula_colors() -> ThemeColor {
    let mut colors = *ThemeColor::dark();

    let bg = hex(0x282a36);
    let chrome = hex(0x21222c);
    let surface = hex(0x313442);
    let alt_row = hex(0x2d303d);
    let muted_bg = hex(0x3a3e50);
    let current_line = hex(0x44475a);
    let current_line_active = hex(0x4d5066);
    let comment = hex(0x6272a4);
    let fg = hex(0xf8f8f2);
    let white = hex(0xffffff);
    let muted_fg = hex(0x9ea8d1);
    let overlay = hex(0x191a21).alpha(0.7);
    let skeleton = hex(0x383a4d);

    let purple = hex(0xbd93f9);
    let purple_hover = hex(0xcaa9fa);
    let purple_active = hex(0xab7df6);

    let cyan = hex(0x8be9fd);
    let cyan_light = hex(0xa4f0fe);
    let cyan_active = hex(0x6be1fb);

    let green = hex(0x50fa7b);
    let green_light = hex(0x69fb8f);
    let green_active = hex(0x38f567);

    let orange = hex(0xffb86c);
    let orange_light = hex(0xffc68a);
    let orange_active = hex(0xffa94d);

    let red = hex(0xff5555);
    let red_light = hex(0xff6e6e);
    let red_active = hex(0xf03e3e);

    let yellow = hex(0xf1fa8c);
    let yellow_light = hex(0xf5fcab);

    let pink = hex(0xff79c6);
    let pink_light = hex(0xff92d0);

    let transparent = transparent_black();

    // Core surfaces & borders
    colors.background = bg;
    colors.foreground = fg;
    colors.border = current_line;
    colors.input = hex(0x565a72);
    colors.ring = purple;
    colors.caret = purple;
    colors.selection = comment.alpha(0.3);
    colors.drag_border = purple;
    colors.drop_target = purple.alpha(0.15);
    colors.overlay = overlay;
    colors.window_border = current_line;
    colors.group_box = surface;
    colors.group_box_foreground = fg;
    colors.popover = chrome;
    colors.popover_foreground = fg;
    colors.accordion = muted_bg;
    colors.skeleton = skeleton;
    colors.description_list_label = muted_bg;
    colors.description_list_label_foreground = muted_fg;

    // Accent, muted & secondary
    colors.accent = current_line;
    colors.accent_foreground = fg;
    colors.muted = muted_bg;
    colors.muted_foreground = muted_fg;
    colors.secondary = muted_bg;
    colors.secondary_hover = current_line;
    colors.secondary_active = current_line_active;
    colors.secondary_foreground = fg;

    // Primary & buttons
    colors.primary = purple;
    colors.primary_hover = purple_hover;
    colors.primary_active = purple_active;
    colors.primary_foreground = white;

    colors.button = current_line.mix_oklab(transparent, 0.3);
    colors.button_hover = current_line.mix_oklab(transparent, 0.5);
    colors.button_active = current_line.mix_oklab(transparent, 0.7);
    colors.button_foreground = fg;

    colors.button_primary = purple;
    colors.button_primary_hover = purple_hover;
    colors.button_primary_active = purple_active;
    colors.button_primary_foreground = white;

    colors.button_secondary = muted_bg;
    colors.button_secondary_hover = current_line;
    colors.button_secondary_active = current_line_active;
    colors.button_secondary_foreground = fg;

    // Semantic statuses & variant buttons
    colors.info = cyan;
    colors.info_hover = cyan_light;
    colors.info_active = cyan_active;
    colors.info_foreground = bg;
    colors.button_info = cyan.mix_oklab(transparent, 0.2);
    colors.button_info_hover = cyan.mix_oklab(transparent, 0.3);
    colors.button_info_active = cyan.mix_oklab(transparent, 0.4);
    colors.button_info_foreground = cyan;

    colors.success = green;
    colors.success_hover = green_light;
    colors.success_active = green_active;
    colors.success_foreground = bg;
    colors.button_success = green.mix_oklab(transparent, 0.2);
    colors.button_success_hover = green.mix_oklab(transparent, 0.3);
    colors.button_success_active = green.mix_oklab(transparent, 0.4);
    colors.button_success_foreground = green;

    colors.warning = orange;
    colors.warning_hover = orange_light;
    colors.warning_active = orange_active;
    colors.warning_foreground = bg;
    colors.button_warning = orange.mix_oklab(transparent, 0.2);
    colors.button_warning_hover = orange.mix_oklab(transparent, 0.3);
    colors.button_warning_active = orange.mix_oklab(transparent, 0.4);
    colors.button_warning_foreground = orange;

    colors.danger = red;
    colors.danger_hover = red_light;
    colors.danger_active = red_active;
    colors.danger_foreground = white;
    colors.button_danger = red.mix_oklab(transparent, 0.2);
    colors.button_danger_hover = red.mix_oklab(transparent, 0.3);
    colors.button_danger_active = red.mix_oklab(transparent, 0.4);
    colors.button_danger_foreground = red;

    // Links & shell chrome
    colors.link = purple;
    colors.link_hover = purple_hover;
    colors.link_active = purple_active;

    colors.sidebar = chrome;
    colors.sidebar_foreground = fg;
    colors.sidebar_border = current_line;
    colors.sidebar_accent = current_line;
    colors.sidebar_accent_foreground = fg;
    colors.sidebar_primary = purple;
    colors.sidebar_primary_foreground = white;

    colors.title_bar = chrome;
    colors.title_bar_border = current_line;
    colors.status_bar = chrome;
    colors.status_bar_border = current_line;

    // Controls, tables & lists
    colors.tab = transparent;
    colors.tab_active = bg;
    colors.tab_active_foreground = fg;
    colors.tab_bar = muted_bg;
    colors.tab_bar_segmented = muted_bg;
    colors.tab_foreground = muted_fg;

    colors.switch = current_line;
    colors.switch_thumb = fg;
    colors.progress_bar = purple;
    colors.slider_bar = purple;
    colors.slider_thumb = fg;
    colors.scrollbar = muted_bg;
    colors.scrollbar_thumb = current_line;
    colors.scrollbar_thumb_hover = comment;

    colors.table = bg;
    colors.table_active = purple.alpha(0.14);
    colors.table_active_border = purple;
    colors.table_even = alt_row;
    colors.table_head = muted_bg;
    colors.table_head_foreground = fg;
    colors.table_foot = muted_bg;
    colors.table_foot_foreground = muted_fg;
    colors.table_hover = current_line.alpha(0.35);
    colors.table_row_border = current_line;

    colors.list = bg;
    colors.list_active = purple.alpha(0.14);
    colors.list_active_border = purple;
    colors.list_even = alt_row;
    colors.list_head = muted_bg;
    colors.list_hover = current_line.alpha(0.35);
    colors.list_highlight_foreground = fg;

    // Base palette & charts
    colors.red = red;
    colors.red_light = red_light;
    colors.green = green;
    colors.green_light = green_light;
    colors.blue = purple;
    colors.blue_light = purple_hover;
    colors.yellow = yellow;
    colors.yellow_light = yellow_light;
    colors.magenta = pink;
    colors.magenta_light = pink_light;
    colors.cyan = cyan;
    colors.cyan_light = cyan_light;

    colors.chart_1 = purple;
    colors.chart_2 = cyan;
    colors.chart_3 = green;
    colors.chart_4 = pink;
    colors.chart_5 = orange;
    colors.chart_bullish = green;
    colors.chart_bearish = red;
    colors.chart_grid = current_line.alpha(0.6);

    colors
}

/// Apply the fixed Dracula theme natively via GPUI Kit's dark mode and `ThemeColor`.
pub fn apply_dracula_theme(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.colors = dracula_colors();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dracula_palette_uses_official_dracula_colors() {
        let colors = dracula_colors();
        assert_eq!(colors.background, hex(0x282a36));
        assert_eq!(colors.foreground, hex(0xf8f8f2));
        assert_eq!(colors.primary, hex(0xbd93f9));
        assert_eq!(colors.primary_foreground, hex(0xffffff));
        assert_eq!(colors.button_primary_foreground, hex(0xffffff));
        assert_eq!(colors.link, hex(0xbd93f9));
    }
}
