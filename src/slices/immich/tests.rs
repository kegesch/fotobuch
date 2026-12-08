//! Tests des `immich`-Slices. **Kein Netzwerk nach draußen**: HTTP wird gegen
//! einen lokalen `TcpListener`-Mock geprüft, der Rest sind reine Funktionen.

use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    thread,
    time::Duration,
};

use super::{
    client,
    client::Asset,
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
    }
}

fn dated_asset(id: &str, captured_at: Option<&str>) -> Asset {
    Asset {
        id: id.to_owned(),
        mime: Some("image/jpeg".to_owned()),
        file_name: None,
        captured_at: captured_at.map(str::to_owned),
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
    }];
    let two = vec![Asset {
        id: "b".to_owned(),
        mime: None,
        file_name: None,
        captured_at: None,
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
