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

use std::{cmp::Ordering, fs, io::Read, path::Path, time::Duration};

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
    /// Aufnahmezeit als RFC3339-Zeichenkette: bevorzugt `fileCreatedAt`
    /// (Immichs Albumsortierfeld), dann `localDateTime`, dann `createdAt`
    /// als letzten Notfall. `None`, wenn die API gar kein Datum liefert.
    pub captured_at: Option<String>,
    /// Lokaler Aufnahmetag (`YYYY-MM-DD`) für die Auto-Gruppierung. Bevorzugt
    /// wird `localDateTime`, damit ein UTC-Datum die Tagesgrenze nicht verschiebt.
    pub captured_on: Option<String>,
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
    /// Immichs Albumsortierfeld (UTC-Zeitstempel der Aufnahme).
    #[serde(default, rename = "fileCreatedAt")]
    file_created_at: Option<String>,
    /// Timeline-Datum (Ortszeit); nur Fallback, weil pro Asset unterschiedliche
    /// Zeitzonen-Offsets angenommen werden können.
    #[serde(default, rename = "localDateTime")]
    local_date_time: Option<String>,
    /// Upload-Zeitpunkt; sortiert nur als letzter Notfall danach.
    #[serde(default, rename = "createdAt")]
    created_at: Option<String>,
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

/// Welche von Immich erzeugte Vorschau angefragt wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewSize {
    /// Kleines `WebP` für die Seitenleiste (≈250 px, sehr schnell).
    Sidebar,
    /// Großes JPEG für HEIC/RAW/AVIF als Finalbild (hier 1920×1440).
    Full,
}

impl PreviewSize {
    const fn query(self) -> &'static str {
        match self {
            Self::Sidebar => "thumbnail",
            Self::Full => "preview",
        }
    }
}

/// Endung der Cache-Datei für ein Asset.
///
/// Bei Formaten, die der `image`-Decoder lesen kann, ist das die
/// Original-Endung: das Nachladen ersetzt die Vorschau durch die
/// **unveränderten Original-Bytes**. Bei HEIC/HEIF/RAW/AVIF ist die finale
/// Datei immer ein JPEG — Immichs `thumbnail?size=preview` liefert bereits
/// ein vollständiges, nicht beschnittenes JPEG (Konvertierung auf dem Server).
/// So passt die Endung immer zum Inhalt (`page_mapper` prüft Magic Bytes).
#[must_use]
pub fn cache_extension(asset: &Asset) -> &'static str {
    asset_extension(asset).unwrap_or("jpg")
}

/// true ⇒ beim Drop `/original` nachladen; false ⇒ HEIC/RAW/AVIF, dort ist
/// Immichs großes Preview-JPEG bereits das konvertierte Finalbild.
#[must_use]
pub fn needs_original(asset: &Asset) -> bool {
    asset_extension(asset).is_some()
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

/// Assets eines Albums, über beide API-Generationen hinweg, **aufsteigend
/// nach Aufnahmedatum** (ältestes zuerst).
///
/// Immich <= v2 liefert `assets` inline in `GET /api/albums/{id}`.
/// Immich v3 hat das Feld entfernt; dort wird paginiert
/// `POST /api/search/metadata` mit `albumIds` benutzt. Die Suchantwort folgt
/// der Album-Einstellung `order` (`desc` = neuestes zuerst); die gewünschte
/// Buchreihenfolge ist immer aufsteigend, daher wird hier abschließend
/// unabhängig von der Server-Reihenfolge sortiert.
pub fn album_assets(config: &ImmichConfig, album_id: &str) -> Result<Vec<Asset>, ClientError> {
    let id = path_segment(album_id)?;
    let detail = fetch_text(config, &format!("/api/albums/{id}?withoutAssets=false"))?;
    let inline = parse_album_assets(&detail)?;
    let mut assets = if inline.is_empty() {
        search_album_assets(config, id)?
    } else {
        inline
    };
    sort_assets_by_date(&mut assets);
    Ok(assets)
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
                captured_on: capture_day(&item),
                captured_at: capture_time(&item),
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

/// Wählt das erste brauchbare Aufnahmedatum aus der Asset-Antwort.
///
/// **Verifiziert gegen Immich 3.4.2:** die Album-Reihenfolge (`order=desc`)
/// ist exakt `fileCreatedAt` absteigend (0 Verstöße über 279 Assets), während
/// `localDateTime` 30 Verstöße hat, weil pro Asset unterschiedliche
/// Zeitzonen-Offsets angenommen werden (hier +1 h bei DSLR-JPEGs, +2 h bei
/// iPhone-HEICs). Wir sortieren deshalb nach demselben Feld aufsteigend —
/// das entspricht exakt Immichs Album-Einstellung `order=asc`.
/// `createdAt` ist nur der Upload-Zeitpunkt (alle 279 Assets innerhalb weniger
/// Minuten) und wird deshalb zuletzt als Notfall verwendet.
fn capture_time(dto: &AssetDto) -> Option<String> {
    [
        dto.file_created_at.as_deref(),
        dto.local_date_time.as_deref(),
        dto.created_at.as_deref(),
    ]
    .into_iter()
    .flatten()
    .find(|value| !value.trim().is_empty())
    .map(str::to_owned)
}

/// Wählt den lokalen Kalendertag für die Auto-Gruppierung. Die Sortierung
/// bleibt bewusst bei `fileCreatedAt`; hier darf `localDateTime` den Vorzug
/// bekommen, weil es den tatsächlichen Aufnahmetag ohne UTC-Verschiebung trägt.
fn capture_day(dto: &AssetDto) -> Option<String> {
    [
        dto.local_date_time.as_deref(),
        dto.file_created_at.as_deref(),
        dto.created_at.as_deref(),
    ]
    .into_iter()
    .flatten()
    .find_map(date_prefix)
}

fn date_prefix(raw: &str) -> Option<String> {
    let bytes = raw.trim().as_bytes();
    if bytes.len() < 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes[..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let year = raw[0..4].parse::<u16>().ok()?;
    let month = raw[5..7].parse::<u8>().ok()?;
    let day = raw[8..10].parse::<u8>().ok()?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if day == 0 || day > max_day {
        return None;
    }
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

/// Sortiert Assets **aufsteigend nach Aufnahmedatum** (ältestes zuerst).
///
/// Die Reihenfolge der Immich-Suche richtet sich nach der Album-Einstellung
/// `order` (`desc` liefert neuestes zuerst, verifiziert gegen 3.4.2). Wir
/// sortieren deshalb unabhängig davon selbst. Assets ohne Datum stehen am
/// Ende; bei identischem Zeitstempel entscheidet die Asset-ID, damit die
/// Reihenfolge deterministisch und unabhängig von Thread/Server ist.
pub fn sort_assets_by_date(assets: &mut [Asset]) {
    assets.sort_by(|left, right| {
        let a = left.captured_at.as_deref().and_then(timestamp_millis);
        let b = right.captured_at.as_deref().and_then(timestamp_millis);
        match (a, b) {
            (Some(a), Some(b)) => a.cmp(&b).then_with(|| left.id.cmp(&right.id)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => left.id.cmp(&right.id),
        }
    });
}

/// RFC3339 → UTC-Millisekunden seit 1970, ohne `chrono`-Dependency.
///
/// Akzeptiert `Z`, `±HH:MM`, fehlende Zeitzone (als UTC) und 1–9
/// Nachkommastellen. Ungültige Werte ergeben `None` (Sortierung ans Ende).
/// Bewusst eine reine Funktion: keine Systemzeit, keine neue Abhängigkeit.
#[must_use]
pub fn timestamp_millis(raw: &str) -> Option<i64> {
    let bytes = raw.trim().as_bytes();
    // Feste Positionen: YYYY-MM-DD?HH:MM:SS (19 Zeichen).
    if bytes.len() < 19 {
        return None;
    }
    let year = digits(bytes, 0, 4)?;
    let month = digits(bytes, 5, 2)?;
    let day = digits(bytes, 8, 2)?;
    let hour = digits(bytes, 11, 2)?;
    let minute = digits(bytes, 14, 2)?;
    let second = digits(bytes, 17, 2)?;
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || (bytes[10] != b'T' && bytes[10] != b't' && bytes[10] != b' ')
        || bytes[13] != b':'
        || bytes[16] != b':'
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }

    let mut cursor = 19;
    let millis = if bytes.get(cursor) == Some(&b'.') {
        cursor += 1;
        let start = cursor;
        while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
            cursor += 1;
        }
        let fraction_len = cursor - start;
        if fraction_len == 0 || fraction_len > 9 {
            return None;
        }
        let mut fraction = 0_i64;
        for byte in bytes[start..cursor].iter().take(3) {
            fraction = fraction * 10 + i64::from(byte - b'0');
        }
        for _ in fraction_len..3 {
            fraction *= 10;
        }
        fraction
    } else {
        0_i64
    };

    // Zeitzonen-Offset in Minuten; `Z`/keine Angabe = UTC.
    let mut offset_minutes = 0_i64;
    match bytes.get(cursor) {
        Some(b'Z' | b'z') => cursor += 1,
        Some(b'+' | b'-') => {
            let sign = if bytes[cursor] == b'-' { -1 } else { 1 };
            if cursor + 6 > bytes.len() {
                return None;
            }
            let offset_hour = digits(bytes, cursor + 1, 2)?;
            let offset_minute = digits(bytes, cursor + 4, 2)?;
            if bytes[cursor + 3] != b':' || offset_hour > 23 || offset_minute > 59 {
                return None;
            }
            offset_minutes = sign * (offset_hour * 60 + offset_minute);
            cursor += 6;
        }
        Some(_) => return None,
        None => {}
    }
    if cursor != bytes.len() {
        return None;
    }

    let base = days_from_civil(year, month, day) * 86_400_000
        + hour * 3_600_000
        + minute * 60_000
        + second * 1000
        + millis;
    Some(base - offset_minutes * 60_000)
}

/// Liest genau `len` ASCII-Ziffern ab `start`.
fn digits(bytes: &[u8], start: usize, len: usize) -> Option<i64> {
    let slice = bytes.get(start..start + len)?;
    if !slice.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(
        slice
            .iter()
            .fold(0_i64, |value, byte| value * 10 + i64::from(byte - b'0')),
    )
}

/// Tage seit 1970-01-01 für ein Gregorianisches Datum (Hinnant, ohne Crate).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `GET /api/assets/{id}/thumbnail?size=…` — Bytes in eine Cache-Datei.
///
/// `Sidebar` (~250 px `WebP`) für die Ablage, `Full` (JPEG) als bereits
/// konvertiertes Finalbild für HEIC/RAW/AVIF. Der `size`-Wert kommt aus
/// `PreviewSize`, ist also nie nutzergesteuert (kein URL-Injection-Pfad).
pub fn download_preview(
    config: &ImmichConfig,
    asset_id: &str,
    size: PreviewSize,
    destination: &Path,
) -> Result<(), ClientError> {
    let id = path_segment(asset_id)?;
    fetch_to_file(
        config,
        &format!("/api/assets/{id}/thumbnail?size={}", size.query()),
        "image/*",
        destination,
    )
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
    fetch_to_file(
        config,
        &format!("/api/assets/{id}/original"),
        "application/octet-stream",
        destination,
    )
}

fn fetch_to_file(
    config: &ImmichConfig,
    path: &str,
    accept: &str,
    destination: &Path,
) -> Result<(), ClientError> {
    let mut reader = request(config, path, accept)?.into_reader();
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
            captured_on: capture_day(&dto),
            captured_at: capture_time(&dto),
            id: dto.id,
            mime: dto.mime,
            file_name: dto.file_name,
        })
        .collect())
}
