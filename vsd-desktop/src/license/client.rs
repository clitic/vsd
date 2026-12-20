use std::{
    collections::HashSet,
    fs::File,
    path::{Path, PathBuf},
};

use base64::Engine;
use vsd::{
    PlaylistDownloader,
    reqwest::{Client, Url, header::CONTENT_TYPE},
    tokio::{fs, task},
    vsd_mp4::pssh::{PsshBox, SystemId},
};

use crate::core::{
    drm::DrmSystem,
    http::build_http_client,
    util::{non_empty_path, non_empty_str},
};

const PLAYREADY_SYSTEM_ID_HEX: &str = "9a04f07998404286ab92e65be0885f95";
const WIDEVINE_SYSTEM_ID_HEX: &str = "edef8ba979d64acea3c827dcd51d21ed";

#[derive(Clone, Debug)]
pub(super) struct LicenseRequest {
    pub input: String,
    pub headers: Vec<(String, String)>,
    pub cookies_file: Option<PathBuf>,
    pub proxy: Option<String>,
    pub widevine_device: Option<PathBuf>,
    pub widevine_url: Option<String>,
    pub skip_widevine: bool,
    pub playready_device: Option<PathBuf>,
    pub playready_url: Option<String>,
    pub skip_playready: bool,
}

#[derive(Clone, Debug)]
pub(super) struct LicenseKeyResult {
    pub system: DrmSystem,
    pub kid: String,
    pub key: String,
}

#[derive(Clone, Debug)]
pub(super) struct LicenseResponse {
    pub pssh_boxes: Vec<(DrmSystem, String)>,
    pub keys: Vec<LicenseKeyResult>,
    pub warnings: Vec<String>,
}

fn detect_pssh_system_id(bytes: &[u8]) -> Result<SystemId, String> {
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
        PLAYREADY_SYSTEM_ID_HEX => Ok(SystemId::PlayReady),
        WIDEVINE_SYSTEM_ID_HEX => Ok(SystemId::WideVine),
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

    Err(
        "Unable to determine input type (expected playlist URL, local init.mp4 path, or Base64 PSSH)."
            .to_owned(),
    )
}

fn resolve_drm_credentials<'a>(
    system: &'static str,
    ext: &'static str,
    device: Option<&'a Path>,
    url: Option<&'a str>,
) -> Result<(&'a Path, Url), String> {
    let device_path = non_empty_path(device)
        .ok_or_else(|| format!("{system} device ({ext}) path is required."))?;
    let license_url_str =
        non_empty_str(url).ok_or_else(|| format!("{system} license server URL is required."))?;
    let license_url: Url = license_url_str
        .parse()
        .map_err(|e| format!("Invalid {system} URL '{license_url_str}': {e}"))?;
    Ok((device_path, license_url))
}

async fn post_license_request(
    client: &Client,
    system: &'static str,
    license_url: &Url,
    content_type: Option<&'static str>,
    body: Vec<u8>,
) -> Result<vsd::reqwest::Response, String> {
    let mut req = client.post(license_url.clone()).body(body);
    if let Some(ct) = content_type {
        req = req.header(CONTENT_TYPE, ct);
    }
    let response = req
        .send()
        .await
        .map_err(|e| format!("{system} license request failed: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        let err_body = response.text().await.unwrap_or_default();
        return Err(format!(
            "{system} license server returned {status} for {license_url}: {err_body}"
        ));
    }
    Ok(response)
}

async fn collect_pssh_boxes(client: &Client, input: &str) -> Result<Vec<Vec<u8>>, String> {
    let mut pssh_data: Vec<Vec<u8>> = Vec::new();
    let mut seen_raw: HashSet<Vec<u8>> = HashSet::new();

    match classify_license_input(input)? {
        LicenseInputKind::FilePath(path) => {
            let bytes = fs::read(path)
                .await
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
            let dl = PlaylistDownloader::new(client);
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

    if pssh_data.is_empty() {
        return Err("No PSSH boxes found in the provided input.".to_owned());
    }
    Ok(pssh_data)
}

async fn load_playready_cdm(
    device: Option<&Path>,
    url: Option<&str>,
) -> Result<(playready::Cdm, Url), String> {
    let (device_path, license_url) = resolve_drm_credentials("PlayReady", ".prd", device, url)?;
    let path_buf = device_path.to_path_buf();
    let loaded = task::spawn_blocking(move || {
        playready::Device::from_prd(&path_buf)
            .map_err(|e| format!("Failed to load PlayReady device (.prd): {e}"))
    })
    .await
    .map_err(|e| format!("PlayReady device loader task failed: {e}"))??;
    Ok((playready::Cdm::from_device(loaded), license_url))
}

async fn fetch_playready_keys(
    client: &Client,
    cdm: &playready::Cdm,
    license_url: &Url,
    pssh_bytes: &[u8],
) -> Result<Vec<LicenseKeyResult>, String> {
    let pssh = playready::Pssh::from_bytes(pssh_bytes)
        .map_err(|e| format!("Failed to parse PlayReady PSSH: {e}"))?;
    let wrm = pssh
        .wrm_headers()
        .first()
        .cloned()
        .ok_or_else(|| "PlayReady PSSH contains no WRM headers.".to_owned())?;
    let challenge = cdm
        .get_license_challenge(wrm, None)
        .map_err(|e| format!("Failed to create PlayReady challenge: {e}"))?;

    let response = post_license_request(
        client,
        "PlayReady",
        license_url,
        Some("text/xml; charset=utf-8"),
        challenge.into_bytes(),
    )
    .await?;
    let data = response
        .text()
        .await
        .map_err(|e| format!("Failed to read PlayReady response: {e}"))?;
    let keys = cdm
        .get_keys_from_challenge_response(&data)
        .map_err(|e| format!("Failed to decrypt PlayReady license keys: {e}"))?;

    Ok(keys
        .into_iter()
        .map(|(kid, key)| LicenseKeyResult {
            system: DrmSystem::PlayReady,
            kid: kid.to_string(),
            key: key.to_string(),
        })
        .collect())
}

async fn load_widevine_cdm(
    device: Option<&Path>,
    url: Option<&str>,
) -> Result<(widevine::Cdm, Url), String> {
    let (device_path, license_url) = resolve_drm_credentials("Widevine", ".wvd", device, url)?;
    let path_buf = device_path.to_path_buf();
    let loaded = task::spawn_blocking(move || {
        let file = File::open(&path_buf)
            .map_err(|e| format!("Failed to open Widevine device (.wvd): {e}"))?;
        widevine::Device::read_wvd(file)
            .map_err(|e| format!("Failed to load Widevine device (.wvd): {e}"))
    })
    .await
    .map_err(|e| format!("Widevine device loader task failed: {e}"))??;
    Ok((widevine::Cdm::new(loaded), license_url))
}

async fn fetch_widevine_keys(
    client: &Client,
    cdm: &widevine::Cdm,
    license_url: &Url,
    pssh_bytes: &[u8],
) -> Result<Vec<LicenseKeyResult>, String> {
    let pssh = widevine::Pssh::from_bytes(pssh_bytes)
        .map_err(|e| format!("Failed to parse Widevine PSSH: {e}"))?;
    let session = cdm
        .open()
        .get_license_request(pssh, widevine::LicenseType::STREAMING)
        .map_err(|e| format!("Failed to create Widevine challenge: {e}"))?;
    let challenge = session
        .challenge()
        .map_err(|e| format!("Failed to serialize Widevine challenge: {e}"))?;

    let response = post_license_request(client, "Widevine", license_url, None, challenge).await?;
    let data = response
        .bytes()
        .await
        .map_err(|e| format!("Failed to read Widevine response: {e}"))?;
    let keys = session
        .get_keys(&data)
        .map_err(|e| format!("Failed to decrypt Widevine license keys: {e}"))?;

    Ok(keys
        .of_type(widevine::KeyType::CONTENT)
        .map(|key| LicenseKeyResult {
            system: DrmSystem::Widevine,
            kid: hex::encode(key.kid),
            key: hex::encode(&key.key),
        })
        .collect())
}

pub(super) async fn request_license_keys(req: LicenseRequest) -> Result<LicenseResponse, String> {
    let client = build_http_client(
        &req.headers,
        None,
        req.cookies_file.as_deref(),
        req.proxy.as_deref(),
    )?;

    let pssh_data = collect_pssh_boxes(&client, &req.input).await?;

    let mut out_pssh = Vec::new();
    let mut out_keys = Vec::new();
    let mut warnings = Vec::new();

    let mut pr_state: Option<(playready::Cdm, Url)> = None;
    let mut wv_state: Option<(widevine::Cdm, Url)> = None;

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
                let (cdm, license_url) = match &pr_state {
                    Some(cached) => cached,
                    None => {
                        let loaded = load_playready_cdm(
                            req.playready_device.as_deref(),
                            req.playready_url.as_deref(),
                        )
                        .await?;
                        pr_state.insert(loaded)
                    }
                };
                extend_unique_keys(
                    &mut out_keys,
                    fetch_playready_keys(&client, cdm, license_url, &pssh_bytes).await?,
                );
            }
            SystemId::WideVine => {
                out_pssh.push((DrmSystem::Widevine, b64));
                if req.skip_widevine {
                    continue;
                }
                let (cdm, license_url) = match &wv_state {
                    Some(cached) => cached,
                    None => {
                        let loaded = load_widevine_cdm(
                            req.widevine_device.as_deref(),
                            req.widevine_url.as_deref(),
                        )
                        .await?;
                        wv_state.insert(loaded)
                    }
                };
                extend_unique_keys(
                    &mut out_keys,
                    fetch_widevine_keys(&client, cdm, license_url, &pssh_bytes).await?,
                );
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

fn extend_unique_keys(out: &mut Vec<LicenseKeyResult>, incoming: Vec<LicenseKeyResult>) {
    for entry in incoming {
        if !out
            .iter()
            .any(|k| k.system == entry.system && k.kid == entry.kid && k.key == entry.key)
        {
            out.push(entry);
        }
    }
}
