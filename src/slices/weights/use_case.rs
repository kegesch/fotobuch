//! Logik des `weights`-Slices.

use std::collections::VecDeque;

use crate::kernel::{events::Event, state::AppState};

/// Verarbeitet alle `weights`-Events.
pub fn handle(event: &Event, state: &mut AppState, _events: &mut VecDeque<Event>) -> bool {
    match event {
        Event::WeightSet(_section_id, photo_id, weight) => {
            let mut changed = false;
            for section in &mut state.book.sections {
                if let Some(photo) = section
                    .photos
                    .iter_mut()
                    .find(|photo| &photo.id == photo_id)
                {
                    if photo.weight != *weight {
                        photo.weight = *weight;
                        changed = true;
                    }
                }
            }
            if changed {
                state.touch();
            }
            true
        }
        Event::WeightBulkSet(section_id, weight) => {
            if let Some(section) = state.book.section_mut(section_id) {
                for photo in &mut section.photos {
                    photo.weight = *weight;
                }
                state.touch();
            }
            true
        }
        _ => false,
    }
}
