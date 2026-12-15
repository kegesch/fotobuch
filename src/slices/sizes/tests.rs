//! Tests des `sizes`-Slices.

use std::collections::VecDeque;

use crate::kernel::{
    events::Event,
    model::{CropCenter, Photo, PhotoId, PhotoSize, Section, SectionId},
    state::AppState,
};

use super::use_case;

fn sample() -> AppState {
    let mut state = AppState::default();
    let section = Section {
        id: SectionId::from_literal("s1"),
        name: "A".to_owned(),
        pages: 1,
        photos: vec![Photo {
            id: PhotoId::from_literal("p1"),
            path: "p1.jpg".into(),
            px: (4000, 3000),
            exif_rot: 0,
            size: PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        }],
    };
    state.book.sections.push(section);
    state
}

#[test]
fn size_set_and_bulk() {
    let mut state = sample();
    let sid = SectionId::from_literal("s1");
    let pid = PhotoId::from_literal("p1");
    let mut events = VecDeque::new();

    assert!(use_case::handle(
        &Event::SizeSet(sid.clone(), pid, PhotoSize::Full),
        &mut state,
        &mut events
    ));
    assert_eq!(state.book.sections[0].photos[0].size, PhotoSize::Full);

    assert!(use_case::handle(
        &Event::SizeBulkSet(sid, PhotoSize::Quarter),
        &mut state,
        &mut events
    ));
    assert_eq!(state.book.sections[0].photos[0].size, PhotoSize::Quarter);

    assert!(state.dirty && state.layout_dirty);
}
