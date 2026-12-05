//! Logik des `spans`-Slices (M4): setzt `Photo.span` über den Event-Bus.

use std::collections::VecDeque;

use crate::kernel::{events::Event, state::AppState};

/// Verarbeitet alle `spans`-Events. Kommunikation ausschließlich über
/// `kernel`-Events und den gemeinsamen `AppState` (AGENTS.md §3).
pub fn handle(event: &Event, state: &mut AppState, _events: &mut VecDeque<Event>) -> bool {
    if let Event::SpanSet(section_id, photo_id, value) = event {
        let mut changed = false;
        if let Some(section) = state.book.section_mut(section_id) {
            if let Some(photo) = section
                .photos
                .iter_mut()
                .find(|photo| &photo.id == photo_id)
            {
                if photo.span != *value {
                    photo.span = *value;
                    changed = true;
                }
            }
        }
        if changed {
            // touch() markiert layout_dirty ⇒ der Debounce löst neu aus.
            state.touch();
        }
        return true;
    }
    false
}
