use crate::{
    kernel::{
        events::{Event, ThumbData},
        model::PhotoId,
    },
    slices::preview::ui::{handle, page_count, UiState},
};

#[test]
fn preview_receives_thumbnails_via_events() {
    let mut ui = UiState::default();
    let data = ThumbData {
        width: 2,
        height: 2,
        rgba: std::sync::Arc::new(vec![255; 16]),
    };
    assert!(handle(
        &Event::ThumbnailReady(PhotoId::from_literal("p"), data),
        &mut ui
    ));
    assert_eq!(ui.pending_count(), 1);
}

#[test]
fn page_count_reads_plan() {
    let plan = crate::kernel::layout::LayoutPlan::default();
    assert_eq!(page_count(&plan), 0);
}
