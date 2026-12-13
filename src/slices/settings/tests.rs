use std::collections::VecDeque;

use crate::{
    kernel::{events::Event, state::AppState},
    slices::settings::use_case,
};

#[test]
fn settings_change_sanitizes_the_crop_limit_and_requests_layout() {
    let mut state = AppState::default();
    let mut events = VecDeque::new();

    // Ungültige Werte werden beim Übernehmen geklemmt (Beschluss 2026-12-13).
    let mut settings = state.book.settings.clone();
    settings.max_aspect_factor = 0.4;
    use_case::handle(&Event::SettingsChanged(settings), &mut state, &mut events);
    assert!((state.book.settings.max_aspect_factor - 1.0).abs() < f64::EPSILON);
    assert!(events.iter().any(|e| matches!(e, Event::RequestLayout)));

    events.clear();
    let mut settings = state.book.settings.clone();
    settings.max_aspect_factor = f64::NAN;
    use_case::handle(&Event::SettingsChanged(settings), &mut state, &mut events);
    assert!(
        (state.book.settings.max_aspect_factor - crate::kernel::layout::FRAME_ASPECT_CAP).abs()
            < f64::EPSILON
    );
    assert!(events.iter().any(|e| matches!(e, Event::RequestLayout)));

    // Gültige Werte bleiben erhalten und stoßen ebenfalls ein Relayout an.
    events.clear();
    let mut settings = state.book.settings.clone();
    settings.max_aspect_factor = 2.5;
    use_case::handle(&Event::SettingsChanged(settings), &mut state, &mut events);
    assert!((state.book.settings.max_aspect_factor - 2.5).abs() < f64::EPSILON);
    assert!(events.iter().any(|e| matches!(e, Event::RequestLayout)));
}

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
