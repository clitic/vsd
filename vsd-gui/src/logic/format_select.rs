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

pub fn summarize_stream(index: usize, stream: &MediaPlaylist) -> StreamSummary {
    let primary_label = match stream.media_type {
        MediaType::Video => stream
            .resolution
            .map(|(w, h)| format!("{w}x{h}"))
            .unwrap_or_else(|| "Video".to_owned()),
        MediaType::Audio | MediaType::Subtitles => stream
            .language
            .clone()
            .unwrap_or_else(|| "und".to_owned()),
        MediaType::Undefined => stream.uri.clone(),
    };

    let bandwidth_label = stream
        .bandwidth
        .and_then(|b| {
            let kbps = b / 1000;
            (kbps > 0).then(|| format!("{kbps} kbps"))
        })
        .unwrap_or_else(|| "-".to_owned());

    let codecs_label = stream
        .codecs
        .clone()
        .filter(|c| !c.trim().is_empty())
        .unwrap_or_else(|| "-".to_owned());

    let extra_label = match stream.media_type {
        MediaType::Video => stream
            .frame_rate
            .map(|fps| format!("{fps:.0} fps"))
            .unwrap_or_else(|| "-".to_owned()),
        MediaType::Audio => stream
            .channels
            .map(|ch| format!("{ch} ch"))
            .unwrap_or_else(|| "-".to_owned()),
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

#[cfg(test)]
mod tests {
    use super::*;
    use vsd::playlist::{Key, Map, PlaylistType, Segment};

    fn make_stream(id: &str, media_type: MediaType, durations: &[f32]) -> MediaPlaylist {
        MediaPlaylist {
            id: id.to_owned(),
            media_type,
            playlist_type: PlaylistType::Dash,
            segments: durations
                .iter()
                .enumerate()
                .map(|(i, &d)| Segment {
                    duration: d,
                    uri: format!("seg_{i}.m4s"),
                    map: (i == 0).then(|| Map {
                        uri: "init.mp4".to_owned(),
                        range: None,
                    }),
                    key: (i == 0).then(|| Key {
                        method: KeyMethod::Cenc,
                        default_kid: Some("0123456789abcdef0123456789abcdef".to_owned()),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn default_b_s_allund_selection_matches_cli() {
        let streams = vec![
            make_stream("v1", MediaType::Video, &[4.0]),
            make_stream("v2", MediaType::Video, &[4.0]),
            make_stream("a1", MediaType::Audio, &[4.0]),
            make_stream("a2", MediaType::Audio, &[4.0]),
            make_stream("s1", MediaType::Subtitles, &[4.0]),
            make_stream("s2", MediaType::Subtitles, &[4.0]),
            make_stream("u1", MediaType::Undefined, &[4.0]),
            make_stream("u2", MediaType::Undefined, &[4.0]),
        ];
        let selected = select_default_streams(&streams);
        assert_eq!(selected, vec![0, 2, 4, 6, 7]);
        assert!(select_default_streams(&[]).is_empty());
    }

    #[test]
    fn clip_preserves_map_and_key_on_first_kept_segment() {
        let mut mp = MasterPlaylist {
            playlist_type: PlaylistType::Dash,
            uri: "https://example.com/manifest.mpd".to_owned(),
            streams: vec![make_stream("v1", MediaType::Video, &[5.0, 5.0, 5.0, 5.0])],
        };
        apply_clip_to_playlist(&mut mp, "6-14").unwrap();
        let segs = &mp.streams[0].segments;
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].uri, "seg_1.m4s");
        assert!(segs[0].map.is_some());
        assert!(segs[0].key.is_some());
    }
}
