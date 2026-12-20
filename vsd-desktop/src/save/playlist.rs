use std::path::PathBuf;

use gpui_kit::SharedString;
use vsd::{
    PlaylistDownloader,
    playlist::{MasterPlaylist, MediaPlaylist, MediaType},
};

use crate::core::{
    drm::{StreamEncryptionInfo, inspect_streams_encryption},
    fmt_bandwidth_kbps, fmt_channels, fmt_frame_rate,
    http::build_http_client,
    non_empty_str,
    settings::{MAX_RETRIES, MAX_THREADS, MIN_RETRIES, MIN_THREADS},
    split_hms,
};

#[derive(Clone, Debug)]
pub(super) struct ParsePlaylistRequest {
    pub input: String,
    pub base_url: Option<String>,
    pub headers: Vec<(String, String)>,
    pub cookies_netscape: Option<String>,
    pub cookies_file: Option<PathBuf>,
    pub proxy: Option<String>,
    pub query: Option<String>,
    pub clip: Option<String>,
    pub retries: u8,
    pub threads: u8,
}

#[derive(Clone, Debug)]
pub(super) struct LoadedPlaylist {
    pub master: MasterPlaylist,
    pub encryption_infos: Vec<StreamEncryptionInfo>,
}

pub(super) async fn parse_and_inspect_playlist(
    req: ParsePlaylistRequest,
) -> Result<LoadedPlaylist, String> {
    let client = build_http_client(
        &req.headers,
        req.cookies_netscape.as_deref(),
        req.cookies_file.as_deref(),
        req.proxy.as_deref(),
    )?;
    let mut dl = PlaylistDownloader::new(&client)
        .retries(req.retries.clamp(MIN_RETRIES, MAX_RETRIES))
        .threads(req.threads.clamp(MIN_THREADS, MAX_THREADS));
    if let Some(base) = non_empty_str(req.base_url.as_deref()) {
        dl = dl.base_url(
            base.parse::<vsd::reqwest::Url>()
                .map_err(|e| format!("Invalid base URL '{base}': {e}"))?,
        );
    }
    if let Some(q) = non_empty_str(req.query.as_deref()) {
        dl = dl.query(q);
    }
    if let Some(clip) = non_empty_str(req.clip.as_deref()) {
        dl = dl.clip(clip).map_err(|e| e.to_string())?;
    }
    let master = dl
        .parse(req.input.trim(), false)
        .await
        .map_err(|e| format!("Failed to parse playlist: {e}"))?;
    let encryption_infos = inspect_streams_encryption(dl.get_config(), &master.streams).await;
    Ok(LoadedPlaylist {
        master,
        encryption_infos,
    })
}

pub(super) fn select_default_streams(streams: &[MediaPlaylist]) -> Vec<usize> {
    let mut out = Vec::new();
    for target in [MediaType::Video, MediaType::Audio, MediaType::Subtitles] {
        if let Some(ix) = streams.iter().position(|s| s.media_type == target) {
            out.push(ix);
        }
    }
    for (ix, s) in streams.iter().enumerate() {
        if s.media_type == MediaType::Undefined && !out.contains(&ix) {
            out.push(ix);
        }
    }
    out
}

#[derive(Clone, Debug)]
pub(super) struct StreamSummary {
    pub index: usize,
    pub row_id: SharedString,
    pub cb_id: SharedString,
    pub body_id: SharedString,
    pub media_type: MediaType,
    pub primary_label: String,
    pub bandwidth_label: String,
    pub codecs_label: String,
    pub extra_label: String,
    pub segment_count: usize,
    pub total_duration_secs: f32,
    pub live: bool,
}

pub(super) fn summarize_stream(index: usize, s: &MediaPlaylist) -> StreamSummary {
    let primary_label = match s.media_type {
        MediaType::Video => s
            .resolution
            .map(|(w, h)| format!("{w}x{h}"))
            .unwrap_or_else(|| "Video".to_owned()),
        MediaType::Audio | MediaType::Subtitles => {
            s.language.clone().unwrap_or_else(|| "und".to_owned())
        }
        MediaType::Undefined => s.uri.clone(),
    };
    let extra_label = match s.media_type {
        MediaType::Video => fmt_frame_rate(s.frame_rate),
        MediaType::Audio => fmt_channels(s.channels),
        MediaType::Subtitles => Some(s.extension().to_owned()),
        MediaType::Undefined => None,
    }
    .unwrap_or_else(|| "-".to_owned());

    StreamSummary {
        index,
        row_id: SharedString::from(format!("stream-row-{index}-{}", s.id)),
        cb_id: SharedString::from(format!("stream-cb-{index}-{}", s.id)),
        body_id: SharedString::from(format!("stream-body-{index}-{}", s.id)),
        media_type: s.media_type.clone(),
        primary_label,
        bandwidth_label: fmt_bandwidth_kbps(s.bandwidth).unwrap_or_else(|| "-".to_owned()),
        codecs_label: non_empty_str(s.codecs.as_deref())
            .map(str::to_owned)
            .unwrap_or_else(|| "-".to_owned()),
        extra_label,
        segment_count: s.segments.len(),
        total_duration_secs: s.segments.iter().map(|seg| seg.duration).sum(),
        live: s.live,
    }
}

pub(super) fn format_duration_hms(secs: f32) -> String {
    let (h, m, s) = split_hms(secs.max(0.0).round() as u64);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}
