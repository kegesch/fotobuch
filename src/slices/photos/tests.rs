use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
};

use crate::{
    kernel::{
        events::Event,
        model::{CropCenter, ImmichRef, PhotoId, Section, SectionId},
        state::AppState,
    },
    slices::photos::use_case,
};

use super::ui::UiState;

fn state_with_section() -> AppState {
    let mut state = AppState::default();
    state.book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "S".to_owned(),
        pages: 1,
        photos: Vec::new(),
    });
    state
}

#[test]
fn import_ignores_duplicates_and_missing_files() {
    let mut state = state_with_section();
    let mut events = VecDeque::new();
    let mut ui = UiState::default();
    let id = SectionId::from_literal("s1");
    let missing = std::path::PathBuf::from("C:/gibt-es-nicht/bild.jpg");

    use_case::handle(
        &Event::PhotosAdd(id, vec![missing.clone(), missing]),
        &mut state,
        &mut events,
        &mut ui,
    );
    assert_eq!(state.book.sections[0].photos.len(), 0);
    assert!(events.iter().any(|event| matches!(event, Event::Error(_))));
}

#[test]
fn sync_used_adds_used_paths_only_once() {
    let mut state = state_with_section();
    state.book.sections[0]
        .photos
        .push(crate::kernel::model::Photo {
            id: crate::kernel::model::PhotoId::from_literal("p1"),
            path: std::path::PathBuf::from("C:/Bilder/a.jpg"),
            px: (10, 10),
            exif_rot: 0,
            size: crate::kernel::model::PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        });
    let mut ui = UiState::default();
    use_case::sync_used(&mut ui, &state);
    use_case::sync_used(&mut ui, &state);
    assert_eq!(ui.library.len(), 1);
    assert_eq!(
        ui.library[0].path,
        std::path::PathBuf::from("C:/Bilder/a.jpg")
    );
}

#[test]
fn open_folder_collects_only_image_files() {
    let dir = std::env::temp_dir().join(format!("fotobuch-lib-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    for name in ["a.JPG", "b.png", "c.webp", "notes.txt"] {
        std::fs::write(dir.join(name), b"x").expect("Test-Datei schreibbar");
    }
    std::fs::create_dir_all(dir.join("sub")).expect("Unterordner anlegbar");

    let state = AppState::default();
    let mut ui = UiState::default();
    let count = use_case::open_folder(&mut ui, &state, &dir).expect("Ordner lesbar");
    assert_eq!(count, 3);
    assert_eq!(ui.library.len(), 3);
    assert!(ui.library.iter().all(|entry| {
        let ext = entry
            .path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        matches!(ext.as_str(), "jpg" | "png" | "webp")
    }));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn reorder_photos() {
    let mut state = state_with_section();
    state.book.sections[0].photos = vec![
        crate::kernel::model::Photo {
            id: crate::kernel::model::PhotoId::from_literal("a"),
            path: "a.jpg".into(),
            px: (10, 10),
            exif_rot: 0,
            size: crate::kernel::model::PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        },
        crate::kernel::model::Photo {
            id: crate::kernel::model::PhotoId::from_literal("b"),
            path: "b.jpg".into(),
            px: (10, 10),
            exif_rot: 0,
            size: crate::kernel::model::PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        },
    ];
    let mut events = VecDeque::new();
    let mut ui = UiState::default();
    use_case::handle(
        &Event::PhotoMove {
            section_id: SectionId::from_literal("s1"),
            from: 0,
            to: 1,
        },
        &mut state,
        &mut events,
        &mut ui,
    );
    assert_eq!(state.book.sections[0].photos[0].id.as_str(), "b");
}

/// Ein Badge-Klick tauscht genau zwei Fotos derselben Sektion — als **ein**
/// Undo-Schritt (ein `RequestLayout`, ein Notify).
#[test]
fn photo_swap_applies_one_change_and_requests_layout() {
    let mut state = state_with_section();
    let make = |id: &str| crate::kernel::model::Photo {
        id: crate::kernel::model::PhotoId::from_literal(id),
        path: format!("{id}.jpg").into(),
        px: (10, 10),
        exif_rot: 0,
        size: crate::kernel::model::PhotoSize::ThreeQuarter,
        span: false,
        crop_center: CropCenter::default(),
        manual_frame: None,
        immich: None,
    };
    state.book.sections[0].photos = vec![make("a"), make("b"), make("c")];
    let mut events = VecDeque::new();
    let mut ui = UiState::default();
    let section_id = SectionId::from_literal("s1");

    use_case::handle(
        &Event::PhotosSwap {
            section_id: section_id.clone(),
            first: crate::kernel::model::PhotoId::from_literal("a"),
            second: crate::kernel::model::PhotoId::from_literal("c"),
        },
        &mut state,
        &mut events,
        &mut ui,
    );

    let ids: Vec<&str> = state.book.sections[0]
        .photos
        .iter()
        .map(|photo| photo.id.as_str())
        .collect();
    assert_eq!(ids, vec!["c", "b", "a"]);
    assert!(state.dirty && state.layout_dirty && state.swap_hint.is_none());
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, Event::RequestLayout))
            .count(),
        1
    );

    // Unbekannte ID ⇒ kein Zustandswechsel, kein Event.
    events.clear();
    use_case::handle(
        &Event::PhotosSwap {
            section_id,
            first: crate::kernel::model::PhotoId::from_literal("a"),
            second: crate::kernel::model::PhotoId::from_literal("unknown"),
        },
        &mut state,
        &mut events,
        &mut ui,
    );
    assert!(events.is_empty());
}

#[test]
fn source_photos_excludes_used_entries_and_accepts_source_dates() {
    let mut ui = UiState::default();
    let source_path = PathBuf::from("C:/Bilder/quelle.jpg");
    let used_path = PathBuf::from("C:/Bilder/benutzt.jpg");
    ui.library.push(super::ui::LibraryEntry {
        id: crate::kernel::model::PhotoId::from_literal("lib-source"),
        path: source_path.clone(),
        captured_on: None,
        capture_date_loaded: false,
        in_source: true,
    });
    ui.library.push(super::ui::LibraryEntry {
        id: crate::kernel::model::PhotoId::from_literal("lib-used"),
        path: used_path,
        captured_on: Some("2026-12-08".to_owned()),
        capture_date_loaded: true,
        in_source: false,
    });
    let dates = HashMap::from([(source_path.clone(), Some("2026-12-09".to_owned()))]);
    use_case::set_capture_dates(&mut ui, &dates);

    let source = use_case::source_photos(&mut ui);
    assert_eq!(source.len(), 1);
    assert_eq!(source[0].path, source_path);
    assert_eq!(source[0].captured_on.as_deref(), Some("2026-12-09"));
}

fn write_test_png(path: &std::path::Path) {
    let image = image::RgbImage::from_pixel(4, 3, image::Rgb([120, 140, 160]));
    image.save(path).expect("Test-PNG schreibbar");
}

#[test]
fn quick_insert_appends_to_end_of_last_section() {
    let dir = std::env::temp_dir().join(format!("fotobuch-quick-insert-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    let first_new = dir.join("neu-1.png");
    let second_new = dir.join("neu-2.png");
    write_test_png(&first_new);
    write_test_png(&second_new);

    let mut state = state_with_section();
    state.book.sections.push(Section {
        id: SectionId::from_literal("s2"),
        name: "Letzte".to_owned(),
        pages: 2,
        photos: vec![crate::kernel::model::Photo {
            id: crate::kernel::model::PhotoId::from_literal("existing"),
            path: dir.join("alt.png"),
            px: (10, 10),
            exif_rot: 0,
            size: crate::kernel::model::PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        }],
    });

    let mut events = VecDeque::new();
    let mut ui = UiState::default();

    for path in [&first_new, &second_new] {
        use_case::quick_insert_into_last_section(&state, &mut events, path.clone());
        let event = events
            .pop_front()
            .expect("quick_insert muss PhotosAdd erzeugen");
        assert!(matches!(event, Event::PhotosAdd(ref id, _) if id.as_str() == "s2"));
        use_case::handle(&event, &mut state, &mut events, &mut ui);
        events.clear();
    }

    assert!(
        state.book.sections[0].photos.is_empty(),
        "Sektion 0 darf nicht per quick_insert gefüllt werden"
    );
    let paths: Vec<&std::path::Path> = state.book.sections[1]
        .photos
        .iter()
        .map(|photo| photo.path.as_path())
        .collect();
    assert_eq!(
        paths,
        vec![
            dir.join("alt.png").as_path(),
            first_new.as_path(),
            second_new.as_path(),
        ]
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn adding_a_registered_immich_photo_keeps_its_source_reference() {
    let dir = std::env::temp_dir().join(format!("fotobuch-immich-photo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    let path = dir.join("bild.png");
    write_test_png(&path);

    let reference = ImmichRef {
        asset_id: "asset-1".to_owned(),
        needs_original: true,
        extension: "png".to_owned(),
    };
    let mut ui = UiState::default();
    use_case::register_immich_sources(&mut ui, HashMap::from([(path.clone(), reference.clone())]));
    let mut state = state_with_section();
    let mut events = VecDeque::new();
    use_case::handle(
        &Event::PhotosAdd(SectionId::from_literal("s1"), vec![path]),
        &mut state,
        &mut events,
        &mut ui,
    );
    assert_eq!(state.book.sections[0].photos.len(), 1);
    assert_eq!(state.book.sections[0].photos[0].immich, Some(reference));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn path_update_moves_photo_and_library_entry() {
    let old = PathBuf::from("C:/alter-pc/immich/assets/asset-1.jpg");
    let new = PathBuf::from("/cache/immich/assets/asset-1.jpg");
    let mut state = state_with_section();
    state.book.sections[0]
        .photos
        .push(crate::kernel::model::Photo {
            id: PhotoId::from_literal("p1"),
            path: old.clone(),
            immich: Some(ImmichRef {
                asset_id: "asset-1".to_owned(),
                needs_original: true,
                extension: "jpg".to_owned(),
            }),
            px: (10, 10),
            exif_rot: 0,
            size: crate::kernel::model::PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
        });
    let mut ui = UiState::default();
    ui.library.push(super::ui::LibraryEntry {
        id: PhotoId::from_literal("lib1"),
        path: old,
        captured_on: None,
        capture_date_loaded: true,
        in_source: true,
    });
    let mut events = VecDeque::new();
    state.dirty = false;
    use_case::handle(
        &Event::PhotoPathUpdated {
            photo_id: PhotoId::from_literal("p1"),
            path: new.clone(),
        },
        &mut state,
        &mut events,
        &mut ui,
    );
    assert_eq!(state.book.sections[0].photos[0].path, new);
    assert_eq!(ui.library[0].path, new);
    assert!(state.dirty);
}

#[test]
fn quick_insert_without_section_reports_error() {
    let state = AppState::default();
    let mut events = VecDeque::new();
    use_case::quick_insert_into_last_section(&state, &mut events, PathBuf::from("a.jpg"));
    assert_eq!(events.len(), 1);
    assert!(matches!(events.pop_front(), Some(Event::Error(_))));
}

#[test]
fn quick_insert_notifies_when_photo_already_in_last_section() {
    let mut state = state_with_section();
    let path = PathBuf::from("C:/Bilder/schon-da.jpg");
    state.book.sections[0]
        .photos
        .push(crate::kernel::model::Photo {
            id: crate::kernel::model::PhotoId::from_literal("p1"),
            path: path.clone(),
            px: (10, 10),
            exif_rot: 0,
            size: crate::kernel::model::PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        });

    let mut events = VecDeque::new();
    use_case::quick_insert_into_last_section(&state, &mut events, path);
    assert_eq!(events.len(), 1);
    assert!(matches!(events.pop_front(), Some(Event::Notify(_))));
}

#[test]
fn quick_insert_allows_photo_used_only_in_earlier_section() {
    let mut state = state_with_section();
    let path = PathBuf::from("C:/Bilder/frueher.jpg");
    state.book.sections[0]
        .photos
        .push(crate::kernel::model::Photo {
            id: crate::kernel::model::PhotoId::from_literal("p1"),
            path: path.clone(),
            px: (10, 10),
            exif_rot: 0,
            size: crate::kernel::model::PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        });
    state.book.sections.push(Section {
        id: SectionId::from_literal("s2"),
        name: "Letzte".to_owned(),
        pages: 1,
        photos: Vec::new(),
    });

    let mut events = VecDeque::new();
    use_case::quick_insert_into_last_section(&state, &mut events, path.clone());
    match events.pop_front() {
        Some(Event::PhotosAdd(section_id, paths)) => {
            assert_eq!(section_id.as_str(), "s2");
            assert_eq!(paths, vec![path]);
        }
        other => panic!("Unerwartetes Event: {other:?}"),
    }
}

#[test]
fn book_loaded_reserves_photo_ids_and_rekeys_library_collisions() {
    let mut state = state_with_section();
    let existing = crate::kernel::model::PhotoId::from_literal("p900000000");
    state.book.sections[0]
        .photos
        .push(crate::kernel::model::Photo {
            id: existing.clone(),
            path: PathBuf::from("C:/Bilder/buch.jpg"),
            px: (10, 10),
            exif_rot: 0,
            size: crate::kernel::model::PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        });
    let mut ui = UiState::default();
    ui.library.push(super::ui::LibraryEntry {
        id: existing.clone(),
        path: PathBuf::from("C:/Bilder/ablage.jpg"),
        captured_on: None,
        capture_date_loaded: false,
        in_source: true,
    });
    let mut events = VecDeque::new();
    use_case::handle(
        &Event::BookLoaded(state.book.clone()),
        &mut state,
        &mut events,
        &mut ui,
    );
    assert_ne!(ui.library[0].id, existing, "Ablage-ID wird entkollidiert");
    let next = use_case::next_id();
    let number: u64 = next
        .as_str()
        .strip_prefix('p')
        .and_then(|rest| rest.parse().ok())
        .expect("numerische ID");
    assert!(number > 900_000_000, "Zähler läuft oberhalb der Buch-IDs");
}
