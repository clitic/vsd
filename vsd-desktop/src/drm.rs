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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DrmSystem {
    Widevine,
    PlayReady,
    Common,
    Other,
}

impl DrmSystem {
    pub fn label(self) -> &'static str {
        match self {
            Self::Widevine => "Widevine",
            Self::PlayReady => "PlayReady",
            Self::Common => "Common",
            Self::Other => "Other",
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

fn normalize_kid_hex(s: &str) -> String {
    s.trim().to_ascii_lowercase().replace('-', "")
}

fn validate_hex_32(s: &str) -> bool {
    s.len() == 32 && s.chars().all(|c| c.is_ascii_hexdigit())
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
        let Some((kid, key)) = pair.split_once(':') else {
            return Err(format!("Expected 'KID:KEY' pair, found '{pair}'."));
        };
        let kid = normalize_kid_hex(kid);
        let key = normalize_kid_hex(key);
        if !validate_hex_32(&kid) || !validate_hex_32(&key) {
            return Err(format!(
                "Invalid KID:KEY hex pair '{pair}' (both must be 32 hex characters)."
            ));
        }
        keys.insert(kid, key);
    }

    Ok(keys)
}

pub fn format_keys_str(keys: &HashMap<String, String>) -> String {
    let mut pairs = keys
        .iter()
        .map(|(k, v)| format!("{k}:{v}"))
        .collect::<Vec<_>>();
    pairs.sort();
    pairs.join("\n")
}

type InitProbeKey = (String, String, Option<(u64, u64)>);

/// Concurrently probes initialization segments for encrypted streams (deduplicated by init URI + byte range).
pub async fn inspect_streams_encryption(
    config: &PlaylistDownloadConfig,
    streams: &[MediaPlaylist],
) -> Vec<StreamEncryptionInfo> {
    let mut init_cache: HashMap<InitProbeKey, Result<Option<Vec<u8>>, String>> = HashMap::new();
    let mut unique_targets = Vec::new();
    let mut seen_keys = HashSet::new();

    for (ix, stream) in streams.iter().enumerate() {
        let method = stream
            .segments
            .first()
            .and_then(|s| s.key.as_ref().map(|k| k.method.clone()))
            .unwrap_or_default();

        if method == KeyMethod::Cenc
            && let Some(seg) = stream.segments.first()
            && let Some(map) = &seg.map
        {
            let cache_key = (
                stream.uri.clone(),
                map.uri.clone(),
                map.range.as_ref().map(|r| (r.0, r.1)),
            );
            if seen_keys.insert(cache_key.clone()) {
                unique_targets.push((cache_key, ix));
            }
        }
    }

    let mut set = JoinSet::new();
    for (cache_key, stream_ix) in unique_targets {
        let config = config.clone();
        let stream = streams[stream_ix].clone();
        set.spawn(async move {
            let res = stream.fetch_init(&config).await.map_err(|e| e.to_string());
            (cache_key, res)
        });
    }

    while let Some(joined) = set.join_next().await {
        if let Ok((cache_key, res)) = joined {
            init_cache.insert(cache_key, res);
        }
    }

    let mut infos = Vec::with_capacity(streams.len());

    for (ix, stream) in streams.iter().enumerate() {
        let method = stream
            .segments
            .first()
            .and_then(|s| s.key.as_ref().map(|k| k.method.clone()))
            .unwrap_or_default();

        let mut default_kid = stream.default_kid();
        let mut pssh_boxes = Vec::new();
        let mut probe_error = None;

        if method == KeyMethod::Cenc
            && let Some(seg) = stream.segments.first()
            && let Some(map) = &seg.map
        {
            let cache_key = (
                stream.uri.clone(),
                map.uri.clone(),
                map.range.as_ref().map(|r| (r.0, r.1)),
            );
            match init_cache.get(&cache_key) {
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
    selected_indices: &[usize],
) -> EncryptionSummary {
    let mut summary = EncryptionSummary::default();
    let mut kid_map: HashMap<String, RequiredKidInfo> = HashMap::new();

    for &ix in selected_indices {
        let Some(info) = infos.iter().find(|i| i.stream_index == ix) else {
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
