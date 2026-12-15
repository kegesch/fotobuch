use std::collections::VecDeque;

use crate::{
    kernel::{
        events::Event,
        model::{Book, CropCenter, Photo, PhotoId, PhotoSize, Section, SectionId},
        state::AppState,
    },
    slices::crops::use_case,
};

fn state_with_photo() -> AppState {
    let mut state = AppState {
        layout_dirty: false,
        ..AppState::default()
    };
    state.book.sections.push(Section {
        id: SectionId::from_literal("s"),
        name: "Test".to_owned(),
        pages: 1,
        photos: vec![Photo {
            id: PhotoId::from_literal("p"),
            path: "bild.jpg".into(),
            px: (1000, 500),
            exif_rot: 0,
            size: PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        }],
    });
    state
}

#[test]
fn moving_the_center_marks_only_the_project_dirty() {
    let mut state = state_with_photo();
    let mut events = VecDeque::new();
    assert!(use_case::handle(
        &Event::CropCenterSet(
            SectionId::from_literal("s"),
            PhotoId::from_literal("p"),
            CropCenter::new(0.8, 0.2),
        ),
        &mut state,
        &mut events,
    ));
    assert!(state.dirty);
    assert!(!state.layout_dirty, "Rahmen und Layout bleiben unverändert");
    let center = state.book.sections[0].photos[0].crop_center;
    assert!((center.x - 0.8).abs() < f64::EPSILON);
    assert!((center.y - 0.2).abs() < f64::EPSILON);
}

#[test]
fn reset_and_normalization_work_and_unchanged_events_stay_clean() {
    let mut state = state_with_photo();
    let mut events = VecDeque::new();
    let reset = Event::CropCenterReset(SectionId::from_literal("s"), PhotoId::from_literal("p"));
    use_case::handle(&reset, &mut state, &mut events);
    assert!(!state.dirty, "zentriert bleibt unverändert");

    use_case::handle(
        &Event::CropCenterSet(
            SectionId::from_literal("s"),
            PhotoId::from_literal("p"),
            CropCenter::new(2.0, -1.0),
        ),
        &mut state,
        &mut events,
    );
    let center = state.book.sections[0].photos[0].crop_center;
    assert!((center.x - 1.0).abs() < f64::EPSILON);
    assert!((center.y).abs() < f64::EPSILON);
    use_case::handle(&reset, &mut state, &mut events);
    assert!(state.book.sections[0].photos[0].crop_center.is_centered());
}

#[test]
fn unknown_photos_do_not_change_the_book() {
    let mut state = state_with_photo();
    let before: Book = state.book.clone();
    let mut events = VecDeque::new();
    use_case::handle(
        &Event::CropCenterSet(
            SectionId::from_literal("s"),
            PhotoId::from_literal("missing"),
            CropCenter::new(0.1, 0.9),
        ),
        &mut state,
        &mut events,
    );
    assert_eq!(state.book, before);
    assert!(!state.dirty);
}
