pub mod capture;
pub mod downloads;
pub mod drm;
pub mod http;
pub mod license;
pub mod muxer;
pub mod playlist;
pub mod settings;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::Serialize;
use vsd::{
    playlist::{MediaPlaylist, MediaType},
    reqwest::Url,
    tokio::runtime::{Builder as RuntimeBuilder, Runtime},
};

pub const STREAM_TYPE_ORDER: [MediaType; 4] = [
    MediaType::Video,
    MediaType::Audio,
    MediaType::Subtitles,
    MediaType::Undefined,
];

pub fn build_runtime() -> Arc<Runtime> {
    Arc::new(
        RuntimeBuilder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to start Tokio runtime"),
    )
}

pub fn validate_url(raw: &str, label: &str) -> Result<(), String> {
    Url::parse(raw)
        .map(|_| ())
        .map_err(|e| format!("Invalid {label}: {e}"))
}

pub fn clamp_u8(raw: &str, min: u8, max: u8) -> Option<u8> {
    raw.parse::<f64>()
        .ok()
        .map(|v| v.round().clamp(f64::from(min), f64::from(max)) as u8)
}

pub fn parse_author(authors: &str) -> Option<(&str, &str, &str)> {
    let (name, rest) = authors.split_once('<')?;
    let (email, tail) = rest.split_once('>')?;
    Some((name.trim(), email.trim(), tail))
}

pub fn is_dir(path: &Path) -> bool {
    path.is_dir()
}

pub fn short_id_hash(value: &str) -> String {
    blake3::hash(value.as_bytes()).to_hex()[..12].to_owned()
}

pub fn non_empty_str(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

pub fn non_empty_string(value: &str) -> Option<String> {
    non_empty_str(Some(value)).map(str::to_owned)
}

pub fn non_empty_path(path: Option<&Path>) -> Option<&Path> {
    path.filter(|p| !p.as_os_str().is_empty())
}

pub fn opt_path_string(path: Option<&Path>) -> String {
    path.map(|p| p.display().to_string()).unwrap_or_default()
}

pub fn split_hms(total_secs: u64) -> (u64, u64, u64) {
    (total_secs / 3600, (total_secs % 3600) / 60, total_secs % 60)
}

pub fn format_bytes(bytes: usize) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let v = bytes as f64;
    if v >= GIB {
        format!("{:.1} GiB", v / GIB)
    } else if v >= MIB {
        format!("{:.1} MiB", v / MIB)
    } else if v >= KIB {
        format!("{:.1} KiB", v / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub fn atomic_write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create folder '{}': {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| format!("Failed to serialize JSON for '{}': {e}", path.display()))?;
    let tmp: PathBuf = path.with_extension("json.tmp");
    if fs::write(&tmp, &json).is_ok() {
        if fs::rename(&tmp, path).is_ok() {
            return Ok(());
        }
        let _ = fs::remove_file(&tmp);
    }
    fs::write(path, json).map_err(|e| format!("Failed to write '{}': {e}", path.display()))
}

pub fn fmt_bandwidth_kbps(bw: Option<u64>) -> Option<String> {
    bw.map(|b| b / 1000)
        .filter(|k| *k > 0)
        .map(|k| format!("{k} kbps"))
}

pub fn fmt_frame_rate(fps: Option<f32>) -> Option<String> {
    fps.filter(|v| *v > 0.0).map(|v| format!("{v:.0} fps"))
}

pub fn fmt_channels(ch: Option<f32>) -> Option<String> {
    ch.filter(|v| *v > 0.0).map(|v| format!("{v} ch"))
}

pub fn format_stream_label(s: &MediaPlaylist) -> String {
    let res = s.resolution.map(|(w, h)| format!("{w}x{h}"));
    let lang = non_empty_str(s.language.as_deref()).map(str::to_owned);
    let bw = fmt_bandwidth_kbps(s.bandwidth);
    let codec = non_empty_str(s.codecs.as_deref()).map(str::to_owned);
    let (kind, extra): (&str, Vec<Option<String>>) = match s.media_type {
        MediaType::Video => ("video", vec![res, bw, codec, fmt_frame_rate(s.frame_rate)]),
        MediaType::Audio => ("audio", vec![lang, bw, codec, fmt_channels(s.channels)]),
        MediaType::Subtitles => (
            "subtitles",
            vec![
                lang,
                bw,
                codec.or_else(|| non_empty_str(Some(s.extension())).map(str::to_owned)),
            ],
        ),
        MediaType::Undefined => (
            "other",
            vec![
                lang,
                res,
                bw,
                codec,
                non_empty_str(Some(&s.uri)).map(str::to_owned),
            ],
        ),
    };
    std::iter::once(kind.to_owned())
        .chain(extra.into_iter().flatten())
        .collect::<Vec<_>>()
        .join(" \u{00b7} ")
}
