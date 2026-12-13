//! Logik des `settings`-Slices.

use std::collections::VecDeque;

use crate::kernel::{events::Event, layout::sanitize_aspect_cap, state::AppState};

/// Verarbeitet alle `settings`-Events.
///
/// Ein hereingereichter Crop-Limit wird vor dem Speichern in den gültigen
/// Bereich geklemmt (Beschluss 2026-12-13):
/// `< 1.0` ⇒ `1.0`, nicht-endlich ⇒ Standard `FRAME_ASPECT_CAP`.
pub fn handle(event: &Event, state: &mut AppState, events: &mut VecDeque<Event>) -> bool {
    match event {
        Event::SettingsChanged(incoming) => {
            let mut settings = incoming.clone();
            settings.max_aspect_factor = sanitize_aspect_cap(settings.max_aspect_factor);
            if state.book.settings != settings {
                state.book.settings = settings;
                state.touch();
                events.push_back(Event::RequestLayout);
            }
            true
        }
        _ => false,
    }
}
