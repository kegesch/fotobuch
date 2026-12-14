//! Anwendungslogik des `layout`-Slices: Debounce und `LayoutReady`.

use std::{
    collections::VecDeque,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Instant, UNIX_EPOCH},
};

use crate::kernel::{
    events::Event,
    layout::LayoutPlan,
    model::{Book, PageHint, SwapHint},
    state::AppState,
};

use super::{solver, suggest};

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
    state.swap_hint = None;
    state.page_hint = None;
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
        Event::SwapHintReady(hint) => {
            // `hint` ist geliehen; eine explizite Kopie ist hier nötig und
            // absichtlich — der Event bleibt für andere Slices lesbar.
            #[allow(clippy::assigning_clones)]
            {
                state.swap_hint = hint.clone();
            }
            true
        }
        Event::PageHintReady(hint) => {
            #[allow(clippy::assigning_clones)]
            {
                state.page_hint = hint.clone();
            }
            true
        }
        _ => false,
    }
}

/// Hintergrundsuche nach einem Tausch-Vorschlag.
///
/// Die reine Berechnung liegt in `suggest::suggest_swap`; der Thread verhindert,
/// dass die UI bei mehreren Solver-Läufen hängt. Kein Async-Framework, nur
/// `std::thread` + `mpsc` (§3).
#[derive(Debug, Default)]
pub struct HintState {
    receiver: Option<Receiver<Option<SwapHint>>>,
    /// Buchstand, für den die laufende Suche gestartet wurde. Weicht er vom
    /// aktuellen Buch ab, ist das Ergebnis überholt und wird verworfen.
    requested_book: Option<Book>,
    busy: bool,
}

impl HintState {
    /// Liefert das Ergebnis, sobald es da ist (einmalig pro Start). Überholte
    /// Ergebnisse (Buch hat sich inzwischen geändert) werden still verworfen.
    pub fn poll(&mut self, current: &Book) -> Option<Option<SwapHint>> {
        let Some(receiver) = &self.receiver else {
            return None;
        };
        let settled = match receiver.try_recv() {
            Ok(hint) => Some(hint),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Some(None),
        };
        self.receiver = None;
        self.busy = false;
        let requested = self.requested_book.take();
        if requested.as_ref() != Some(current) {
            return None;
        }
        settled
    }

    #[must_use]
    pub const fn is_busy(&self) -> bool {
        self.busy
    }

    /// Startet eine Suche, falls nicht schon eine läuft. `false` = bereits beschäftigt.
    pub fn start(&mut self, book: &Book) -> bool {
        if self.busy {
            return false;
        }
        let (sender, receiver) = mpsc::channel();
        let owned = book.clone();
        let spawned = std::thread::Builder::new()
            .name("swap-hint".to_owned())
            .spawn(move || {
                let _ = sender.send(suggest::suggest_swap(&owned));
            });
        if spawned.is_err() {
            return false;
        }
        self.receiver = Some(receiver);
        self.requested_book = Some(book.clone());
        self.busy = true;
        true
    }
}

/// Hintergrundsuche nach dem Vorschlag „Seite hinzufügen". Wie `HintState`
/// ohne Async-Framework, mit Buchstand-Plausibilitätsprüfung gegen überholte
/// Ergebnisse (Beschluss 2026-12-14).
#[derive(Debug, Default)]
pub struct PageHintState {
    receiver: Option<Receiver<Option<PageHint>>>,
    requested_book: Option<Book>,
    busy: bool,
}

impl PageHintState {
    /// Liefert das Ergebnis einmalig, verwirft es aber bei Buchänderung.
    pub fn poll(&mut self, current: &Book) -> Option<Option<PageHint>> {
        let Some(receiver) = &self.receiver else {
            return None;
        };
        let settled = match receiver.try_recv() {
            Ok(hint) => Some(hint),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Some(None),
        };
        self.receiver = None;
        self.busy = false;
        let requested = self.requested_book.take();
        if requested.as_ref() != Some(current) {
            return None;
        }
        settled
    }

    #[must_use]
    pub const fn is_busy(&self) -> bool {
        self.busy
    }

    /// Startet eine Suche, falls nicht schon eine läuft.
    pub fn start(&mut self, book: &Book) -> bool {
        if self.busy {
            return false;
        }
        let (sender, receiver) = mpsc::channel();
        let owned = book.clone();
        let spawned = std::thread::Builder::new()
            .name("page-hint".to_owned())
            .spawn(move || {
                let _ = sender.send(suggest::suggest_page(&owned));
            });
        if spawned.is_err() {
            return false;
        }
        self.receiver = Some(receiver);
        self.requested_book = Some(book.clone());
        self.busy = true;
        true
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

#[cfg(test)]
mod hint_tests {
    use super::*;
    use std::thread::sleep;
    use std::time::Duration;

    #[test]
    fn worker_delivers_one_result_and_stops() {
        let book = Book::new();
        let mut worker = HintState::default();
        assert!(worker.start(&book));
        assert!(!worker.start(&book), "kein zweiter Lauf parallel");
        for _ in 0..200 {
            if let Some(result) = worker.poll(&book) {
                assert!(result.is_none(), "leeres Buch hat keinen Vorschlag");
                assert!(!worker.is_busy());
                return;
            }
            sleep(Duration::from_millis(10));
        }
        panic!("Worker lieferte kein Ergebnis");
    }

    #[test]
    fn page_worker_delivers_one_result_and_stops() {
        let book = Book::new();
        let mut worker = PageHintState::default();
        assert!(worker.start(&book));
        assert!(!worker.start(&book));
        for _ in 0..200 {
            if let Some(result) = worker.poll(&book) {
                assert!(result.is_none(), "leeres Buch hat keinen Seiten-Hinweis");
                assert!(!worker.is_busy());
                return;
            }
            sleep(Duration::from_millis(10));
        }
        panic!("Seiten-Worker lieferte kein Ergebnis");
    }

    #[test]
    fn worker_drops_an_outdated_result() {
        let mut book = Book::new();
        let mut worker = HintState::default();
        assert!(worker.start(&book));
        book.settings.gap_mm += 1.0;
        for _ in 0..200 {
            assert!(
                worker.poll(&book).is_none(),
                "überholtes Ergebnis geliefert"
            );
            if !worker.is_busy() {
                return;
            }
            sleep(Duration::from_millis(10));
        }
        panic!("Worker beendete nicht");
    }
}
