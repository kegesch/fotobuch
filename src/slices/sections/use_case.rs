//! Logik des `sections`-Slices.

use std::{
    collections::VecDeque,
    sync::atomic::{AtomicU64, Ordering},
};

use super::MAX_SECTION_PAGES;
use crate::kernel::{
    events::Event,
    model::{Section, SectionId},
    state::AppState,
};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Erzeugt eine eindeutige Sektions-ID.
#[must_use]
pub fn next_id() -> SectionId {
    let value = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    SectionId::new(format!("s{value}"))
}

/// Hebt den Sektions-ID-Zähler über alle im Buch vorhandenen `sN`-IDs, damit
/// neue Sektionen nach dem Projektladen keine bestehenden überschreiben.
fn reserve_book_ids(book: &crate::kernel::model::Book) {
    for section in &book.sections {
        let Some(number) = section
            .id
            .as_str()
            .strip_prefix('s')
            .and_then(|rest| rest.parse::<u64>().ok())
        else {
            continue;
        };
        NEXT_ID.fetch_max(number.saturating_add(1), Ordering::Relaxed);
    }
}

/// Verarbeitet alle `sections`-Events.
pub fn handle(event: &Event, state: &mut AppState, events: &mut VecDeque<Event>) -> bool {
    match event {
        Event::BookLoaded(_) | Event::Undo | Event::Redo => {
            reserve_book_ids(&state.book);
            true
        }
        Event::SectionAdd(name) => {
            let section = Section::new(next_id(), name.clone());
            state.book.sections.push(section);
            state.touch();
            events.push_back(Event::Notify(format!("Sektion „{name}“ hinzugefügt")));
            true
        }
        Event::SectionRename(id, name) => {
            if let Some(section) = state.book.section_mut(id) {
                section.name.clone_from(name);
                state.touch();
            }
            true
        }
        Event::SectionRemove(id) => {
            let before = state.book.sections.len();
            state.book.sections.retain(|section| &section.id != id);
            if state.book.sections.len() != before {
                state.touch();
                events.push_back(Event::Notify("Sektion entfernt".to_owned()));
            }
            true
        }
        Event::SectionMove { from, to } => {
            let count = state.book.sections.len();
            if *from < count && *to < count && from != to {
                let section = state.book.sections.remove(*from);
                state.book.sections.insert(*to, section);
                state.touch();
            }
            true
        }
        Event::SectionPagesChanged(id, pages) => {
            if let Some(section) = state.book.section_mut(id) {
                let pages = (*pages).clamp(1, MAX_SECTION_PAGES);
                if section.pages != pages {
                    section.pages = pages;
                    state.touch();
                    events.push_back(Event::RequestLayout);
                }
            }
            true
        }
        _ => false,
    }
}
