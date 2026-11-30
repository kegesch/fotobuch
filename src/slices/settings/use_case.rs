//! Logik des `settings`-Slices.

use std::collections::VecDeque;

use crate::kernel::{events::Event, state::AppState};

/// Verarbeitet alle `settings`-Events.
pub fn handle(event: &Event, state: &mut AppState, events: &mut VecDeque<Event>) -> bool {
    match event {
        Event::SettingsChanged(settings) => {
            if &state.book.settings != settings {
                state.book.settings = settings.clone();
                state.touch();
                events.push_back(Event::RequestLayout);
            }
            true
        }
        Event::TemplateChanged(path) => {
            state.book.template = Some(path.clone());
            state.touch();
            true
        }
        _ => false,
    }
}
