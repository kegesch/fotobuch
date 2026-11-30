//! Anwendungslogik des `project`-Slices: nur Events verarbeiten, keine UI.

use std::{collections::VecDeque, path::PathBuf};

use crate::kernel::{events::Event, state::AppState};

use super::{store, ui::UiState};

/// Verarbeitet alle `project`-Events.
pub fn handle(
    event: &Event,
    state: &mut AppState,
    events: &mut VecDeque<Event>,
    ui: &mut UiState,
) -> bool {
    match event {
        Event::ProjectNew => {
            state.book = crate::kernel::model::Book::new();
            state.project_path = None;
            state.layout = None;
            state.dirty = false;
            state.touch();
            events.push_back(Event::Notify("Neues Buch angelegt".to_owned()));
            true
        }
        Event::ProjectOpen(path) => {
            match store::load(path) {
                Ok(book) => {
                    state.book = book;
                    state.project_path = Some(path.clone());
                    state.layout = None;
                    state.dirty = false;
                    state.touch();
                    events.push_back(Event::BookLoaded(state.book.clone()));
                    events.push_back(Event::Notify(format!(
                        "Projekt geladen: {}",
                        path.display()
                    )));
                }
                Err(error) => events.push_back(Event::Error(error.to_string())),
            }
            true
        }
        Event::Undo => {
            if ui.undo(state) {
                events.push_back(Event::Notify("Rückgängig".to_owned()));
            }
            true
        }
        Event::Redo => {
            if ui.redo(state) {
                events.push_back(Event::Notify("Wiederholen".to_owned()));
            }
            true
        }
        Event::ProjectSave(path) => {
            match store::save(&state.book, path) {
                Ok(()) => {
                    state.project_path = Some(path.clone());
                    state.dirty = false;
                    events.push_back(Event::BookSaved(path.clone()));
                    events.push_back(Event::Notify(format!("Gespeichert: {}", path.display())));
                }
                Err(error) => events.push_back(Event::Error(error.to_string())),
            }
            true
        }
        _ => false,
    }
}

/// Pfad für „Speichern": vorhandener Pfad oder leerer Pfad für „Speichern als".
#[must_use]
pub const fn save_target(state: &AppState) -> Option<&PathBuf> {
    state.project_path.as_ref()
}
