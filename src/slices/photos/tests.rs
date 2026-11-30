use std::collections::VecDeque;

use crate::{
    kernel::{
        events::Event,
        model::{Section, SectionId},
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
fn reorder_photos() {
    let mut state = state_with_section();
    state.book.sections[0].photos = vec![
        crate::kernel::model::Photo {
            id: crate::kernel::model::PhotoId::from_literal("a"),
            path: "a.jpg".into(),
            px: (10, 10),
            exif_rot: 0,
            weight: crate::kernel::model::Weight::Medium,
        },
        crate::kernel::model::Photo {
            id: crate::kernel::model::PhotoId::from_literal("b"),
            path: "b.jpg".into(),
            px: (10, 10),
            exif_rot: 0,
            weight: crate::kernel::model::Weight::Medium,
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
