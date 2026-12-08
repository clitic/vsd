pub mod app;
pub mod dracula;
pub mod motion;
pub mod views;

pub use dracula::apply_dracula_theme;

use gpui_kit::{App, Global};

use crate::logic::settings::{AppSettings, save_settings};

/// Application settings stored in GPUI global state so views and the Settings
/// screen stay synchronized without tight coupling.
pub struct SettingsGlobal(pub AppSettings);

impl Global for SettingsGlobal {}

/// Update `SettingsGlobal` and persist settings to disk.
pub fn update_and_save_settings<F>(cx: &mut App, mutate: F) -> Result<(), String>
where
    F: FnOnce(&mut AppSettings),
{
    let mut updated = cx.global::<SettingsGlobal>().0.clone();
    mutate(&mut updated);
    if updated == cx.global::<SettingsGlobal>().0 {
        return Ok(());
    }
    let save_res = save_settings(&updated);
    cx.global_mut::<SettingsGlobal>().0 = updated;
    save_res
}
