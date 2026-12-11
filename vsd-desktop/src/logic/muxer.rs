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

/// Formats the user-facing destination name (`filename` when muxed, `directory` path when unmuxed).
pub fn format_download_target(mux_plan: &MuxPlan, temp_dir: &Path) -> String {
    match mux_plan {
        MuxPlan::Mux {
            output_filename,
            output_path,
            ..
        } => output_path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| output_filename.clone()),
        MuxPlan::NoMux { .. } => std::path::absolute(temp_dir)
            .unwrap_or_else(|_| temp_dir.to_path_buf())
            .display()
            .to_string(),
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

/// Checks whether `selected` can be muxed by ffmpeg and returns the default container extension.
pub fn default_container_ext(selected: &[MediaPlaylist]) -> Result<&'static str, String> {
    if selected.is_empty() {
        return Err("No streams selected.".to_owned());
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
        return Err("No video stream selected; streams will not be muxed.".to_owned());
    }
    if video_count > 1 {
        return Err("Multiple video streams selected; streams will not be muxed.".to_owned());
    }
    if und_count > 0 {
        return Err("Undefined media stream selected; streams will not be muxed.".to_owned());
    }

    Ok(if sub_count > 0 { "mkv" } else { "mp4" })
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
            reason: "FFmpeg muxing disabled; streams will be saved separately.".to_owned(),
        };
    }

    let default_ext = match default_container_ext(selected) {
        Ok(ext) => ext,
        Err(reason) => return MuxPlan::NoMux { reason },
    };
    let job_hash = compute_selection_hash(selected);
    let trimmed = user_filename.trim();

    let (output_filename, container_ext) = if trimmed.is_empty() {
        let mut parts = vec!["vsd".to_owned(), job_hash];
        if let Some((w, h)) = selected
            .iter()
            .find(|s| s.media_type == MediaType::Video)
            .and_then(|s| s.resolution)
        {
            parts.push(format!("{w}x{h}"));
        }
        for mt in [MediaType::Audio, MediaType::Subtitles] {
            let mut langs = Vec::new();
            for stream in selected.iter().filter(|s| s.media_type == mt) {
                let Some(raw) = stream.language.as_deref() else {
                    continue;
                };
                let cleaned: String = raw
                    .trim()
                    .chars()
                    .map(|c| match c {
                        '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
                        c if c.is_whitespace() || c.is_control() => '-',
                        c => c,
                    })
                    .collect();
                if !cleaned.is_empty() && !langs.contains(&cleaned) {
                    langs.push(cleaned);
                }
            }
            if !langs.is_empty() {
                parts.push(mt.to_string());
                parts.extend(langs);
            }
        }
        (
            format!("{}.{default_ext}", parts.join("-")),
            default_ext.to_owned(),
        )
    } else {
        let user_path = Path::new(trimmed);
        if let Some(ext) = user_path.extension().and_then(|e| e.to_str())
            && !ext.is_empty()
        {
            (trimmed.to_owned(), ext.to_ascii_lowercase())
        } else {
            (format!("{trimmed}.{default_ext}"), default_ext.to_owned())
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

/// Validates that a non-empty custom output filename includes a file stem and extension.
pub fn validate_custom_output_filename(user_filename: &str) -> Result<(), String> {
    let trimmed = user_filename.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.ends_with('/') || trimmed.ends_with('\\') {
        return Err(
            "Custom output filename must include a file extension (e.g. .mp4 or .mkv).".to_owned(),
        );
    }
    let path = Path::new(trimmed);
    let has_valid_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| !s.is_empty() && s != "." && s != "..");
    let has_valid_ext = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| !e.is_empty() && !e.chars().any(char::is_whitespace));
    if !has_valid_stem || !has_valid_ext {
        return Err(
            "Custom output filename must include a file extension (e.g. .mp4 or .mkv).".to_owned(),
        );
    }
    Ok(())
}

/// Checks whether all selected streams already exist as finished unmuxed files in `temp_dir`.
pub fn unmuxed_streams_downloaded(selected: &[MediaPlaylist], temp_dir: &Path) -> bool {
    if selected.is_empty() || !temp_dir.is_dir() {
        return false;
    }
    selected.iter().all(|stream| {
        let filename = stream.output_filename();
        if stream.media_type == MediaType::Subtitles {
            let Some(stem) = Path::new(&filename).file_stem() else {
                return false;
            };
            std::fs::read_dir(temp_dir)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .any(|entry| {
                    let path = entry.path();
                    path.is_file() && path.file_stem() == Some(stem)
                })
        } else {
            temp_dir.join(filename).is_file()
        }
    })
}

pub fn check_output_conflict(
    output_path: &Path,
    active_output_paths: &[PathBuf],
) -> Option<String> {
    if active_output_paths.iter().any(|p| p == output_path) {
        return Some(format!(
            "File '{}' is already being downloaded.",
            output_path.display()
        ));
    }
    if output_path.exists() {
        return Some(format!(
            "File '{}' is already downloaded.",
            output_path.display()
        ));
    }
    None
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
            fs::remove_file(&stream.path).await.map_err(|e| {
                format!(
                    "Failed to remove temp file '{}': {e}",
                    stream.path.display()
                )
            })?;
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
