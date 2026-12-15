use std::collections::VecDeque;

use crate::{
    kernel::{
        events::Event,
        layout::Rect,
        model::{
            Book, CropCenter, FrameSpace, ManualFrame, Photo, PhotoId, PhotoSize, Section,
            SectionId,
        },
        state::AppState,
    },
    slices::frames::use_case,
};

fn state() -> AppState {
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

fn frame(w: f64, h: f64) -> ManualFrame {
    ManualFrame {
        space: FrameSpace::Page,
        rect_mm: Rect::new(10.0, 10.0, w, h),
    }
}

#[test]
fn setting_a_frame_marks_dirty_and_requests_layout_once() {
    let mut state = state();
    let mut events = VecDeque::new();
    let event = Event::FrameSet(
        SectionId::from_literal("s"),
        PhotoId::from_literal("p"),
        frame(180.0, 90.0),
    );
    assert!(use_case::handle(&event, &mut state, &mut events));
    assert!(state.dirty && state.layout_dirty);
    assert_eq!(
        state.book.sections[0].photos[0].manual_frame,
        Some(frame(180.0, 90.0))
    );
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0], Event::RequestLayout));

    use_case::handle(&event, &mut state, &mut events);
    assert_eq!(
        events.len(),
        1,
        "unveränderte Events bleiben ohne neuen Layout-Lauf"
    );
}

#[test]
fn reset_restores_auto_layout() {
    let mut state = state();
    state.book.sections[0].photos[0].manual_frame = Some(frame(120.0, 60.0));
    let mut events = VecDeque::new();
    assert!(use_case::handle(
        &Event::FrameReset(SectionId::from_literal("s"), PhotoId::from_literal("p")),
        &mut state,
        &mut events,
    ));
    assert!(state.book.sections[0].photos[0].manual_frame.is_none());
    assert!(state.layout_dirty);
    assert!(matches!(events[0], Event::RequestLayout));
}

#[test]
fn invalid_or_wrong_space_frames_are_rejected() {
    let mut state = state();
    let before: Book = state.book.clone();
    let mut events = VecDeque::new();
    for invalid in [
        frame(2.0, 2.0),
        // Querformatbild (1000x500) mit Hochkant-Rahmen: Orientierung verletzt.
        frame(50.0, 100.0),
        ManualFrame {
            space: FrameSpace::Spread,
            rect_mm: Rect::new(100.0, 10.0, 100.0, 50.0),
        },
        ManualFrame {
            space: FrameSpace::Page,
            rect_mm: Rect::new(f64::NAN, 10.0, 100.0, 50.0),
        },
    ] {
        use_case::handle(
            &Event::FrameSet(
                SectionId::from_literal("s"),
                PhotoId::from_literal("p"),
                invalid,
            ),
            &mut state,
            &mut events,
        );
    }
    assert_eq!(state.book, before);
    assert!(!state.dirty);
    assert_eq!(events.len(), 4, "jede Ablehnung meldet sich einmal");
}

#[test]
fn changing_span_clears_a_manual_page_frame() {
    let mut state = state();
    state.book.sections[0].photos[0].manual_frame = Some(frame(120.0, 60.0));
    let mut events = VecDeque::new();
    assert!(use_case::handle(
        &Event::SpanSet(
            SectionId::from_literal("s"),
            PhotoId::from_literal("p"),
            true
        ),
        &mut state,
        &mut events,
    ));
    assert!(state.book.sections[0].photos[0].manual_frame.is_none());
    assert!(state.layout_dirty);
}
