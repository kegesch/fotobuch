use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
};

use crate::{
    kernel::{
        events::Event,
        model::{CropCenter, Section, SectionId},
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
            weight: crate::kernel::model::Weight::Medium,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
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
            weight: crate::kernel::model::Weight::Medium,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
        },
        crate::kernel::model::Photo {
            id: crate::kernel::model::PhotoId::from_literal("b"),
            path: "b.jpg".into(),
            px: (10, 10),
            exif_rot: 0,
            weight: crate::kernel::model::Weight::Medium,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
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
