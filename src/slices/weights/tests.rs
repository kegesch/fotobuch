use std::collections::VecDeque;

use crate::{
    kernel::{
        events::Event,
        model::{CropCenter, Photo, PhotoId, Section, SectionId, Weight},
        state::AppState,
    },
    slices::weights::use_case,
};

fn state_with_photos() -> AppState {
    let mut state = AppState::default();
    state.book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "S".to_owned(),
        pages: 1,
        photos: vec![Photo {
            id: PhotoId::from_literal("p1"),
            path: "a.jpg".into(),
            px: (100, 100),
            exif_rot: 0,
            weight: Weight::Medium,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
        }],
    });
    state
}

#[test]
fn weight_set_and_bulk() {
    let mut state = state_with_photos();
    let mut events = VecDeque::new();
    let sid = SectionId::from_literal("s1");
    let pid = PhotoId::from_literal("p1");

    use_case::handle(
        &Event::WeightSet(sid.clone(), pid, Weight::Large),
        &mut state,
        &mut events,
    );
    assert_eq!(state.book.sections[0].photos[0].weight, Weight::Large);

    use_case::handle(
        &Event::WeightBulkSet(sid, Weight::Tiny),
        &mut state,
        &mut events,
    );
    assert_eq!(state.book.sections[0].photos[0].weight, Weight::Tiny);
}
