//! Anwendungslogik des `layout`-Slices: Debounce und `LayoutReady`.

use std::{
    collections::VecDeque,
    time::{Instant, UNIX_EPOCH},
};

use crate::kernel::{events::Event, layout::LayoutPlan, state::AppState};

use super::solver;

/// 80 ms Debounce (PLAN.md Kapitel 3).
pub const DEBOUNCE_MS: u128 = 80;

fn now_ms() -> u128 {
    UNIX_EPOCH
        .elapsed()
        .map_or(0, |duration| duration.as_millis())
}

/// Merkt sich eine Layout-Änderung. Wird von der Composition Root aufgerufen,
/// sobald `AppState.layout_dirty` von false auf true wechselt.
pub fn note_change(state: &mut AppState) {
    state.layout_dirty = true;
    state.last_layout_request_ms = Some(now_ms());
}

/// Verarbeitet Layout-Events.
pub fn handle(event: &Event, state: &mut AppState, _events: &mut VecDeque<Event>) -> bool {
    match event {
        Event::LayoutReady(plan) => {
            state.layout = Some(plan.clone());
            state.layout_dirty = false;
            state.last_layout_request_ms = None;
            true
        }
        Event::RequestLayout => {
            note_change(state);
            true
        }
        _ => false,
    }
}

/// Wird jeden Frame aufgerufen: löst nach Ablauf des Debounce neu aus.
pub fn tick(state: &AppState, events: &mut VecDeque<Event>) {
    if !state.layout_dirty {
        return;
    }
    let ready = state
        .last_layout_request_ms
        .is_none_or(|at| now_ms().saturating_sub(at) >= DEBOUNCE_MS);
    if ready {
        events.push_back(Event::LayoutReady(solver::solve(&state.book)));
    }
}

/// Erzeugt sofort einen Plan (ohne Debounce) — für Tests und Export.
#[must_use]
pub fn solve_now(book: &crate::kernel::model::Book) -> LayoutPlan {
    solver::solve(book)
}

/// Stoppuhr für Performance-Messungen im Debug-Log.
#[must_use]
pub fn elapsed_ms(start: Instant) -> u128 {
    start.elapsed().as_millis()
}
