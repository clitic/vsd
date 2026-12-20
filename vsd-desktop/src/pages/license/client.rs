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

use crate::core::{drm::DrmSystem, http::build_http_client, non_empty_path, non_empty_str};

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
    if &bytes[4..8] != b"pssh" {
        return Err(format!(
            "Expected 'pssh' box type, found '{}'.",
            String::from_utf8_lossy(&bytes[4..8])
        ));
    }
    match hex::encode(&bytes[12..28]).as_str() {
        PLAYREADY_SYSTEM_ID_HEX => Ok(SystemId::PlayReady),
        WIDEVINE_SYSTEM_ID_HEX => Ok(SystemId::WideVine),
        id => Err(format!("System ID '{id}' is not supported.")),
    }
}

fn decode_pssh_base64(raw: &str) -> Result<Vec<u8>, base64::DecodeError> {
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD
        .decode(&compact)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&compact))
}

async fn collect_pssh_boxes(client: &Client, input: &str) -> Result<Vec<Vec<u8>>, String> {
    let raw_input = input.trim();
    if raw_input.is_empty() {
        return Err("Provide a playlist URL, local init.mp4 path, or Base64 PSSH.".to_owned());
    }
    let unquoted = raw_input
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw_input);
    let path = Path::new(unquoted);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |bytes: Vec<u8>| {
        if seen.insert(bytes.clone()) {
            out.push(bytes);
        }
    };

    if path.exists() {
        let bytes = fs::read(path)
            .await
            .map_err(|e| format!("Failed to read init file '{}': {e}", path.display()))?;
        for b in PsshBox::from_init(&bytes)
            .map_err(|e| format!("Failed to parse MP4 PSSH boxes: {e}"))?
            .boxes
        {
            push(b.data);
        }
    } else if let Ok(url) = unquoted.parse::<Url>()
        && matches!(url.scheme(), "http" | "https" | "file")
    {
        let dl = PlaylistDownloader::new(client);
        let mp = dl
            .parse(url.as_str(), false)
            .await
            .map_err(|e| format!("Failed to parse playlist: {e}"))?;
        for b64 in mp
            .metadata(dl.get_config())
            .await
            .map_err(|e| format!("Failed to extract stream PSSH metadata: {e}"))?
            .into_iter()
            .flat_map(|m| m.pssh)
        {
            push(
                base64::engine::general_purpose::STANDARD
                    .decode(&b64)
                    .map_err(|e| format!("Invalid PSSH base64 from manifest: {e}"))?,
            );
        }
    } else if let Ok(raw) = decode_pssh_base64(unquoted) {
        push(raw);
    } else if unquoted.contains('\\') || unquoted.contains('/') || unquoted.ends_with(".mp4") {
        return Err(format!("Init or playlist file not found: '{unquoted}'."));
    } else {
        return Err("Unable to determine input type (expected playlist URL, local init.mp4 path, or Base64 PSSH).".to_owned());
    }

    if out.is_empty() {
        return Err("No PSSH boxes found in the provided input.".to_owned());
    }
    Ok(out)
}

async fn load_cdm<T: Send + 'static>(
    system: &'static str,
    ext: &'static str,
    device: Option<&Path>,
    url: Option<&str>,
    loader: impl FnOnce(PathBuf) -> Result<T, String> + Send + 'static,
) -> Result<(T, Url), String> {
    let dev = non_empty_path(device)
        .ok_or_else(|| format!("{system} device ({ext}) path is required."))?
        .to_path_buf();
    let url_s =
        non_empty_str(url).ok_or_else(|| format!("{system} license server URL is required."))?;
    let license_url: Url = url_s
        .parse()
        .map_err(|e| format!("Invalid {system} URL '{url_s}': {e}"))?;
    let cdm = task::spawn_blocking(move || loader(dev))
        .await
        .map_err(|e| format!("{system} device loader task failed: {e}"))??;
    Ok((cdm, license_url))
}

async fn post_license(
    client: &Client,
    system: &'static str,
    url: &Url,
    content_type: Option<&'static str>,
    body: Vec<u8>,
) -> Result<vsd::reqwest::Response, String> {
    let mut req = client.post(url.clone()).body(body);
    if let Some(ct) = content_type {
        req = req.header(CONTENT_TYPE, ct);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("{system} license request failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!(
            "{system} license server returned {status} for {url}: {}",
            resp.text().await.unwrap_or_default()
        ));
    }
    Ok(resp)
}

async fn fetch_playready_keys(
    client: &Client,
    cdm: &playready::Cdm,
    url: &Url,
    pssh: &[u8],
) -> Result<Vec<LicenseKeyResult>, String> {
    let wrm = playready::Pssh::from_bytes(pssh)
        .map_err(|e| format!("Failed to parse PlayReady PSSH: {e}"))?
        .wrm_headers()
        .first()
        .cloned()
        .ok_or_else(|| "PlayReady PSSH contains no WRM headers.".to_owned())?;
    let challenge = cdm
        .get_license_challenge(wrm, None)
        .map_err(|e| format!("Failed to create PlayReady challenge: {e}"))?;
    let data = post_license(
        client,
        "PlayReady",
        url,
        Some("text/xml; charset=utf-8"),
        challenge.into_bytes(),
    )
    .await?
    .text()
    .await
    .map_err(|e| format!("Failed to read PlayReady response: {e}"))?;
    Ok(cdm
        .get_keys_from_challenge_response(&data)
        .map_err(|e| format!("Failed to decrypt PlayReady license keys: {e}"))?
        .into_iter()
        .map(|(kid, key)| LicenseKeyResult {
            system: DrmSystem::PlayReady,
            kid: kid.to_string(),
            key: key.to_string(),
        })
        .collect())
}

async fn fetch_widevine_keys(
    client: &Client,
    cdm: &widevine::Cdm,
    url: &Url,
    pssh: &[u8],
) -> Result<Vec<LicenseKeyResult>, String> {
    let parsed = widevine::Pssh::from_bytes(pssh)
        .map_err(|e| format!("Failed to parse Widevine PSSH: {e}"))?;
    let session = cdm
        .open()
        .get_license_request(parsed, widevine::LicenseType::STREAMING)
        .map_err(|e| format!("Failed to create Widevine challenge: {e}"))?;
    let challenge = session
        .challenge()
        .map_err(|e| format!("Failed to serialize Widevine challenge: {e}"))?;
    let data = post_license(client, "Widevine", url, None, challenge)
        .await?
        .bytes()
        .await
        .map_err(|e| format!("Failed to read Widevine response: {e}"))?;
    Ok(session
        .get_keys(&data)
        .map_err(|e| format!("Failed to decrypt Widevine license keys: {e}"))?
        .of_type(widevine::KeyType::CONTENT)
        .map(|k| LicenseKeyResult {
            system: DrmSystem::Widevine,
            kid: hex::encode(k.kid),
            key: hex::encode(&k.key),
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
    let (mut pssh_boxes, mut keys, mut warnings) = (Vec::new(), Vec::new(), Vec::new());
    let mut pr: Option<(playready::Cdm, Url)> = None;
    let mut wv: Option<(widevine::Cdm, Url)> = None;

    for bytes in pssh_data {
        let sys_id = match detect_pssh_system_id(&bytes) {
            Ok(id) => id,
            Err(err) => {
                warnings.push(err);
                continue;
            }
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let fetched = match sys_id {
            SystemId::PlayReady => {
                pssh_boxes.push((DrmSystem::PlayReady, b64));
                if req.skip_playready {
                    continue;
                }
                let (cdm, url) = match &pr {
                    Some(c) => c,
                    None => pr.insert(
                        load_cdm(
                            "PlayReady",
                            ".prd",
                            req.playready_device.as_deref(),
                            req.playready_url.as_deref(),
                            |p| {
                                playready::Device::from_prd(&p)
                                    .map(playready::Cdm::from_device)
                                    .map_err(|e| {
                                        format!("Failed to load PlayReady device (.prd): {e}")
                                    })
                            },
                        )
                        .await?,
                    ),
                };
                fetch_playready_keys(&client, cdm, url, &bytes).await?
            }
            SystemId::WideVine => {
                pssh_boxes.push((DrmSystem::Widevine, b64));
                if req.skip_widevine {
                    continue;
                }
                let (cdm, url) = match &wv {
                    Some(c) => c,
                    None => wv.insert(
                        load_cdm(
                            "Widevine",
                            ".wvd",
                            req.widevine_device.as_deref(),
                            req.widevine_url.as_deref(),
                            |p| {
                                let f = File::open(&p).map_err(|e| {
                                    format!("Failed to open Widevine device (.wvd): {e}")
                                })?;
                                widevine::Device::read_wvd(f)
                                    .map(widevine::Cdm::new)
                                    .map_err(|e| {
                                        format!("Failed to load Widevine device (.wvd): {e}")
                                    })
                            },
                        )
                        .await?,
                    ),
                };
                fetch_widevine_keys(&client, cdm, url, &bytes).await?
            }
            _ => continue,
        };
        for entry in fetched {
            if !keys.iter().any(|k: &LicenseKeyResult| {
                k.system == entry.system && k.kid == entry.kid && k.key == entry.key
            }) {
                keys.push(entry);
            }
        }
    }
    Ok(LicenseResponse {
        pssh_boxes,
        keys,
        warnings,
    })
}
