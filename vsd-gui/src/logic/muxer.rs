use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
};
use vsd::{
    Stream,
    playlist::{MediaPlaylist, MediaType},
    tokio::{fs, process::Command},
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum MuxPlan {
    Mux {
        container_ext: String,
        output_filename: String,
        output_path: PathBuf,
    },
    NoMux {
        reason: String,
    },
}

impl MuxPlan {
    #[allow(dead_code)]
    pub fn will_mux(&self) -> bool {
        matches!(self, Self::Mux { .. })
    }

    pub fn output_path(&self) -> Option<&PathBuf> {
        match self {
            Self::Mux { output_path, .. } => Some(output_path),
            Self::NoMux { .. } => None,
        }
    }
}

/// Computes the first 7 hex characters of the BLAKE3 hash of `{id1}+{id2}...`.
pub fn compute_selection_hash(streams: &[MediaPlaylist]) -> String {
    if streams.is_empty() {
        return "0000000".to_owned();
    }
    let joined = streams
        .iter()
        .map(|s| s.id.as_str())
        .collect::<Vec<_>>()
        .join("+");
    blake3::hash(joined.as_bytes()).to_hex()[..7].to_owned()
}

/// Evaluates muxing rules:
/// - Must have `decrypt == true` and `merge == true`.
/// - Exactly 1 video stream and 0 undefined streams:
///   - With 0 subtitle streams (and any number of audio streams): default `.mp4`.
///   - With >= 1 subtitle streams: default `.mkv`.
///   - If `user_filename` specifies an extension, keep that extension.
///   - If `user_filename` has no extension, append the default extension.
/// - All other cases do not mux streams at all.
pub fn evaluate_mux_plan(
    selected: &[MediaPlaylist],
    decrypt: bool,
    merge: bool,
    download_dir: &Path,
    user_filename: &str,
) -> MuxPlan {
    if selected.is_empty() {
        return MuxPlan::NoMux {
            reason: "No streams selected.".to_owned(),
        };
    }
    if !decrypt {
        return MuxPlan::NoMux {
            reason: "Decryption disabled; encrypted streams will stay unmuxed.".to_owned(),
        };
    }
    if !merge {
        return MuxPlan::NoMux {
            reason: "Segment merging disabled; segments will stay unmuxed.".to_owned(),
        };
    }

    let mut video_count = 0usize;
    let mut sub_count = 0usize;
    let mut und_count = 0usize;

    for stream in selected {
        match stream.media_type {
            MediaType::Video => video_count += 1,
            MediaType::Audio => {}
            MediaType::Subtitles => sub_count += 1,
            MediaType::Undefined => und_count += 1,
        }
    }

    if video_count == 0 {
        return MuxPlan::NoMux {
            reason: "No video stream selected; streams will not be muxed.".to_owned(),
        };
    }
    if video_count > 1 {
        return MuxPlan::NoMux {
            reason: "Multiple video streams selected; streams will not be muxed.".to_owned(),
        };
    }
    if und_count > 0 {
        return MuxPlan::NoMux {
            reason: "Undefined media stream selected; streams will not be muxed.".to_owned(),
        };
    }

    let default_ext = if sub_count > 0 { "mkv" } else { "mp4" };
    let job_hash = compute_selection_hash(selected);
    let trimmed = user_filename.trim();

    let (output_filename, container_ext) = if trimmed.is_empty() {
        (
            format!("{job_hash}.{default_ext}"),
            default_ext.to_owned(),
        )
    } else {
        let user_path = Path::new(trimmed);
        if let Some(ext) = user_path.extension().and_then(|e| e.to_str())
            && !ext.is_empty()
        {
            (trimmed.to_owned(), ext.to_ascii_lowercase())
        } else {
            (
                format!("{trimmed}.{default_ext}"),
                default_ext.to_owned(),
            )
        }
    };

    let output_path = {
        let candidate = Path::new(&output_filename);
        if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            download_dir.join(candidate)
        }
    };

    MuxPlan::Mux {
        container_ext,
        output_filename,
        output_path,
    }
}

pub fn default_output_filename(selected: &[MediaPlaylist]) -> String {
    let job_hash = compute_selection_hash(selected);
    let has_sub = selected
        .iter()
        .any(|s| s.media_type == MediaType::Subtitles);
    let ext = if has_sub { "mkv" } else { "mp4" };
    format!("{job_hash}.{ext}")
}

pub fn check_output_conflict(output_path: &Path, active_output_paths: &[PathBuf]) -> Option<String> {
    if output_path.exists() {
        return Some(format!(
            "File '{}' already exists and will not be overwritten.",
            output_path.display()
        ));
    }
    if active_output_paths.iter().any(|p| p == output_path) {
        return Some(format!(
            "Another active download already targets '{}'.",
            output_path.display()
        ));
    }
    None
}

pub fn suggest_unique_path(output_path: &Path, active_output_paths: &[PathBuf]) -> PathBuf {
    let parent = output_path.parent().unwrap_or_else(|| Path::new(""));
    let stem = output_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("output");
    let ext = output_path.extension().and_then(|e| e.to_str());

    for n in 1..10_000usize {
        let filename = match ext {
            Some(ext) if !ext.is_empty() => format!("{stem} ({n}).{ext}"),
            _ => format!("{stem} ({n})"),
        };
        let candidate = parent.join(filename);
        if !candidate.exists() && !active_output_paths.iter().any(|p| p == &candidate) {
            return candidate;
        }
    }
    output_path.to_path_buf()
}

pub fn build_ffmpeg_args(
    streams: &[Stream],
    output: &Path,
    subs_codec: &str,
) -> Result<Vec<String>, String> {
    let ordered = [
        MediaType::Video,
        MediaType::Audio,
        MediaType::Subtitles,
        MediaType::Undefined,
    ]
    .iter()
    .flat_map(|mt| streams.iter().filter(move |s| s.media_type == *mt))
    .collect::<Vec<_>>();

    if ordered.is_empty() {
        return Err("No streams available for muxing.".to_owned());
    }

    // Use `-n` so ffmpeg itself refuses to overwrite existing files.
    let mut args = vec!["-hide_banner".to_owned(), "-n".to_owned()];

    for stream in &ordered {
        args.extend_from_slice(&["-i".to_owned(), stream.path.to_string_lossy().into_owned()]);
    }

    if ordered.len() > 1 {
        for i in 0..ordered.len() {
            args.extend_from_slice(&["-map".to_owned(), i.to_string()]);
        }

        let mut aud_idx = 0u8;
        let mut sub_idx = 0u8;

        for stream in &ordered {
            match stream.media_type {
                MediaType::Audio => {
                    if let Some(language) = &stream.language {
                        args.extend_from_slice(&[
                            format!("-metadata:s:a:{aud_idx}"),
                            format!("language={language}"),
                        ]);
                    }
                    aud_idx += 1;
                }
                MediaType::Subtitles => {
                    if let Some(language) = &stream.language {
                        args.extend_from_slice(&[
                            format!("-metadata:s:s:{sub_idx}"),
                            format!("language={language}"),
                        ]);
                    }
                    sub_idx += 1;
                }
                _ => {}
            }
        }

        if aud_idx > 0 {
            args.extend_from_slice(&["-disposition:a:0".to_owned(), "default".to_owned()]);
        }
        if sub_idx > 0 {
            args.extend_from_slice(&["-disposition:s:0".to_owned(), "default".to_owned()]);
        }
    }

    args.extend_from_slice(&[
        "-c:v".to_owned(),
        "copy".to_owned(),
        "-c:a".to_owned(),
        "copy".to_owned(),
    ]);

    let has_sub = ordered.iter().any(|s| s.media_type == MediaType::Subtitles);
    if has_sub {
        let codec = if subs_codec == "copy" {
            match output.extension().and_then(|e| e.to_str()) {
                Some("mp4" | "m4v" | "mov") => "mov_text",
                Some("srt") => "srt",
                Some("vtt") => "webvtt",
                Some("ass" | "ssa") => "ass",
                _ => "copy",
            }
        } else {
            subs_codec
        };
        args.extend_from_slice(&["-c:s".to_owned(), codec.to_owned()]);
    }

    args.push(output.to_string_lossy().into_owned());
    Ok(args)
}

pub async fn run_ffmpeg_mux(
    ffmpeg: &Path,
    streams: &[Stream],
    output: &Path,
    subs_codec: &str,
) -> Result<(), String> {
    if output.exists() {
        return Err(format!(
            "Output file '{}' already exists; refusing to overwrite.",
            output.display()
        ));
    }

    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("Failed to create output directory: {e}"))?;
    }

    let args = build_ffmpeg_args(streams, output, subs_codec)?;
    let mut cmd = Command::new(ffmpeg);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .stdout(Stdio::null());

    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let result = cmd
        .output()
        .await
        .map_err(|e| format!("Failed to spawn ffmpeg '{}': {e}", ffmpeg.display()))?;

    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr);
        let msg = stderr
            .lines()
            .rfind(|l| !l.trim().is_empty())
            .unwrap_or("unknown ffmpeg error");
        return Err(format!(
            "ffmpeg exited with code {}: {}",
            result.status.code().unwrap_or(1),
            msg
        ));
    }

    Ok(())
}

pub async fn clean_temp_dir(streams: &[Stream], temp_dir: &Path) -> Result<(), String> {
    for stream in streams {
        if stream.path.exists() {
            fs::remove_file(&stream.path)
                .await
                .map_err(|e| format!("Failed to remove temp file '{}': {e}", stream.path.display()))?;
        }
    }
    if temp_dir.exists() {
        let is_empty = std::fs::read_dir(temp_dir)
            .map(|mut rd| rd.next().is_none())
            .unwrap_or(false);
        if is_empty {
            fs::remove_dir(temp_dir)
                .await
                .map_err(|e| format!("Failed to remove temp dir '{}': {e}", temp_dir.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream_with(id: &str, media_type: MediaType) -> MediaPlaylist {
        MediaPlaylist {
            id: id.to_owned(),
            media_type,
            ..Default::default()
        }
    }

    #[test]
    fn selection_hash_matches_blake3_7_chars() {
        let streams = vec![
            stream_with("abc1234", MediaType::Video),
            stream_with("def5678", MediaType::Audio),
        ];
        let expected = blake3::hash(b"abc1234+def5678").to_hex()[..7].to_owned();
        assert_eq!(compute_selection_hash(&streams), expected);
    }

    #[test]
    fn mux_plan_rules_matrix() {
        let dir = Path::new("/tmp/vsd-downloads");
        let v1 = stream_with("v1", MediaType::Video);
        let v2 = stream_with("v2", MediaType::Video);
        let a1 = stream_with("a1", MediaType::Audio);
        let a2 = stream_with("a2", MediaType::Audio);
        let s1 = stream_with("s1", MediaType::Subtitles);
        let u1 = stream_with("u1", MediaType::Undefined);

        // 1 video + 0 audio + 0 sub -> mp4
        let plan = evaluate_mux_plan(std::slice::from_ref(&v1), true, true, dir, "");
        assert_eq!(
            plan,
            MuxPlan::Mux {
                container_ext: "mp4".into(),
                output_filename: format!(
                    "{}.mp4",
                    compute_selection_hash(std::slice::from_ref(&v1))
                ),
                output_path: dir.join(format!(
                    "{}.mp4",
                    compute_selection_hash(std::slice::from_ref(&v1))
                )),
            }
        );

        // 1 video + multiple audio + 0 sub -> mp4
        let sel = vec![v1.clone(), a1.clone(), a2.clone()];
        assert!(matches!(
            evaluate_mux_plan(&sel, true, true, dir, ""),
            MuxPlan::Mux { container_ext, .. } if container_ext == "mp4"
        ));

        // 1 video + audio + sub -> mkv
        let sel_sub = vec![v1.clone(), a1.clone(), s1.clone()];
        assert!(matches!(
            evaluate_mux_plan(&sel_sub, true, true, dir, ""),
            MuxPlan::Mux { container_ext, .. } if container_ext == "mkv"
        ));

        // User filename with explicit extension overrides container ext
        assert_eq!(
            evaluate_mux_plan(&sel_sub, true, true, dir, "custom.mp4"),
            MuxPlan::Mux {
                container_ext: "mp4".into(),
                output_filename: "custom.mp4".into(),
                output_path: dir.join("custom.mp4"),
            }
        );

        // User filename without extension appends default ext
        assert_eq!(
            evaluate_mux_plan(&sel_sub, true, true, dir, "episode1"),
            MuxPlan::Mux {
                container_ext: "mkv".into(),
                output_filename: "episode1.mkv".into(),
                output_path: dir.join("episode1.mkv"),
            }
        );

        // Multiple videos -> NoMux
        assert!(!evaluate_mux_plan(&[v1.clone(), v2], true, true, dir, "").will_mux());
        // Audio only -> NoMux
        assert!(!evaluate_mux_plan(std::slice::from_ref(&a1), true, true, dir, "").will_mux());
        // Undefined present -> NoMux
        assert!(!evaluate_mux_plan(&[v1.clone(), u1], true, true, dir, "").will_mux());
        // Decrypt disabled -> NoMux
        assert!(!evaluate_mux_plan(&[v1.clone(), a1.clone()], false, true, dir, "").will_mux());
        // Merge disabled -> NoMux
        assert!(!evaluate_mux_plan(&[v1, a1], true, false, dir, "").will_mux());
    }

    #[test]
    fn unique_path_skips_active_and_existing() {
        let dir = std::env::temp_dir();
        let base = dir.join("vsd_unique_probe_test.mp4");
        let active = vec![dir.join("vsd_unique_probe_test (1).mp4")];
        let suggested = suggest_unique_path(&base, &active);
        assert_eq!(
            suggested.file_name().and_then(|s| s.to_str()),
            Some("vsd_unique_probe_test (2).mp4")
        );
    }
}
