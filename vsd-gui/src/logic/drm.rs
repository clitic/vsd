use base64::Engine;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    path::{Path, PathBuf},
};
use vsd::{
    PlaylistDownloadConfig, PlaylistDownloader,
    playlist::{KeyMethod, MediaPlaylist},
    reqwest::Url,
    tokio::task::JoinSet,
    vsd_mp4::{
        boxes::TencBox,
        pssh::{PsshBox, SystemId},
    },
};

use crate::logic::settings::build_http_client;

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
#[allow(dead_code)]
pub struct PsshEntry {
    pub system: DrmSystem,
    pub system_name: String,
    pub base64: String,
    pub raw_bytes: Vec<u8>,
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

pub fn normalize_kid_hex(s: &str) -> String {
    s.trim().to_ascii_lowercase().replace('-', "")
}

pub fn validate_hex_32(s: &str) -> bool {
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
                                    system_name: b.system_id.to_string(),
                                    base64: b.as_base64(),
                                    raw_bytes: b.data,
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
            summary.probe_errors.push(format!("Stream {}: {err}", ix + 1));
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

#[derive(Clone, Debug)]
pub struct LicenseRequest {
    pub input: String,
    pub headers: Vec<(String, String)>,
    pub cookies_netscape: Option<String>,
    pub cookies_file: Option<PathBuf>,
    pub proxy: Option<String>,
    pub widevine_device: Option<PathBuf>,
    pub widevine_url: Option<String>,
    pub skip_widevine: bool,
    pub playready_device: Option<PathBuf>,
    pub playready_url: Option<String>,
    pub skip_playready: bool,
    /// Optional pre-extracted PSSH boxes (base64) to avoid re-parsing a manifest.
    pub known_pssh_base64: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct LicenseKeyResult {
    pub system: DrmSystem,
    pub kid: String,
    pub key: String,
}

#[derive(Clone, Debug)]
pub struct LicenseResponse {
    pub pssh_boxes: Vec<(DrmSystem, String)>,
    pub keys: Vec<LicenseKeyResult>,
    pub warnings: Vec<String>,
}

pub fn detect_pssh_system_id(bytes: &[u8]) -> Result<SystemId, String> {
    if bytes.len() < 28 {
        return Err("Data too short to be a valid PSSH box.".to_owned());
    }
    let box_type = &bytes[4..8];
    if box_type != b"pssh" {
        return Err(format!(
            "Expected 'pssh' box type, found '{}'.",
            String::from_utf8_lossy(box_type)
        ));
    }
    let system_id = hex::encode(&bytes[12..28]);
    match system_id.as_str() {
        "9a04f07998404286ab92e65be0885f95" => Ok(SystemId::PlayReady),
        "edef8ba979d64acea3c827dcd51d21ed" => Ok(SystemId::WideVine),
        _ => Err(format!("System ID '{system_id}' is not supported.")),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum LicenseInputKind<'a> {
    FilePath(&'a Path),
    Url(Url),
    Base64(Vec<u8>),
}

fn decode_pssh_base64(raw: &str) -> Result<Vec<u8>, base64::DecodeError> {
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD
        .decode(&compact)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&compact))
}

fn classify_license_input(raw_input: &str) -> Result<LicenseInputKind<'_>, String> {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        return Err("Provide a playlist URL, local init.mp4 path, or Base64 PSSH.".to_owned());
    }

    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed);

    let path = Path::new(unquoted);
    if path.exists() {
        return Ok(LicenseInputKind::FilePath(path));
    }

    if let Ok(url) = unquoted.parse::<Url>()
        && matches!(url.scheme(), "http" | "https" | "file")
    {
        return Ok(LicenseInputKind::Url(url));
    }

    if let Ok(raw) = decode_pssh_base64(unquoted) {
        return Ok(LicenseInputKind::Base64(raw));
    }

    if unquoted.contains('\\') || unquoted.contains('/') || unquoted.ends_with(".mp4") {
        return Err(format!("Init or playlist file not found: '{unquoted}'."));
    }

    Err("Unable to determine input type (expected playlist URL, local init.mp4 path, or Base64 PSSH).".to_owned())
}

pub async fn request_license_keys(req: LicenseRequest) -> Result<LicenseResponse, String> {
    let client = build_http_client(
        &req.headers,
        req.cookies_netscape.as_deref(),
        req.cookies_file.as_deref(),
        req.proxy.as_deref(),
    )?;

    let mut pssh_data: Vec<Vec<u8>> = Vec::new();
    let mut seen_raw: HashSet<Vec<u8>> = HashSet::new();

    if !req.known_pssh_base64.is_empty() {
        for b64 in &req.known_pssh_base64 {
            let raw = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .map_err(|e| format!("Invalid PSSH base64 '{b64}': {e}"))?;
            if seen_raw.insert(raw.clone()) {
                pssh_data.push(raw);
            }
        }
    } else {
        match classify_license_input(&req.input)? {
            LicenseInputKind::FilePath(path) => {
                let bytes = std::fs::read(path)
                    .map_err(|e| format!("Failed to read init file '{}': {e}", path.display()))?;
                let parsed = PsshBox::from_init(&bytes)
                    .map_err(|e| format!("Failed to parse MP4 PSSH boxes: {e}"))?;
                for b in parsed.boxes {
                    if seen_raw.insert(b.data.clone()) {
                        pssh_data.push(b.data);
                    }
                }
            }
            LicenseInputKind::Url(url) => {
                let dl = PlaylistDownloader::new(&client);
                let mp = dl
                    .parse(url.as_str(), false)
                    .await
                    .map_err(|e| format!("Failed to parse playlist: {e}"))?;
                let metadata = mp
                    .metadata(dl.get_config())
                    .await
                    .map_err(|e| format!("Failed to extract stream PSSH metadata: {e}"))?;
                for b64 in metadata.into_iter().flat_map(|m| m.pssh) {
                    let raw = base64::engine::general_purpose::STANDARD
                        .decode(&b64)
                        .map_err(|e| format!("Invalid PSSH base64 from manifest: {e}"))?;
                    if seen_raw.insert(raw.clone()) {
                        pssh_data.push(raw);
                    }
                }
            }
            LicenseInputKind::Base64(raw) => {
                if seen_raw.insert(raw.clone()) {
                    pssh_data.push(raw);
                }
            }
        }
    }

    if pssh_data.is_empty() {
        return Err("No PSSH boxes found in the provided input.".to_owned());
    }

    let mut out_pssh = Vec::new();
    let mut out_keys = Vec::new();
    let mut warnings = Vec::new();

    for pssh_bytes in pssh_data {
        let sys_id = match detect_pssh_system_id(&pssh_bytes) {
            Ok(id) => id,
            Err(err) => {
                warnings.push(err);
                continue;
            }
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(&pssh_bytes);

        match sys_id {
            SystemId::PlayReady => {
                out_pssh.push((DrmSystem::PlayReady, b64));
                if req.skip_playready {
                    continue;
                }
                let Some(device_path) = req
                    .playready_device
                    .as_deref()
                    .filter(|p| !p.as_os_str().is_empty())
                else {
                    return Err("PlayReady device (.prd) path is required.".to_owned());
                };
                let Some(license_url_str) = req
                    .playready_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
                else {
                    return Err("PlayReady license server URL is required.".to_owned());
                };
                let license_url: Url = license_url_str
                    .parse()
                    .map_err(|e| format!("Invalid PlayReady URL '{license_url_str}': {e}"))?;

                let pssh = playready::Pssh::from_bytes(&pssh_bytes)
                    .map_err(|e| format!("Failed to parse PlayReady PSSH: {e}"))?;
                let wrm = pssh
                    .wrm_headers()
                    .first()
                    .cloned()
                    .ok_or_else(|| "PlayReady PSSH contains no WRM headers.".to_owned())?;
                let device = playready::Device::from_prd(device_path)
                    .map_err(|e| format!("Failed to load PlayReady device (.prd): {e}"))?;
                let cdm = playready::Cdm::from_device(device);
                let challenge = cdm
                    .get_license_challenge(wrm, None)
                    .map_err(|e| format!("Failed to create PlayReady challenge: {e}"))?;

                let response = client
                    .post(license_url.clone())
                    .header(vsd::reqwest::header::CONTENT_TYPE, "text/xml; charset=utf-8")
                    .body(challenge)
                    .send()
                    .await
                    .map_err(|e| format!("PlayReady license request failed: {e}"))?;

                let status = response.status();
                if !status.is_success() {
                    let body = response.text().await.unwrap_or_default();
                    return Err(format!(
                        "PlayReady license server returned {status} for {license_url}: {body}"
                    ));
                }

                let data = response
                    .text()
                    .await
                    .map_err(|e| format!("Failed to read PlayReady response: {e}"))?;
                let keys = cdm
                    .get_keys_from_challenge_response(&data)
                    .map_err(|e| format!("Failed to decrypt PlayReady license keys: {e}"))?;

                for (kid, key) in keys {
                    out_keys.push(LicenseKeyResult {
                        system: DrmSystem::PlayReady,
                        kid: kid.to_string(),
                        key: key.to_string(),
                    });
                }
            }
            SystemId::WideVine => {
                out_pssh.push((DrmSystem::Widevine, b64));
                if req.skip_widevine {
                    continue;
                }
                let Some(device_path) = req
                    .widevine_device
                    .as_deref()
                    .filter(|p| !p.as_os_str().is_empty())
                else {
                    return Err("Widevine device (.wvd) path is required.".to_owned());
                };
                let Some(license_url_str) = req
                    .widevine_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
                else {
                    return Err("Widevine license server URL is required.".to_owned());
                };
                let license_url: Url = license_url_str
                    .parse()
                    .map_err(|e| format!("Invalid Widevine URL '{license_url_str}': {e}"))?;

                let pssh = widevine::Pssh::from_bytes(&pssh_bytes)
                    .map_err(|e| format!("Failed to parse Widevine PSSH: {e}"))?;
                let device_file = File::open(device_path)
                    .map_err(|e| format!("Failed to open Widevine device (.wvd): {e}"))?;
                let device = widevine::Device::read_wvd(device_file)
                    .map_err(|e| format!("Failed to load Widevine device (.wvd): {e}"))?;
                let cdm = widevine::Cdm::new(device);
                let session = cdm
                    .open()
                    .get_license_request(pssh, widevine::LicenseType::STREAMING)
                    .map_err(|e| format!("Failed to create Widevine challenge: {e}"))?;
                let challenge = session
                    .challenge()
                    .map_err(|e| format!("Failed to serialize Widevine challenge: {e}"))?;

                let response = client
                    .post(license_url.clone())
                    .body(challenge)
                    .send()
                    .await
                    .map_err(|e| format!("Widevine license request failed: {e}"))?;

                let status = response.status();
                if !status.is_success() {
                    let body = response.text().await.unwrap_or_default();
                    return Err(format!(
                        "Widevine license server returned {status} for {license_url}: {body}"
                    ));
                }

                let data = response
                    .bytes()
                    .await
                    .map_err(|e| format!("Failed to read Widevine response: {e}"))?;
                let keys = session
                    .get_keys(&data)
                    .map_err(|e| format!("Failed to decrypt Widevine license keys: {e}"))?;

                for key in keys.of_type(widevine::KeyType::CONTENT) {
                    out_keys.push(LicenseKeyResult {
                        system: DrmSystem::Widevine,
                        kid: hex::encode(key.kid),
                        key: hex::encode(&key.key),
                    });
                }
            }
            _ => {}
        }
    }

    Ok(LicenseResponse {
        pssh_boxes: out_pssh,
        keys: out_keys,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_keys_normalizes_and_validates() {
        let kid = "00112233-4455-6677-8899-AABBCCDDEEFF";
        let key = "FFEEDDCCBBAA99887766554433221100";
        let parsed = parse_keys_str(&format!("{kid}:{key};")).unwrap();
        assert_eq!(
            parsed.get("00112233445566778899aabbccddeeff").map(String::as_str),
            Some("ffeeddccbbaa99887766554433221100")
        );
        assert!(parse_keys_str("short:key").is_err());
        assert!(parse_keys_str("missing_colon").is_err());

        let comma_and_newline = parse_keys_str(&format!("{kid}:{key},\n{key}:{kid}")).unwrap();
        assert_eq!(comma_and_newline.len(), 2);

        let formatted = format_keys_str(&comma_and_newline);
        assert!(formatted.contains('\n'));
        assert_eq!(parse_keys_str(&formatted).unwrap(), comma_and_newline);
    }

    #[test]
    fn summarize_selected_encryption_uses_only_selected_default_kids() {
        let kid_video = "00112233445566778899aabbccddeeff".to_owned();
        let kid_extra_pssh = "11111111111111111111111111111111".to_owned();
        let kid_unselected = "22222222222222222222222222222222".to_owned();

        let infos = vec![
            StreamEncryptionInfo {
                stream_index: 0,
                method: KeyMethod::Cenc,
                default_kid: Some(kid_video.clone()),
                pssh_boxes: vec![
                    PsshEntry {
                        system: DrmSystem::PlayReady,
                        system_name: "PlayReady".to_owned(),
                        base64: "PR_PSSH".to_owned(),
                        raw_bytes: Vec::new(),
                        key_ids: vec![kid_video.clone()],
                    },
                    PsshEntry {
                        system: DrmSystem::Widevine,
                        system_name: "Widevine".to_owned(),
                        base64: "WV_PSSH".to_owned(),
                        raw_bytes: Vec::new(),
                        key_ids: vec![kid_video.clone(), kid_extra_pssh],
                    },
                ],
                probe_error: None,
            },
            StreamEncryptionInfo {
                stream_index: 1,
                method: KeyMethod::Cenc,
                default_kid: Some(kid_unselected),
                pssh_boxes: Vec::new(),
                probe_error: None,
            },
        ];

        let summary = summarize_selected_encryption(&infos, &[0]);
        assert!(summary.any_encrypted);
        assert!(summary.has_cenc);
        assert_eq!(summary.required_kids.len(), 1);
        assert_eq!(summary.required_kids[0].kid, kid_video);
        assert_eq!(
            summary.required_kids[0].systems,
            vec![DrmSystem::Widevine, DrmSystem::PlayReady]
        );
        assert_eq!(
            summary.required_kids[0].pssh_boxes,
            vec![
                (DrmSystem::Widevine, "WV_PSSH".to_owned()),
                (DrmSystem::PlayReady, "PR_PSSH".to_owned()),
            ]
        );
    }

    #[test]
    fn detects_widevine_and_playready_system_ids() {
        let mut wv = vec![0u8; 32];
        wv[4..8].copy_from_slice(b"pssh");
        wv[12..28].copy_from_slice(&hex::decode("edef8ba979d64acea3c827dcd51d21ed").unwrap());
        assert_eq!(detect_pssh_system_id(&wv).unwrap(), SystemId::WideVine);

        let mut pr = vec![0u8; 32];
        pr[4..8].copy_from_slice(b"pssh");
        pr[12..28].copy_from_slice(&hex::decode("9a04f07998404286ab92e65be0885f95").unwrap());
        assert_eq!(detect_pssh_system_id(&pr).unwrap(), SystemId::PlayReady);

        assert!(detect_pssh_system_id(b"too_short").is_err());
    }

    #[test]
    fn classifies_playlist_url_missing_path_and_base64_pssh() {
        assert!(matches!(
            classify_license_input("https://example.com/master.mpd").unwrap(),
            LicenseInputKind::Url(_)
        ));

        let mut wv = vec![0u8; 32];
        wv[4..8].copy_from_slice(b"pssh");
        wv[12..28].copy_from_slice(&hex::decode("edef8ba979d64acea3c827dcd51d21ed").unwrap());
        let b64 = base64::engine::general_purpose::STANDARD.encode(&wv);
        assert_eq!(
            classify_license_input(&format!("  {b64}  ")).unwrap(),
            LicenseInputKind::Base64(wv)
        );

        let missing_path = r"C:\definitely_nonexistent_vsd_dir\init.mp4";
        let err = classify_license_input(missing_path).unwrap_err();
        assert!(err.contains("not found"), "unexpected error: {err}");
        assert!(classify_license_input("   ").is_err());
        assert!(classify_license_input("not a valid input!").is_err());
    }

    #[test]
    fn decrypted_download_gate_requires_all_required_kids() {
        let kid_a = "00112233445566778899aabbccddeeff".to_owned();
        let kid_b = "11223344556677889900aabbccddeeff".to_owned();
        let key_val = "ffeeddccbbaa99887766554433221100".to_owned();

        // Clear or HLS AES streams do not need manual keys.
        assert!(can_start_decrypted_download(&EncryptionSummary::default(), None));
        assert!(can_start_decrypted_download(
            &EncryptionSummary {
                any_encrypted: true,
                has_hls_aes: true,
                ..Default::default()
            },
            None
        ));

        // Unsupported encryption disables normal decrypted download.
        assert!(!can_start_decrypted_download(
            &EncryptionSummary {
                any_encrypted: true,
                has_unsupported: Some("fairplay".to_owned()),
                ..Default::default()
            },
            None
        ));

        // CENC with 2 required KIDs needs both KIDs supplied without parse errors.
        let cenc_two = EncryptionSummary {
            any_encrypted: true,
            has_cenc: true,
            required_kids: vec![
                RequiredKidInfo {
                    kid: kid_a.clone(),
                    systems: vec![DrmSystem::Widevine],
                    pssh_boxes: Vec::new(),
                },
                RequiredKidInfo {
                    kid: kid_b.clone(),
                    systems: vec![DrmSystem::PlayReady],
                    pssh_boxes: Vec::new(),
                },
            ],
            ..Default::default()
        };
        assert!(!can_start_decrypted_download(&cenc_two, None));
        assert!(!can_start_decrypted_download(
            &cenc_two,
            Some(&Err("bad line".to_owned()))
        ));

        let mut partial = HashMap::new();
        partial.insert(kid_a, key_val.clone());
        assert!(!can_start_decrypted_download(&cenc_two, Some(&Ok(partial.clone()))));

        partial.insert(kid_b, key_val);
        assert!(can_start_decrypted_download(&cenc_two, Some(&Ok(partial))));
    }
}
