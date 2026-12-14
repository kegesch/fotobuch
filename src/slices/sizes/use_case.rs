//! Logik des `sizes`-Slices.

use std::collections::VecDeque;

use crate::kernel::{events::Event, state::AppState};

/// Verarbeitet alle `sizes`-Events.
pub fn handle(event: &Event, state: &mut AppState, _events: &mut VecDeque<Event>) -> bool {
    match event {
        Event::SizeSet(_section_id, photo_id, size) => {
            let mut changed = false;
            for section in &mut state.book.sections {
                if let Some(photo) = section
                    .photos
                    .iter_mut()
                    .find(|photo| &photo.id == photo_id)
                {
                    if photo.size != *size {
                        photo.size = *size;
                        changed = true;
                    }
                }
            }
            if changed {
                state.touch();
            }
            true
        }
        Event::SizeBulkSet(section_id, size) => {
            if let Some(section) = state.book.section_mut(section_id) {
                for photo in &mut section.photos {
                    photo.size = *size;
                }
                state.touch();
            }
            true
        }
        _ => false,
    }
}
