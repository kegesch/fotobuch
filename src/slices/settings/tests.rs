use std::collections::VecDeque;

use crate::{
    kernel::{events::Event, state::AppState},
    slices::settings::use_case,
};

#[test]
fn settings_change_requests_layout() {
    let mut state = AppState::default();
    let mut events = VecDeque::new();
    let mut settings = state.book.settings.clone();
    settings.gap_mm = 9.0;
    use_case::handle(&Event::SettingsChanged(settings), &mut state, &mut events);
    assert!((state.book.settings.gap_mm - 9.0).abs() < f64::EPSILON);
    assert!(events.iter().any(|e| matches!(e, Event::RequestLayout)));
}
