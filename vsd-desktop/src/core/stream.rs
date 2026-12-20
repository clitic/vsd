use vsd::playlist::{MediaPlaylist, MediaType};

use super::util::non_empty_str;
use crate::i18n::{self, Language};

/// Canonical ordering of stream media types across UI tables and ffmpeg muxing.
pub const STREAM_TYPE_ORDER: [MediaType; 4] = [
    MediaType::Video,
    MediaType::Audio,
    MediaType::Subtitles,
    MediaType::Undefined,
];

/// Format a localized media group header such as `Video (3)`.
pub fn format_media_group(l: Language, media_type: &MediaType, count: usize) -> String {
    let label = match media_type {
        MediaType::Video => i18n::save::media_video(l),
        MediaType::Audio => i18n::save::media_audio(l),
        MediaType::Subtitles => i18n::save::media_subtitles(l),
        MediaType::Undefined => i18n::save::media_other(l),
    };
    format!("{label} ({count})")
}

pub fn fmt_bandwidth_kbps(bandwidth: Option<u64>) -> Option<String> {
    bandwidth.and_then(|b| {
        let kbps = b / 1000;
        (kbps > 0).then(|| format!("{kbps} kbps"))
    })
}

pub fn fmt_frame_rate(frame_rate: Option<f32>) -> Option<String> {
    frame_rate
        .filter(|fps| *fps > 0.0)
        .map(|fps| format!("{fps:.0} fps"))
}

pub fn fmt_channels(channels: Option<f32>) -> Option<String> {
    channels.filter(|ch| *ch > 0.0).map(|ch| format!("{ch} ch"))
}

/// Format a middot-separated stream summary for download rows and per-stream progress bars.
pub fn format_stream_label(stream: &MediaPlaylist) -> String {
    let resolution = stream.resolution.map(|(w, h)| format!("{w}x{h}"));
    let language = non_empty_str(stream.language.as_deref()).map(str::to_owned);
    let bandwidth = fmt_bandwidth_kbps(stream.bandwidth);
    let codec = non_empty_str(stream.codecs.as_deref()).map(str::to_owned);
    let fps = fmt_frame_rate(stream.frame_rate);
    let channels = fmt_channels(stream.channels);

    let mut parts: Vec<String> = Vec::with_capacity(5);
    match stream.media_type {
        MediaType::Video => {
            parts.push("video".to_owned());
            parts.extend([resolution, bandwidth, codec, fps].into_iter().flatten());
        }
        MediaType::Audio => {
            parts.push("audio".to_owned());
            parts.extend([language, bandwidth, codec, channels].into_iter().flatten());
        }
        MediaType::Subtitles => {
            parts.push("subtitles".to_owned());
            let format =
                codec.or_else(|| non_empty_str(Some(stream.extension())).map(str::to_owned));
            parts.extend([language, bandwidth, format].into_iter().flatten());
        }
        MediaType::Undefined => {
            parts.push("other".to_owned());
            let uri = non_empty_str(Some(stream.uri.as_str())).map(str::to_owned);
            parts.extend(
                [language, resolution, bandwidth, codec, uri]
                    .into_iter()
                    .flatten(),
            );
        }
    }

    parts.join(" \u{00b7} ")
}
