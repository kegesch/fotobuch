//! Slice-eigene Tests: `SpanSet` setzt nur `Photo.span` und macht dirty.

use std::collections::VecDeque;

use crate::{
    kernel::{
        events::Event,
        model::{CropCenter, Photo, PhotoId, PhotoSize, Section, SectionId},
        state::AppState,
    },
    slices::spans::use_case,
};

fn state() -> AppState {
    let mut state = AppState::default();
    state.book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "S".to_owned(),
        pages: 2,
        photos: vec![Photo {
            id: PhotoId::from_literal("p1"),
            path: "a.jpg".into(),
            px: (100, 100),
            exif_rot: 0,
            size: PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        }],
    });
    state.layout_dirty = false;
    state
}

#[test]
fn span_set_toggles_flag_and_marks_dirty() {
    let mut state = state();
    let mut events = VecDeque::new();
    let handled = use_case::handle(
        &Event::SpanSet(
            SectionId::from_literal("s1"),
            PhotoId::from_literal("p1"),
            true,
        ),
        &mut state,
        &mut events,
    );
    assert!(handled);
    assert!(state.book.sections[0].photos[0].span);
    assert!(state.layout_dirty, "Layout muss neu berechnet werden");

    // Erneut setzen (gleicher Wert) ändert nichts.
    state.layout_dirty = false;
    use_case::handle(
        &Event::SpanSet(
            SectionId::from_literal("s1"),
            PhotoId::from_literal("p1"),
            true,
        ),
        &mut state,
        &mut events,
    );
    assert!(!state.layout_dirty);
}
