use vsd::playlist::{ClipRange, KeyMethod, MasterPlaylist, MediaPlaylist, MediaType};

/// Selects default stream indices matching `vsd`'s `"b+s+allund"` rule:
/// first video, first audio, first subtitles, and all undefined streams.
pub fn select_default_streams(streams: &[MediaPlaylist]) -> Vec<usize> {
    let mut selected = Vec::new();
    for target in [MediaType::Video, MediaType::Audio, MediaType::Subtitles] {
        if let Some(ix) = streams.iter().position(|s| s.media_type == target) {
            selected.push(ix);
        }
    }
    for (ix, s) in streams.iter().enumerate() {
        if s.media_type == MediaType::Undefined && !selected.contains(&ix) {
            selected.push(ix);
        }
    }
    selected
}

/// Applies a clip specification (`START` or `START-END`) to a cloned playlist.
#[allow(dead_code)]
pub fn apply_clip_to_playlist(mp: &mut MasterPlaylist, clip_spec: &str) -> Result<(), String> {
    let trimmed = clip_spec.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let clip = ClipRange::new(trimmed).map_err(|e| e.to_string())?;
    mp.clip_streams(&clip);
    Ok(())
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct StreamSummary {
    pub index: usize,
    pub id: String,
    pub media_type: MediaType,
    pub primary_label: String,
    pub bandwidth_label: String,
    pub codecs_label: String,
    pub extra_label: String,
    pub segment_count: usize,
    pub total_duration_secs: f32,
    pub live: bool,
    pub encryption: KeyMethod,
}

fn non_empty_trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn fmt_bandwidth_kbps(bandwidth: Option<u64>) -> Option<String> {
    bandwidth.and_then(|b| {
        let kbps = b / 1000;
        (kbps > 0).then(|| format!("{kbps} kbps"))
    })
}

fn fmt_frame_rate(frame_rate: Option<f32>) -> Option<String> {
    frame_rate
        .filter(|fps| *fps > 0.0)
        .map(|fps| format!("{fps:.0} fps"))
}

fn fmt_channels(channels: Option<f32>) -> Option<String> {
    channels.filter(|ch| *ch > 0.0).map(|ch| format!("{ch} ch"))
}

/// Formats a middot-separated stream summary for download rows and per-stream progress bars.
pub fn format_stream_label(stream: &MediaPlaylist) -> String {
    let resolution = stream.resolution.map(|(w, h)| format!("{w}x{h}"));
    let language = non_empty_trimmed(stream.language.as_deref());
    let bandwidth = fmt_bandwidth_kbps(stream.bandwidth);
    let codec = non_empty_trimmed(stream.codecs.as_deref());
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
            let format = codec.or_else(|| non_empty_trimmed(Some(stream.extension())));
            parts.extend([language, bandwidth, format].into_iter().flatten());
        }
        MediaType::Undefined => {
            parts.push("other".to_owned());
            let uri = non_empty_trimmed(Some(stream.uri.as_str()));
            parts.extend(
                [language, resolution, bandwidth, codec, uri]
                    .into_iter()
                    .flatten(),
            );
        }
    }

    parts.join(" \u{00b7} ")
}

pub fn summarize_stream(index: usize, stream: &MediaPlaylist) -> StreamSummary {
    let primary_label = match stream.media_type {
        MediaType::Video => stream
            .resolution
            .map(|(w, h)| format!("{w}x{h}"))
            .unwrap_or_else(|| "Video".to_owned()),
        MediaType::Audio | MediaType::Subtitles => {
            stream.language.clone().unwrap_or_else(|| "und".to_owned())
        }
        MediaType::Undefined => stream.uri.clone(),
    };

    let bandwidth_label = fmt_bandwidth_kbps(stream.bandwidth).unwrap_or_else(|| "-".to_owned());

    let codecs_label =
        non_empty_trimmed(stream.codecs.as_deref()).unwrap_or_else(|| "-".to_owned());

    let extra_label = match stream.media_type {
        MediaType::Video => fmt_frame_rate(stream.frame_rate).unwrap_or_else(|| "-".to_owned()),
        MediaType::Audio => fmt_channels(stream.channels).unwrap_or_else(|| "-".to_owned()),
        MediaType::Subtitles => stream.extension().to_owned(),
        MediaType::Undefined => "-".to_owned(),
    };

    let encryption = stream
        .segments
        .first()
        .and_then(|s| s.key.as_ref().map(|k| k.method.clone()))
        .unwrap_or_default();

    let total_duration_secs: f32 = stream.segments.iter().map(|s| s.duration).sum();

    StreamSummary {
        index,
        id: stream.id.clone(),
        media_type: stream.media_type.clone(),
        primary_label,
        bandwidth_label,
        codecs_label,
        extra_label,
        segment_count: stream.segments.len(),
        total_duration_secs,
        live: stream.live,
        encryption,
    }
}

pub fn format_duration_hms(secs: f32) -> String {
    let total = secs.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}
