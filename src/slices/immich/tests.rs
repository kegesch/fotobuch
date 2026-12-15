//! Tests des `immich`-Slices. **Kein Netzwerk nach draußen**: HTTP wird gegen
//! einen lokalen `TcpListener`-Mock geprüft, der Rest sind reine Funktionen.

use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    sync::mpsc,
    thread,
    time::Duration,
};

use super::{
    client,
    client::{Album, Asset},
    store::{self, ImmichConfig},
    use_case,
};

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("fotobuch-immich-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    dir
}

fn asset(mime: Option<&str>, file_name: Option<&str>) -> Asset {
    Asset {
        id: "a1".to_owned(),
        mime: mime.map(str::to_owned),
        file_name: file_name.map(str::to_owned),
        captured_at: None,
        captured_on: None,
    }
}

fn dated_asset(id: &str, captured_at: Option<&str>) -> Asset {
    Asset {
        id: id.to_owned(),
        mime: Some("image/jpeg".to_owned()),
        file_name: None,
        captured_at: captured_at.map(str::to_owned),
        captured_on: captured_at.map(|value| value.get(..10).unwrap_or_default().to_owned()),
    }
}

/// Minimaler HTTP/1.1-Server: beantwortet genau `requests` Verbindungen.
///
/// Liest auch den Request-Body vollständig mit, damit ein POST nicht gegen
/// eine vorzeitig geschlossene Verbindung läuft.
fn mock_server(
    requests: usize,
    mut handler: impl FnMut(&str) -> (u16, Vec<u8>) + Send + 'static,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("lokalen Port binden");
    let port = listener.local_addr().expect("lokale Adresse").port();
    thread::spawn(move || {
        for _ in 0..requests {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut buffer = Vec::new();
            let mut chunk = [0_u8; 1024];
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        buffer.extend_from_slice(&chunk[..count]);
                        let Some(header_end) = buffer
                            .windows(4)
                            .position(|window| window == b"\r\n\r\n")
                            .map(|index| index + 4)
                        else {
                            continue;
                        };
                        let headers = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
                        let content_length = headers
                            .lines()
                            .find_map(|line| {
                                let lower = line.to_ascii_lowercase();
                                lower
                                    .strip_prefix("content-length:")
                                    .and_then(|value| value.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if buffer.len() >= header_end + content_length {
                            break;
                        }
                    }
                }
            }
            let request = String::from_utf8_lossy(&buffer).into_owned();
            let (status, body) = handler(&request);
            let header = format!(
                "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    format!("http://127.0.0.1:{port}")
}

#[test]
fn config_roundtrip_and_debug_redacts_key() {
    let dir = temp_dir("config");
    let path = dir.join("immich.json");
    let config = ImmichConfig {
        base_url: "https://immich.example.com".to_owned(),
        api_key: "top-secret".to_owned(),
    };
    store::save(&path, &config).expect("Speichern funktioniert");
    let loaded = store::load(&path)
        .expect("Laden funktioniert")
        .expect("Datei vorhanden");
    assert_eq!(loaded, config);
    let debug = format!("{loaded:?}");
    assert!(
        !debug.contains("top-secret"),
        "API-Key darf nicht im Debug erscheinen"
    );
    assert!(debug.contains("api_key_set: true"));
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn missing_config_is_not_an_error() {
    let dir = temp_dir("missing");
    assert!(store::load(&dir.join("nicht-da.json"))
        .expect("Laden funktioniert")
        .is_none());
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn old_config_without_fields_still_loads() {
    let dir = temp_dir("old-config");
    let path = dir.join("immich.json");
    fs::write(&path, "{}").expect("Fixture schreibbar");
    let loaded = store::load(&path)
        .expect("Laden funktioniert")
        .expect("Datei vorhanden");
    assert_eq!(loaded, ImmichConfig::default());
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn normalize_and_validate_base_url() {
    assert_eq!(
        client::normalize_base_url("  https://x.example/api/  "),
        "https://x.example"
    );
    assert_eq!(
        client::normalize_base_url("http://127.0.0.1:2283/"),
        "http://127.0.0.1:2283"
    );
    assert_eq!(
        client::normalize_base_url("umbrel.local:2283"),
        "http://umbrel.local:2283"
    );
    assert!(client::validate_base_url("umbrel.local:2283").is_ok());
    assert!(client::validate_base_url("https://x.example").is_ok());
    assert!(client::validate_base_url("file:///etc/passwd").is_err());
    assert!(client::validate_base_url("").is_err());
    assert!(client::validate_base_url("https://").is_err());
    assert!(client::validate_base_url("https://a b").is_err());
}

#[test]
fn asset_extension_maps_supported_formats() {
    assert_eq!(
        client::asset_extension(&asset(Some("image/jpeg"), None)),
        Some("jpg")
    );
    assert_eq!(
        client::asset_extension(&asset(Some("image/PNG"), None)),
        Some("png")
    );
    assert_eq!(
        client::asset_extension(&asset(Some("image/webp"), None)),
        Some("webp")
    );
    assert_eq!(
        client::asset_extension(&asset(Some("image/heic"), None)),
        None
    );
    assert_eq!(
        client::asset_extension(&asset(None, Some("IMG_001.JPG"))),
        Some("jpg")
    );
    assert_eq!(
        client::asset_extension(&asset(None, Some("clip.mp4"))),
        None
    );
}

#[test]
fn parse_albums_uses_id_as_name_fallback() {
    let json =
        r#"[{"id":"a1","albumName":"Urlaub"},{"id":"a2","albumName":""},{"albumName":"ohne id"}]"#;
    let albums = client::parse_albums(json).expect("gueltiges JSON");
    assert_eq!(albums.len(), 2);
    assert_eq!(albums[0].name, "Urlaub");
    assert_eq!(albums[1].name, "a2");
}

#[test]
fn parse_album_assets_filters_videos() {
    let json = r#"{"assets":[
        {"id":"i1","type":"IMAGE","originalMimeType":"image/jpeg","originalFileName":"a.jpg"},
        {"id":"v1","type":"VIDEO","originalMimeType":"video/mp4","originalFileName":"a.mp4"},
        {"id":"i2","type":"IMAGE","originalFileName":"b.png"}
    ]}"#;
    let assets = client::parse_album_assets(json).expect("gueltiges JSON");
    assert_eq!(assets.len(), 2);
    assert_eq!(assets[0].id, "i1");
    assert!(assets[1].mime.is_none());
}

#[test]
fn prepare_config_trims_and_rejects_empty_key() {
    let raw = ImmichConfig {
        base_url: " https://x.example/api/ ".to_owned(),
        api_key: "  key  ".to_owned(),
    };
    let prepared = use_case::prepare_config(&raw).expect("gueltige Zugangsdaten");
    assert_eq!(prepared.base_url, "https://x.example");
    assert_eq!(prepared.api_key, "key");

    let no_key = ImmichConfig {
        base_url: "https://x.example".to_owned(),
        api_key: "   ".to_owned(),
    };
    assert!(use_case::prepare_config(&no_key).is_err());
}

#[test]
fn dir_and_snapshot_keys_are_stable() {
    assert_eq!(use_case::safe_dir_name("a/b:c"), "a_b_c");
    assert_eq!(use_case::safe_dir_name(""), "album");
    let one = vec![Asset {
        id: "a".to_owned(),
        mime: None,
        file_name: None,
        captured_at: None,
        captured_on: None,
    }];
    let two = vec![Asset {
        id: "b".to_owned(),
        mime: None,
        file_name: None,
        captured_at: None,
        captured_on: None,
    }];
    assert_eq!(use_case::snapshot_key(&one), use_case::snapshot_key(&one));
    assert_ne!(use_case::snapshot_key(&one), use_case::snapshot_key(&two));
    assert_eq!(use_case::snapshot_key(&one).len(), 16);
}

#[test]
fn http_client_sends_api_key_and_downloads_original() {
    let base = mock_server(2, |request| {
        if !request.contains("x-api-key: test-key") {
            return (401, b"unauthorized".to_vec());
        }
        if request.contains("GET /api/albums ") {
            return (200, br#"[{"id":"a1","albumName":"Urlaub"}]"#.to_vec());
        }
        if request.contains("GET /api/assets/asset-1/original ") {
            return (200, b"\xff\xd8\xff\xe0JPEG-BYTES".to_vec());
        }
        (404, b"not found".to_vec())
    });
    let config = ImmichConfig {
        base_url: base,
        api_key: "test-key".to_owned(),
    };
    let albums = client::list_albums(&config).expect("Albenliste");
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].name, "Urlaub");

    let dir = temp_dir("http");
    let destination = dir.join("asset-1.jpg");
    client::download_original(&config, "asset-1", &destination).expect("Original-Download");
    assert_eq!(
        fs::read(&destination).expect("Bytes lesen"),
        b"\xff\xd8\xff\xe0JPEG-BYTES"
    );
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn loader_delivers_albums_from_the_worker_thread() {
    let base = mock_server(1, |request| {
        if request.contains("x-api-key: test-key") {
            (200, br#"[{"id":"a1","albumName":"Urlaub"}]"#.to_vec())
        } else {
            (401, Vec::new())
        }
    });
    let mut loader = use_case::ImmichLoader::new();
    let config = ImmichConfig {
        base_url: base,
        api_key: "test-key".to_owned(),
    };
    assert!(
        loader.request_albums(config),
        "Auftrag muss angenommen werden"
    );
    assert!(loader.is_pending());

    let mut outcome = None;
    for _ in 0..200 {
        if let Some(result) = loader.try_recv() {
            outcome = Some(result);
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!loader.is_pending(), "Auftrag muss abgeschlossen sein");
    match outcome {
        Some(use_case::WorkResult::Albums(albums)) => {
            assert_eq!(albums.len(), 1);
            assert_eq!(albums[0].name, "Urlaub");
        }
        other => panic!("unerwartetes Ergebnis: {other:?}"),
    }
}

#[test]
fn http_client_reports_status_error() {
    let base = mock_server(1, |request| {
        if request.contains("x-api-key: test-key") {
            (200, b"[]".to_vec())
        } else {
            (401, Vec::new())
        }
    });
    let config = ImmichConfig {
        base_url: base,
        api_key: "wrong".to_owned(),
    };
    let error = client::list_albums(&config).expect_err("Fehler erwartet");
    assert!(matches!(error, client::ClientError::Status(401)));
}

#[test]
fn parse_search_page_handles_nextpage_forms_and_filters_video() {
    let numeric = r#"{"assets":{"total":2,"count":2,"items":[
        {"id":"i1","type":"IMAGE","originalMimeType":"image/jpeg"},
        {"id":"v1","type":"VIDEO","originalMimeType":"video/mp4"}],"nextPage":2}}"#;
    let page = client::parse_search_page(numeric).expect("gueltiges JSON");
    assert_eq!(page.assets.len(), 1);
    assert_eq!(page.assets[0].id, "i1");
    assert_eq!(page.next_page, Some(2));

    let as_string = r#"{"assets":{"items":[],"nextPage":"3"}}"#;
    assert_eq!(
        client::parse_search_page(as_string)
            .expect("gueltiges JSON")
            .next_page,
        Some(3)
    );
    let last = r#"{"assets":{"items":[],"nextPage":null}}"#;
    assert_eq!(
        client::parse_search_page(last)
            .expect("gueltiges JSON")
            .next_page,
        None
    );
}

#[test]
fn status_403_explains_missing_permission() {
    let message = client::ClientError::Status(403).user_message();
    assert!(message.contains("403"));
    assert!(message.contains("asset.download"));
}

#[test]
fn timestamp_millis_parses_rfc3339_variants() {
    assert_eq!(client::timestamp_millis("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(client::timestamp_millis("1970-01-01T00:00:00"), Some(0));
    assert_eq!(
        client::timestamp_millis("1970-01-01T00:00:00.4Z"),
        Some(400)
    );
    assert_eq!(
        client::timestamp_millis("1970-01-01T00:00:00.40Z"),
        Some(400)
    );
    assert_eq!(
        client::timestamp_millis("1970-01-01T00:00:00.402123Z"),
        Some(402)
    );
    // Zeitzonen-Offsets werden nach UTC normalisiert, nicht lexikalisch verglichen.
    assert_eq!(
        client::timestamp_millis("2026-07-24T11:13:09.402Z"),
        client::timestamp_millis("2026-07-24T13:13:09.402+02:00")
    );
    assert_eq!(
        client::timestamp_millis("2026-07-24T11:13:09.402Z"),
        client::timestamp_millis("2026-07-24T06:13:09.402-05:00")
    );
    assert!(
        client::timestamp_millis("2026-07-24T11:13:09.402Z")
            < client::timestamp_millis("2026-08-09T19:39:49.000Z")
    );
    for invalid in [
        "nonsense",
        "2026-13-01T00:00:00Z",
        "1970-01-01T00:00:00Zjunk",
        "1970-01-01T24:00:00Z",
        "1970-01-01T00:00:00.",
    ] {
        assert_eq!(client::timestamp_millis(invalid), None, "für {invalid}");
    }
}

#[test]
fn capture_time_uses_immich_album_sort_field_and_falls_back() {
    // `fileCreatedAt` gewinnt vor `localDateTime` und `createdAt`
    // (Immich sortiert das Album selbst nach `fileCreatedAt`).
    let full = r#"{"assets":{"items":[{"id":"i1","type":"IMAGE",
        "localDateTime":"2026-07-24T13:13:09.402+02:00",
        "fileCreatedAt":"2026-07-24T11:13:09.402Z",
        "createdAt":"2026-08-09T19:43:24.853Z"}]}}"#;
    let page = client::parse_search_page(full).expect("gueltiges JSON");
    assert_eq!(
        page.assets[0].captured_at.as_deref(),
        Some("2026-07-24T11:13:09.402Z")
    );

    // Ohne `fileCreatedAt` bleibt `localDateTime` als Fallback erhalten.
    let without_file = r#"{"assets":{"items":[{"id":"i2","type":"IMAGE",
        "localDateTime":"2026-07-24T13:13:09.402+02:00",
        "createdAt":"2026-08-09T19:43:24.853Z"}]}}"#;
    let page = client::parse_search_page(without_file).expect("gueltiges JSON");
    assert_eq!(
        page.assets[0].captured_at.as_deref(),
        Some("2026-07-24T13:13:09.402+02:00")
    );
}

#[test]
fn capture_day_prefers_local_date_and_falls_back_to_file_created_at() {
    let local = r#"{"assets":{"items":[{"id":"i1","type":"IMAGE",
        "localDateTime":"2026-07-24T23:30:00+02:00",
        "fileCreatedAt":"2026-07-24T21:30:00.000Z"}]}}"#;
    let page = client::parse_search_page(local).expect("gueltiges JSON");
    assert_eq!(page.assets[0].captured_on.as_deref(), Some("2026-07-24"));

    let utc = r#"{"assets":{"items":[{"id":"i2","type":"IMAGE",
        "fileCreatedAt":"2026-07-25T21:30:00.000Z"}]}}"#;
    let page = client::parse_search_page(utc).expect("gueltiges JSON");
    assert_eq!(page.assets[0].captured_on.as_deref(), Some("2026-07-25"));
}

#[test]
fn assets_are_sorted_oldest_first_with_deterministic_ties() {
    let mut assets = vec![
        dated_asset("neu", Some("2026-08-09T19:39:49.000Z")),
        dated_asset("alt", Some("2026-07-24T11:13:09.402Z")),
        dated_asset("mitte_b", Some("2026-08-01T00:00:00Z")),
        dated_asset("mitte_a", Some("2026-08-01T00:00:00Z")),
        dated_asset("ohne_datum", None),
    ];
    client::sort_assets_by_date(&mut assets);
    let ids: Vec<&str> = assets.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, ["alt", "mitte_a", "mitte_b", "neu", "ohne_datum"]);
}

#[test]
fn album_assets_reverses_desc_server_order_across_pages() {
    let mut page_no = 0_usize;
    let base = mock_server(3, move |request| {
        if request.contains("GET /api/albums/") {
            return (200, br#"{"assetCount":2,"assets":[]}"#.to_vec());
        }
        // Der Server liefert (Album order=desc) das neueste Bild zuerst.
        page_no += 1;
        if page_no == 1 {
            return (
                200,
                br#"{"assets":{"items":[{"id":"neu","type":"IMAGE","originalMimeType":"image/jpeg","fileCreatedAt":"2026-08-09T19:39:49.000Z","localDateTime":"2026-08-09T21:39:49.000+02:00"}],"nextPage":2}}"#
                    .to_vec(),
            );
        }
        (
            200,
            br#"{"assets":{"items":[{"id":"alt","type":"IMAGE","originalMimeType":"image/jpeg","fileCreatedAt":"2026-07-24T11:13:09.402Z","localDateTime":"2026-07-24T13:13:09.402+02:00"}],"nextPage":null}}"#
                .to_vec(),
        )
    });
    let config = ImmichConfig {
        base_url: base,
        api_key: "test-key".to_owned(),
    };
    let assets = client::album_assets(&config, "album-1").expect("v3-Assets");
    assert_eq!(assets.len(), 2);
    assert_eq!(assets[0].id, "alt", "aeltestes muss zuerst kommen");
    assert_eq!(assets[1].id, "neu");
}

#[test]
fn album_assets_uses_v2_inline_response() {
    let base = mock_server(1, |_request| {
        (
            200,
            br#"{"assetCount":1,"assets":[
                {"id":"i1","type":"IMAGE","originalMimeType":"image/jpeg","originalFileName":"a.jpg"}]}"#
                .to_vec(),
        )
    });
    let config = ImmichConfig {
        base_url: base,
        api_key: "test-key".to_owned(),
    };
    let assets = client::album_assets(&config, "album-1").expect("Inline-Assets");
    assert_eq!(assets.len(), 1);
    assert_eq!(assets[0].id, "i1");
}

#[test]
fn album_assets_falls_back_to_v3_search_with_pagination() {
    let mut post_count = 0_usize;
    let base = mock_server(3, move |request| {
        if request.contains("GET /api/albums/") {
            // Immich v3: kein `assets`-Feld mehr, nur `assetCount`.
            return (200, br#"{"assetCount":2,"assets":[]}"#.to_vec());
        }
        if request.contains("POST /api/search/metadata") {
            post_count += 1;
            if post_count == 1 {
                return (
                    200,
                    br#"{"assets":{"items":[{"id":"i1","type":"IMAGE","originalMimeType":"image/jpeg"}],"nextPage":2}}"#
                        .to_vec(),
                );
            }
            return (
                200,
                br#"{"assets":{"items":[{"id":"i2","type":"IMAGE","originalMimeType":"image/png"}],"nextPage":null}}"#
                    .to_vec(),
            );
        }
        (404, Vec::new())
    });
    let config = ImmichConfig {
        base_url: base,
        api_key: "test-key".to_owned(),
    };
    let assets = client::album_assets(&config, "album-1").expect("v3-Assets");
    assert_eq!(assets.len(), 2);
    assert_eq!(assets[0].id, "i1");
    assert_eq!(assets[1].id, "i2");
}

#[test]
fn cache_extension_and_needs_original_classify_formats() {
    let jpeg = asset(Some("image/jpeg"), None);
    assert_eq!(client::cache_extension(&jpeg), "jpg");
    assert!(client::needs_original(&jpeg));
    let png = asset(Some("image/png"), None);
    assert_eq!(client::cache_extension(&png), "png");
    assert!(client::needs_original(&png));
    // HEIC und RAW: die Endung ist immer jpg, weil Immichs Preview-JPEG
    // das Finalbild ist — es wird nie ein /original mit HEIC-Bytes geladen.
    let heic = asset(Some("image/heic"), Some("IMG_0211.HEIC"));
    assert_eq!(client::cache_extension(&heic), "jpg");
    assert!(!client::needs_original(&heic));
    let raw = asset(None, Some("DSC001.DNG"));
    assert_eq!(client::cache_extension(&raw), "jpg");
    assert!(!client::needs_original(&raw));
}

#[test]
fn download_preview_writes_bytes_for_both_sizes() {
    let base = mock_server(2, |request| {
        if request.contains("size=thumbnail") {
            return (200, b"WEBP-BYTES".to_vec());
        }
        if request.contains("size=preview") {
            return (200, b"\xff\xd8\xff\xe0JPEG-BYTES".to_vec());
        }
        (404, Vec::new())
    });
    let config = ImmichConfig {
        base_url: base,
        api_key: "test-key".to_owned(),
    };
    let dir = temp_dir("preview");
    let small = dir.join("small.webp");
    client::download_preview(&config, "asset-1", client::PreviewSize::Sidebar, &small)
        .expect("Sidebar-Preview");
    assert_eq!(
        fs::read(&small).expect("Bytes lesen"),
        b"WEBP-BYTES".to_vec()
    );

    let full = dir.join("full.jpg");
    client::download_preview(&config, "asset-1", client::PreviewSize::Full, &full)
        .expect("Full-Preview");
    assert_eq!(
        fs::read(&full).expect("Bytes lesen"),
        b"\xff\xd8\xff\xe0JPEG-BYTES".to_vec()
    );
}

fn wait_materialized(materializer: &mut use_case::Materializer) -> use_case::MaterializeResult {
    for _ in 0..400 {
        if let Some(result) = materializer.try_recv() {
            return result;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("kein MaterializeResult erhalten");
}

fn test_entry(dir: &std::path::Path, needs_original: bool) -> use_case::CatalogEntry {
    use_case::CatalogEntry {
        path: dir.join("00000-asset-1.jpg"),
        asset_id: "asset-1".to_owned(),
        needs_original,
        extension: "jpg".to_owned(),
        captured_on: None,
    }
}

#[test]
fn materializer_replaces_preview_with_original_at_same_path() {
    let base = mock_server(1, |request| {
        if request.contains("GET /api/assets/asset-1/original ") {
            (200, b"\xff\xd8\xff\xe0FULL-ORIGINAL".to_vec())
        } else {
            (404, Vec::new())
        }
    });
    let config = ImmichConfig {
        base_url: base,
        api_key: "test-key".to_owned(),
    };
    let dir = temp_dir("materialize-original");
    let entry = test_entry(&dir, true);
    fs::write(&entry.path, b"WEBP-PREVIEW").expect("Vorschau anlegen");

    let mut materializer = use_case::Materializer::new();
    assert_eq!(
        materializer.request(&config, vec![entry.clone()]),
        vec![entry.path.clone()]
    );
    assert!(materializer.is_pending());
    assert_eq!(
        wait_materialized(&mut materializer),
        use_case::MaterializeResult::Ready {
            path: entry.path.clone()
        }
    );
    assert!(!materializer.is_pending());
    assert_eq!(
        fs::read(&entry.path).expect("Bytes lesen"),
        b"\xff\xd8\xff\xe0FULL-ORIGINAL".to_vec()
    );
    assert!(
        !entry.path.with_extension("part").exists(),
        "Temp-Datei muss weg sein"
    );
}

#[test]
fn materializer_uses_full_preview_as_converted_jpeg_for_heic() {
    let base = mock_server(1, |request| {
        if request.contains("size=preview") {
            return (200, b"\xff\xd8\xff\xe0CONVERTED-JPEG".to_vec());
        }
        // /original darf fuer HEIC nie angefragt werden.
        (404, Vec::new())
    });
    let config = ImmichConfig {
        base_url: base,
        api_key: "test-key".to_owned(),
    };
    let dir = temp_dir("materialize-heic");
    let entry = test_entry(&dir, false);
    fs::write(&entry.path, b"WEBP-PREVIEW").expect("Vorschau anlegen");

    let mut materializer = use_case::Materializer::new();
    let _ = materializer.request(&config, vec![entry.clone()]);
    assert_eq!(
        wait_materialized(&mut materializer),
        use_case::MaterializeResult::Ready {
            path: entry.path.clone()
        }
    );
    assert_eq!(
        fs::read(&entry.path).expect("Bytes lesen"),
        b"\xff\xd8\xff\xe0CONVERTED-JPEG".to_vec()
    );
}

#[test]
fn failed_materialization_keeps_the_preview_file() {
    let base = mock_server(1, |_request| (403, b"forbidden".to_vec()));
    let config = ImmichConfig {
        base_url: base,
        api_key: "test-key".to_owned(),
    };
    let dir = temp_dir("materialize-fail");
    let entry = test_entry(&dir, true);
    fs::write(&entry.path, b"WEBP-PREVIEW").expect("Vorschau anlegen");

    let mut materializer = use_case::Materializer::new();
    let _ = materializer.request(&config, vec![entry.clone()]);
    match wait_materialized(&mut materializer) {
        use_case::MaterializeResult::Failed { path, message } => {
            assert_eq!(path, entry.path);
            assert!(
                message.contains("403"),
                "Meldung muss den Status nennen: {message}"
            );
        }
        other @ use_case::MaterializeResult::Ready { .. } => {
            panic!("unerwartetes Ergebnis: {other:?}")
        }
    }
    assert_eq!(
        fs::read(&entry.path).expect("Bytes lesen"),
        b"WEBP-PREVIEW".to_vec()
    );
    assert!(
        !entry.path.with_extension("part").exists(),
        "Temp-Datei muss weg sein"
    );
}

#[test]
fn load_previews_never_overwrites_an_existing_final_file() {
    // 5 Verbindungen: Lauf 1 = Detail + Suche + Vorschau,
    // Lauf 2 = Detail + Suche (KEINE Vorschau, weil die Datei schon existiert).
    let base = mock_server(5, |request| {
        if request.contains("GET /api/albums/") {
            return (200, br#"{"assetCount":1,"assets":[]}"#.to_vec());
        }
        if request.contains("POST /api/search/metadata") {
            return (
                200,
                br#"{"assets":{"items":[{"id":"i1","type":"IMAGE","originalMimeType":"image/jpeg","fileCreatedAt":"2026-07-24T11:13:09.402Z"}],"nextPage":null}}"#
                    .to_vec(),
            );
        }
        if request.contains("size=thumbnail") {
            return (200, b"WEBP-PREVIEW".to_vec());
        }
        (404, Vec::new())
    });
    let config = ImmichConfig {
        base_url: base,
        api_key: "test-key".to_owned(),
    };
    let album = Album {
        id: "album-1".to_owned(),
        name: "Test".to_owned(),
    };
    let root = temp_dir("load-previews");
    let (progress, _rx) = mpsc::channel();

    let first =
        use_case::load_previews_into(&config, &album, &root, &progress).expect("erster Lauf");
    assert_eq!((first.count, first.total, first.failed), (1, 1, 0));
    assert_eq!(first.catalog[0].captured_on.as_deref(), Some("2026-07-24"));
    let path = first.catalog[0].path.clone();
    assert_eq!(
        fs::read(&path).expect("Bytes lesen"),
        b"WEBP-PREVIEW".to_vec()
    );

    // Finalbild am selben Pfad (wie nach einem Drop).
    fs::write(&path, b"FULL-ORIGINAL").expect("Finalbild schreiben");
    let second =
        use_case::load_previews_into(&config, &album, &root, &progress).expect("zweiter Lauf");
    assert_eq!(second.count, 1);
    assert_eq!(
        fs::read(&path).expect("Bytes lesen"),
        b"FULL-ORIGINAL".to_vec()
    );
}

#[test]
fn resolved_project_asset_path_is_deterministic_and_sanitized() {
    let root = std::path::Path::new("/cache/immich");
    let reference = crate::kernel::model::ImmichRef {
        asset_id: "asset-1".to_owned(),
        needs_original: true,
        extension: "JPEG".to_owned(),
    };
    assert_eq!(
        use_case::resolved_asset_path_in(root, &reference),
        root.join("assets").join("asset-1.jpg")
    );

    let evil = crate::kernel::model::ImmichRef {
        asset_id: "../../fremd".to_owned(),
        needs_original: true,
        extension: "../secret".to_owned(),
    };
    let path = use_case::resolved_asset_path_in(root, &evil);
    assert!(path.starts_with(root.join("assets")));
    assert_eq!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("jpg"),
        "unbekannte Endung fällt sicher auf jpg zurück"
    );
    assert!(path
        .components()
        .all(|component| !matches!(component, std::path::Component::ParentDir)));
}

#[test]
fn materializer_creates_parent_dirs_for_project_assets() {
    let base = mock_server(1, |request| {
        if request.contains("GET /api/assets/asset-1/original ") {
            (200, b"\xff\xd8\xff\xe0PROJECT-ORIGINAL".to_vec())
        } else {
            (404, Vec::new())
        }
    });
    let config = ImmichConfig {
        base_url: base,
        api_key: "test-key".to_owned(),
    };
    let dir = temp_dir("materialize-project");
    let entry = use_case::CatalogEntry {
        path: dir.join("assets").join("asset-1.jpg"),
        asset_id: "asset-1".to_owned(),
        needs_original: true,
        extension: "jpg".to_owned(),
        captured_on: None,
    };
    assert!(!entry.path.parent().expect("Parent").exists());

    let mut materializer = use_case::Materializer::new();
    let _ = materializer.request(&config, vec![entry.clone()]);
    assert_eq!(
        wait_materialized(&mut materializer),
        use_case::MaterializeResult::Ready {
            path: entry.path.clone()
        }
    );
    assert_eq!(
        fs::read(&entry.path).expect("Bytes lesen"),
        b"\xff\xd8\xff\xe0PROJECT-ORIGINAL".to_vec()
    );
}

#[test]
fn materializer_deduplicates_inflight_paths() {
    let base = mock_server(1, |_request| (200, b"\xff\xd8\xff\xe0FULL".to_vec()));
    let config = ImmichConfig {
        base_url: base,
        api_key: "test-key".to_owned(),
    };
    let dir = temp_dir("materialize-dedupe");
    let entry = test_entry(&dir, true);
    fs::write(&entry.path, b"WEBP-PREVIEW").expect("Vorschau anlegen");

    let mut materializer = use_case::Materializer::new();
    let first = materializer.request(&config, vec![entry.clone()]);
    let second = materializer.request(&config, vec![entry.clone()]);
    assert_eq!(first, vec![entry.path.clone()]);
    assert_eq!(second, vec![entry.path]);
    let _ = wait_materialized(&mut materializer);
    assert!(
        !materializer.is_pending(),
        "doppelter Auftrag darf nicht offen bleiben"
    );
    assert_eq!(materializer.try_recv(), None, "nur ein Ergebnis erwartet");
}
