use std::collections::{HashMap, HashSet};

use vsd::{
    PlaylistDownloadConfig,
    playlist::{KeyMethod, MediaPlaylist},
    tokio::task::JoinSet,
    vsd_mp4::{
        boxes::TencBox,
        pssh::{PsshBox, SystemId},
    },
};

use crate::i18n::{self, Language};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DrmSystem {
    Widevine,
    PlayReady,
    Common,
    Other,
}

impl DrmSystem {
    pub fn label(self, l: Language) -> &'static str {
        match self {
            Self::Widevine => "Widevine",
            Self::PlayReady => "PlayReady",
            Self::Common => "Common",
            Self::Other => i18n::common::drm_other(l),
        }
    }

    fn sort_rank(self) -> u8 {
        match self {
            Self::Widevine => 0,
            Self::PlayReady => 1,
            Self::Common => 2,
            Self::Other => 3,
        }
    }
}

impl From<&SystemId> for DrmSystem {
    fn from(id: &SystemId) -> Self {
        match id {
            SystemId::WideVine => Self::Widevine,
            SystemId::PlayReady => Self::PlayReady,
            SystemId::Common => Self::Common,
            SystemId::Other(_) => Self::Other,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PsshEntry {
    pub system: DrmSystem,
    pub base64: String,
    pub key_ids: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct StreamEncryptionInfo {
    pub stream_index: usize,
    pub method: KeyMethod,
    pub default_kid: Option<String>,
    pub pssh_boxes: Vec<PsshEntry>,
    pub probe_error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RequiredKidInfo {
    pub kid: String,
    pub systems: Vec<DrmSystem>,
    pub pssh_boxes: Vec<(DrmSystem, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct EncryptionSummary {
    pub any_encrypted: bool,
    pub has_cenc: bool,
    pub has_hls_aes: bool,
    pub has_unsupported: Option<String>,
    pub required_kids: Vec<RequiredKidInfo>,
    pub probe_errors: Vec<String>,
}

fn normalize_and_validate_hex_32(raw: &str) -> Option<String> {
    let mut normalized = String::with_capacity(32);
    for ch in raw.trim().chars() {
        if ch == '-' {
            continue;
        }
        if !ch.is_ascii_hexdigit() || normalized.len() == 32 {
            return None;
        }
        normalized.push(ch.to_ascii_lowercase());
    }
    (normalized.len() == 32).then_some(normalized)
}

/// Parses `KID:KEY` entries separated by semicolons, commas, or newlines.
pub fn parse_keys_str(input: &str) -> Result<HashMap<String, String>, String> {
    let mut keys = HashMap::new();
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(keys);
    }

    for entry in trimmed.split([';', ',', '\n']) {
        let pair = entry.trim();
        if pair.is_empty() {
            continue;
        }
        let Some((kid_raw, key_raw)) = pair.split_once(':') else {
            return Err(format!("Expected 'KID:KEY' pair, found '{pair}'."));
        };
        let (Some(kid), Some(key)) = (
            normalize_and_validate_hex_32(kid_raw),
            normalize_and_validate_hex_32(key_raw),
        ) else {
            return Err(format!(
                "Invalid KID:KEY hex pair '{pair}' (both must be 32 hex characters)."
            ));
        };
        keys.insert(kid, key);
    }

    Ok(keys)
}

/// Format `(kid, key)` pairs as sorted, newline-separated `kid:key` lines.
pub fn format_key_pairs<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let mut lines: Vec<String> = pairs.into_iter().map(|(k, v)| format!("{k}:{v}")).collect();
    lines.sort_unstable();
    lines.dedup();
    lines.join("\n")
}

type InitProbeKey = (String, String, Option<(u64, u64)>);

fn first_key_method(stream: &MediaPlaylist) -> KeyMethod {
    stream
        .segments
        .first()
        .and_then(|s| s.key.as_ref().map(|k| k.method.clone()))
        .unwrap_or_default()
}

fn cenc_init_key(stream: &MediaPlaylist, method: &KeyMethod) -> Option<InitProbeKey> {
    if *method != KeyMethod::Cenc {
        return None;
    }
    let map = stream.segments.first()?.map.as_ref()?;
    Some((
        stream.uri.clone(),
        map.uri.clone(),
        map.range.as_ref().map(|r| (r.0, r.1)),
    ))
}

/// Concurrently probes initialization segments for encrypted streams (deduplicated by init URI + byte range).
pub async fn inspect_streams_encryption(
    config: &PlaylistDownloadConfig,
    streams: &[MediaPlaylist],
) -> Vec<StreamEncryptionInfo> {
    let mut init_cache: HashMap<InitProbeKey, Result<Option<Vec<u8>>, String>> = HashMap::new();
    let mut seen_keys = HashSet::new();
    let mut stream_meta = Vec::with_capacity(streams.len());
    let mut set = JoinSet::new();

    for stream in streams {
        let method = first_key_method(stream);
        let init_key = cenc_init_key(stream, &method);
        if let Some(cache_key) = &init_key
            && seen_keys.insert(cache_key.clone())
        {
            let config = config.clone();
            let stream_clone = stream.clone();
            let key_clone = cache_key.clone();
            set.spawn(async move {
                let res = stream_clone
                    .fetch_init(&config)
                    .await
                    .map_err(|e| e.to_string());
                (key_clone, res)
            });
        }
        stream_meta.push((method, init_key));
    }

    while let Some(joined) = set.join_next().await {
        if let Ok((cache_key, res)) = joined {
            init_cache.insert(cache_key, res);
        }
    }

    let mut infos = Vec::with_capacity(streams.len());

    for (ix, (stream, (method, init_key))) in streams.iter().zip(stream_meta).enumerate() {
        let mut default_kid = stream.default_kid();
        let mut pssh_boxes = Vec::new();
        let mut probe_error = None;

        if let Some(cache_key) = &init_key {
            match init_cache.get(cache_key) {
                Some(Ok(Some(bytes))) => {
                    match TencBox::from_init(bytes) {
                        Ok(Some(tenc)) => {
                            let kid = tenc.default_kid_hex();
                            if kid != "00000000000000000000000000000000" {
                                default_kid = Some(kid);
                            }
                        }
                        Ok(None) => {}
                        Err(e) => probe_error = Some(format!("TencBox parse error: {e}")),
                    }
                    match PsshBox::from_init(bytes) {
                        Ok(pssh) => {
                            for b in pssh.boxes {
                                let system = DrmSystem::from(&b.system_id);
                                pssh_boxes.push(PsshEntry {
                                    system,
                                    base64: b.as_base64(),
                                    key_ids: b.key_ids,
                                });
                            }
                        }
                        Err(e) => {
                            probe_error.get_or_insert_with(|| format!("PsshBox parse error: {e}"));
                        }
                    }
                }
                Some(Ok(None)) => {}
                Some(Err(err)) => {
                    probe_error = Some(format!("Init fetch failed: {err}"));
                }
                None => {}
            }
        }

        infos.push(StreamEncryptionInfo {
            stream_index: ix,
            method,
            default_kid,
            pssh_boxes,
            probe_error,
        });
    }

    infos
}

pub fn summarize_selected_encryption(
    infos: &[StreamEncryptionInfo],
    selected_indices: impl IntoIterator<Item = usize>,
) -> EncryptionSummary {
    let mut summary = EncryptionSummary::default();
    let mut kid_map: HashMap<String, RequiredKidInfo> = HashMap::new();

    for ix in selected_indices {
        let Some(info) = infos
            .get(ix)
            .filter(|i| i.stream_index == ix)
            .or_else(|| infos.iter().find(|i| i.stream_index == ix))
        else {
            continue;
        };

        match &info.method {
            KeyMethod::None => continue,
            KeyMethod::Cenc => {
                summary.any_encrypted = true;
                summary.has_cenc = true;
            }
            KeyMethod::Aes128 | KeyMethod::SampleAes => {
                summary.any_encrypted = true;
                summary.has_hls_aes = true;
            }
            KeyMethod::Other(name) => {
                summary.any_encrypted = true;
                summary.has_unsupported = Some(name.clone());
            }
        }

        if let Some(err) = &info.probe_error {
            summary
                .probe_errors
                .push(format!("Stream {}: {err}", ix + 1));
        }

        if let Some(kid) = info.default_kid.as_deref().filter(|k| !k.is_empty()) {
            let entry = kid_map
                .entry(kid.to_owned())
                .or_insert_with(|| RequiredKidInfo {
                    kid: kid.to_owned(),
                    systems: Vec::new(),
                    pssh_boxes: Vec::new(),
                });
            for pssh in &info.pssh_boxes {
                if !matches!(pssh.system, DrmSystem::Widevine | DrmSystem::PlayReady) {
                    continue;
                }
                let matches_kid = pssh.key_ids.is_empty() || pssh.key_ids.iter().any(|k| k == kid);
                if matches_kid {
                    if !entry.systems.contains(&pssh.system) {
                        entry.systems.push(pssh.system);
                    }
                    if !entry.pssh_boxes.iter().any(|(_, b)| b == &pssh.base64) {
                        entry.pssh_boxes.push((pssh.system, pssh.base64.clone()));
                    }
                }
            }
        }
    }

    let mut kids: Vec<_> = kid_map.into_values().collect();
    for entry in &mut kids {
        entry.systems.sort_by_key(|s| s.sort_rank());
        entry.pssh_boxes.sort_by_key(|(s, _)| s.sort_rank());
    }
    kids.sort_by(|a, b| a.kid.cmp(&b.kid));
    summary.required_kids = kids;
    summary
}

/// Returns whether normal decrypted download is allowed given selected encryption
/// requirements and parsed manual `KID:KEY` entries.
pub fn can_start_decrypted_download(
    enc: &EncryptionSummary,
    manual_keys_result: Option<&Result<HashMap<String, String>, String>>,
) -> bool {
    if enc.has_unsupported.is_some() {
        return false;
    }
    if matches!(manual_keys_result, Some(Err(_))) {
        return false;
    }
    let keys = manual_keys_result.and_then(|r| r.as_ref().ok());
    if !enc.required_kids.is_empty() {
        return enc
            .required_kids
            .iter()
            .all(|req| keys.is_some_and(|m| m.contains_key(&req.kid)));
    }
    if enc.has_cenc {
        return keys.is_some_and(|m| !m.is_empty());
    }
    true
}
