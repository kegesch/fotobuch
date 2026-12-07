//! HTTP-Client des `immich`-Slices: Albenliste, Asset-Liste, Original-Download.
//!
//! Nur REST-Aufrufe gegen die dokumentierte Immich-API mit `x-api-key`
//! (kein Immich-Code, keine Immich-Dependency — AGENTS.md §2/§8).
//! `ureq` ist blocking und läuft in `std::thread`s des Slices, ohne
//! Async-Framework (AGENTS.md §3.6).
//!
//! **Immich v3 (verifiziert gegen 3.4.2):** `AlbumResponseDto` enthält kein
//! `assets`-Feld mehr — siehe `https://immich.app/blog/v3-migration`. Die
//! Asset-Liste kommt stattdessen paginiert aus `POST /api/search/metadata`
//! mit `albumIds`. Für v2 bleibt der Inline-Pfad als Fallback erhalten.

use std::{fs, io::Read, path::Path, time::Duration};

use serde::Deserialize;
use thiserror::Error;

use super::store::ImmichConfig;

/// Globales Timeout pro Anfrage: große Originale brauchen Luft.
const TIMEOUT: Duration = Duration::from_secs(120);
/// Seitengröße für `POST /api/search/metadata` (mit 1000 gegen 3.4.2 geprüft).
const SEARCH_PAGE_SIZE: usize = 1000;
/// Schutz gegen Endlosschleifen bei unerwarteten Server-Antworten.
const SEARCH_MAX_PAGES: usize = 200;

/// Ein Album in der Auswahlliste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Album {
    /// Immich-Album-ID (UUID).
    pub id: String,
    /// Anzeigename; fällt auf die ID zurück, falls leer.
    pub name: String,
}

/// Ein Bild-Asset eines Albums (Videos sind bereits herausgefiltert).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    /// Immich-Asset-ID (UUID).
    pub id: String,
    /// `originalMimeType`, falls von der API geliefert.
    pub mime: Option<String>,
    /// `originalFileName`, als Fallback für die Dateiendung.
    pub file_name: Option<String>,
}

/// Fehler bei der Kommunikation mit Immich.
#[derive(Debug, Error)]
pub enum ClientError {
    /// Basis-URL ist leer oder hat kein http(s)-Scheme.
    #[error("Ungültige Basis-URL: {0}")]
    InvalidBaseUrl(String),
    /// ID enthält unzulässige Zeichen für einen URL-Pfad.
    #[error("Ungültige Immich-ID: {0}")]
    InvalidId(String),
    /// Transport-/Protokollfehler von `ureq`.
    #[error("HTTP-Anfrage fehlgeschlagen: {0}")]
    Http(ureq::Error),
    /// Immich hat mit einem Fehlerstatus geantwortet.
    #[error("Immich antwortete mit HTTP {0}")]
    Status(u16),
    /// Antwort konnte nicht gelesen oder die Datei nicht geschrieben werden.
    #[error("E/A-Fehler: {0}")]
    Io(#[from] std::io::Error),
    /// Antwort war kein gültiges JSON.
    #[error("Ungültige Immich-Antwort: {0}")]
    Json(#[from] serde_json::Error),
}

impl ClientError {
    /// Meldung für die Statuszeile, mit Hinweis auf fehlende Key-Rechte.
    ///
    /// Verifiziert gegen Immich 3.4.2: `GET /api/assets/{id}/original`
    /// antwortet mit `403 {"message":"Missing required permission: asset.download"}`,
    /// wenn der API-Key nur `album.read` + `asset.read` hat.
    #[must_use]
    pub fn user_message(&self) -> String {
        match self {
            Self::Status(401) => "HTTP 401: API-Key ungültig oder abgelaufen".to_owned(),
            Self::Status(403) => {
                "HTTP 403: dem API-Key fehlt eine Berechtigung (album.read, asset.read, asset.download)".to_owned()
            }
            other => other.to_string(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct AlbumDto {
    #[serde(default)]
    id: String,
    #[serde(default, rename = "albumName")]
    album_name: String,
}

#[derive(Debug, Deserialize)]
struct AlbumDetailDto {
    #[serde(default)]
    assets: Vec<AssetDto>,
}

#[derive(Debug, Deserialize)]
struct AssetDto {
    #[serde(default)]
    id: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default, rename = "originalMimeType")]
    mime: Option<String>,
    #[serde(default, rename = "originalFileName")]
    file_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SearchDto {
    #[serde(default)]
    assets: SearchAssetsDto,
}

#[derive(Debug, Default, Deserialize)]
struct SearchAssetsDto {
    #[serde(default)]
    items: Vec<AssetDto>,
    /// `nextPage` ist bei 3.4.2 eine Seitennummer, kann aber auch ein
    /// String oder `null` sein — deshalb als `Value` lesen.
    #[serde(default, rename = "nextPage")]
    next_page: Option<serde_json::Value>,
}

/// Eine ausgewertete Seite von `POST /api/search/metadata`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchPage {
    /// Bild-Assets dieser Seite.
    pub assets: Vec<Asset>,
    /// Nächste Seitennummer, falls der Server weitere Seiten meldet.
    pub next_page: Option<usize>,
}

/// Entfernt Whitespace, abschließende Slashes und ein optionales `/api`.
///
/// Ohne Schema wird `http://` angenommen — selbst gehostete Instanzen
/// (z. B. `umbrel.local:2283`) werden oft so angegeben und haben ohnehin
/// ein selbstsigniertes Zertifikat.
#[must_use]
pub fn normalize_base_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("http://{trimmed}")
    };
    let without_slash = with_scheme.trim_end_matches('/');
    without_slash
        .strip_suffix("/api")
        .unwrap_or(without_slash)
        .trim_end_matches('/')
        .to_owned()
}

/// Prüft die Basis-URL auf ein http(s)-Scheme und einen nichtleeren Host.
pub fn validate_base_url(raw: &str) -> Result<String, ClientError> {
    let url = normalize_base_url(raw);
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    if let Some(host) = rest {
        if !host.is_empty() && !host.chars().any(char::is_whitespace) {
            return Ok(url);
        }
    }
    Err(ClientError::InvalidBaseUrl(raw.trim().to_owned()))
}

/// Endung, mit der ein Asset in den Cache geschrieben werden darf.
///
/// Die Liste muss mit `photos::use_case::is_image` übereinstimmen: nur diese
/// Endungen kommen danach in die Ablage und werden von `image` dekodiert
/// (`page_mapper` re-kodiert Fremdformate für den `.mcfx`-BLOB nach PNG).
#[must_use]
pub fn asset_extension(asset: &Asset) -> Option<&'static str> {
    asset.mime.as_deref().map_or_else(
        || asset.file_name.as_deref().and_then(extension_for_name),
        extension_for_mime,
    )
}

fn extension_for_mime(mime: &str) -> Option<&'static str> {
    match mime.trim().to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/png" | "image/x-png" => Some("png"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        "image/bmp" | "image/x-ms-bmp" => Some("bmp"),
        "image/tiff" => Some("tiff"),
        _ => None,
    }
}

fn extension_for_name(name: &str) -> Option<&'static str> {
    let ext = name.rsplit('.').next().unwrap_or_default();
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Some("jpg"),
        "png" => Some("png"),
        "webp" => Some("webp"),
        "gif" => Some("gif"),
        "bmp" => Some("bmp"),
        "tif" | "tiff" => Some("tiff"),
        _ => None,
    }
}

fn path_segment(id: &str) -> Result<&str, ClientError> {
    let valid = !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if valid {
        Ok(id)
    } else {
        Err(ClientError::InvalidId(id.to_owned()))
    }
}

fn map_http_error(error: ureq::Error) -> ClientError {
    match error {
        ureq::Error::StatusCode(code) => ClientError::Status(code),
        other => ClientError::Http(other),
    }
}

fn agent() -> ureq::Agent {
    // Bewusst kein Env-Proxy: die App spricht die vom Nutzer konfigurierte
    // eigene Instanz direkt an. Das hält das Verhalten (und die Tests)
    // unabhängig von HTTP_PROXY/NO_PROXY der Umgebung.
    ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(TIMEOUT))
        .build()
        .new_agent()
}

fn request(config: &ImmichConfig, path: &str, accept: &str) -> Result<ureq::Body, ClientError> {
    let base = validate_base_url(&config.base_url)?;
    let url = format!("{base}{path}");
    let response = agent()
        .get(&url)
        .header("x-api-key", config.api_key.as_str())
        .header("Accept", accept)
        .call()
        .map_err(map_http_error)?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(ClientError::Status(status));
    }
    Ok(response.into_body())
}

fn fetch_text(config: &ImmichConfig, path: &str) -> Result<String, ClientError> {
    let mut reader = request(config, path, "application/json")?.into_reader();
    let mut text = String::new();
    reader.read_to_string(&mut text)?;
    Ok(text)
}

fn post_text(config: &ImmichConfig, path: &str, body: &str) -> Result<String, ClientError> {
    let base = validate_base_url(&config.base_url)?;
    let url = format!("{base}{path}");
    let response = agent()
        .post(&url)
        .header("x-api-key", config.api_key.as_str())
        .header("Accept", "application/json")
        .header("Content-Type", "application/json")
        .send(body)
        .map_err(map_http_error)?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(ClientError::Status(status));
    }
    let mut reader = response.into_body().into_reader();
    let mut text = String::new();
    reader.read_to_string(&mut text)?;
    Ok(text)
}

/// `GET /api/albums` — Alben des API-Key-Besitzers.
pub fn list_albums(config: &ImmichConfig) -> Result<Vec<Album>, ClientError> {
    parse_albums(&fetch_text(config, "/api/albums")?)
}

/// Assets eines Albums, über beide API-Generationen hinweg.
///
/// Immich <= v2 liefert `assets` inline in `GET /api/albums/{id}`.
/// Immich v3 hat das Feld entfernt; dort wird paginiert
/// `POST /api/search/metadata` mit `albumIds` benutzt.
pub fn album_assets(config: &ImmichConfig, album_id: &str) -> Result<Vec<Asset>, ClientError> {
    let id = path_segment(album_id)?;
    let detail = fetch_text(config, &format!("/api/albums/{id}?withoutAssets=false"))?;
    let inline = parse_album_assets(&detail)?;
    if !inline.is_empty() {
        return Ok(inline);
    }
    search_album_assets(config, id)
}

fn search_album_assets(config: &ImmichConfig, album_id: &str) -> Result<Vec<Asset>, ClientError> {
    let mut assets = Vec::new();
    let mut page = 1_usize;
    for _ in 0..SEARCH_MAX_PAGES {
        let body = serde_json::json!({
            "albumIds": [album_id],
            "page": page,
            "size": SEARCH_PAGE_SIZE,
            "type": "IMAGE",
        });
        let text = post_text(config, "/api/search/metadata", &body.to_string())?;
        let parsed = parse_search_page(&text)?;
        let got = parsed.assets.len();
        assets.extend(parsed.assets);
        let Some(next) = parsed.next_page else {
            break;
        };
        if next <= page || got == 0 {
            break;
        }
        page = next;
    }
    Ok(assets)
}

/// Reine Auswertung einer `search/metadata`-Seite (für Tests ohne Netzwerk).
pub fn parse_search_page(json: &str) -> Result<SearchPage, ClientError> {
    let dto: SearchDto = serde_json::from_str(json)?;
    Ok(SearchPage {
        assets: dto
            .assets
            .items
            .into_iter()
            .filter(|item| !item.id.is_empty() && item.kind.eq_ignore_ascii_case("IMAGE"))
            .map(|item| Asset {
                id: item.id,
                mime: item.mime,
                file_name: item.file_name,
            })
            .collect(),
        next_page: dto.assets.next_page.as_ref().and_then(next_page_number),
    })
}

fn next_page_number(value: &serde_json::Value) -> Option<usize> {
    value
        .as_u64()
        .and_then(|number| usize::try_from(number).ok())
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
}

/// `GET /api/assets/{id}/original` — vollständige Bytes in eine Cache-Datei.
///
/// Die Datei bleibt vollständig erhalten (AGENTS.md §2): der `.mcfx`-Export
/// liest sie später unverändert als BLOB-Zeile.
pub fn download_original(
    config: &ImmichConfig,
    asset_id: &str,
    destination: &Path,
) -> Result<(), ClientError> {
    let id = path_segment(asset_id)?;
    let mut reader = request(
        config,
        &format!("/api/assets/{id}/original"),
        "application/octet-stream",
    )?
    .into_reader();
    let mut file = fs::File::create(destination)?;
    std::io::copy(&mut reader, &mut file)?;
    Ok(())
}

/// Reine JSON-Auswertung der Albenliste (für Tests ohne Netzwerk).
pub fn parse_albums(json: &str) -> Result<Vec<Album>, ClientError> {
    let dtos: Vec<AlbumDto> = serde_json::from_str(json)?;
    Ok(dtos
        .into_iter()
        .filter(|dto| !dto.id.is_empty())
        .map(|dto| {
            let name = if dto.album_name.is_empty() {
                dto.id.clone()
            } else {
                dto.album_name
            };
            Album { id: dto.id, name }
        })
        .collect())
}

/// Reine JSON-Auswertung eines Albums (für Tests ohne Netzwerk).
pub fn parse_album_assets(json: &str) -> Result<Vec<Asset>, ClientError> {
    let detail: AlbumDetailDto = serde_json::from_str(json)?;
    Ok(detail
        .assets
        .into_iter()
        .filter(|dto| !dto.id.is_empty() && dto.kind.eq_ignore_ascii_case("IMAGE"))
        .map(|dto| Asset {
            id: dto.id,
            mime: dto.mime,
            file_name: dto.file_name,
        })
        .collect())
}
