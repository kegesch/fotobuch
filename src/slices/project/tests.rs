//! Slice-eigene Tests: Roundtrip über den Event-Bus (M0-Abnahme).

use std::collections::VecDeque;

use crate::{
    kernel::{
        events::Event,
        model::{Book, CropCenter, Photo, PhotoId, PhotoSize, Section, SectionId},
        state::AppState,
    },
    slices::project::{store, use_case},
};

#[test]
fn save_event_marks_project_clean_and_emits_feedback() {
    let dir = std::env::temp_dir().join(format!("fotobuch-project-ev-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    let path = dir.join("ev.foto.json");

    let mut state = AppState::default();
    state.book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Test".to_owned(),
        pages: 2,
        photos: vec![Photo {
            id: PhotoId::from_literal("p1"),
            path: dir.join("bild.jpg"),
            px: (1000, 500),
            exif_rot: 0,
            size: PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        }],
    });
    state.dirty = true;
    let mut events = VecDeque::new();

    let mut ui = crate::slices::project::ui::UiState::default();
    assert!(use_case::handle(
        &Event::ProjectSave(path.clone()),
        &mut state,
        &mut events,
        &mut ui
    ));
    assert!(!state.dirty);
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::BookSaved(p) if p == &path)));

    let loaded = store::load(&path).expect("Datei wurde geschrieben");
    assert_eq!(loaded, state.book);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn undo_and_redo_restore_book() {
    let mut state = AppState::default();
    let mut ui = crate::slices::project::ui::UiState::default();
    state.book.sections.push(crate::kernel::model::Section::new(
        crate::kernel::model::SectionId::from_literal("s1"),
        "A".to_owned(),
    ));
    assert_eq!(state.book.sections.len(), 1);

    ui.push_undo(&AppState::default().book);
    assert!(ui.can_undo());
    assert!(ui.undo(&mut state));
    assert_eq!(state.book.sections.len(), 0);
    assert!(ui.can_redo());
    assert!(ui.redo(&mut state));
    assert_eq!(state.book.sections.len(), 1);
}

#[test]
fn new_event_resets_book() {
    let mut state = AppState {
        book: Book {
            sections: vec![Section::new(
                SectionId::from_literal("s"),
                " alt".to_owned(),
            )],
            ..Book::new()
        },
        ..AppState::default()
    };
    let mut events = VecDeque::new();
    let mut ui = crate::slices::project::ui::UiState::default();
    use_case::handle(&Event::ProjectNew, &mut state, &mut events, &mut ui);
    assert_eq!(state.book.sections.len(), 0);
    assert!(state.project_path.is_none());
}
