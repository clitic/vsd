use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::Serialize;
use vsd::playlist::MediaType;

/// Canonical ordering of stream media types across UI tables and ffmpeg muxing.
pub const STREAM_TYPE_ORDER: [MediaType; 4] = [
    MediaType::Video,
    MediaType::Audio,
    MediaType::Subtitles,
    MediaType::Undefined,
];

/// Return the trimmed string slice when it is present and non-empty.
pub fn non_empty_str(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

/// Return an owned trimmed string when `value` is non-empty.
pub fn non_empty_string(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Return the path when it is present and non-empty.
pub fn non_empty_path(path: Option<&Path>) -> Option<&Path> {
    path.filter(|p| !p.as_os_str().is_empty())
}

/// Render an optional path as a display string, defaulting to an empty string.
pub fn opt_path_string(path: Option<&Path>) -> String {
    path.map(|p| p.display().to_string()).unwrap_or_default()
}

/// Return `true` when both an optional URL and optional path are non-empty.
pub fn is_pair_configured(url: Option<&str>, path: Option<&Path>) -> bool {
    non_empty_str(url).is_some() && non_empty_path(path).is_some()
}

/// Split a duration in seconds into `(hours, minutes, seconds)`.
pub fn split_hms(total_secs: u64) -> (u64, u64, u64) {
    (total_secs / 3600, (total_secs % 3600) / 60, total_secs % 60)
}

/// Format a byte count with a space between value and binary unit (e.g. `25.5 MiB`).
pub fn format_bytes(bytes: usize) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;

    let value = bytes as f64;
    if value >= GIB {
        format!("{:.1} GiB", value / GIB)
    } else if value >= MIB {
        format!("{:.1} MiB", value / MIB)
    } else if value >= KIB {
        format!("{:.1} KiB", value / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Atomically serialize `value` as pretty JSON to `path` via a sibling `.tmp` file.
pub fn atomic_write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create folder '{}': {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| format!("Failed to serialize JSON for '{}': {e}", path.display()))?;
    let tmp_path: PathBuf = path.with_extension("json.tmp");
    if fs::write(&tmp_path, &json).is_ok() {
        if fs::rename(&tmp_path, path).is_ok() {
            return Ok(());
        }
        let _ = fs::remove_file(&tmp_path);
    }
    fs::write(path, json).map_err(|e| format!("Failed to write '{}': {e}", path.display()))
}
