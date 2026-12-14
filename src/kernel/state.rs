//! Gemeinsamer, mutable Zustand. Nur Domain-Daten und Status — keine UI-Widgets,
//! keine Slice-Interna (AGENTS.md §3).

use std::path::PathBuf;

use crate::kernel::{
    layout::LayoutPlan,
    model::{Book, PageHint, SwapHint},
};

/// Zustand, den alle Slices über `&mut AppState` sehen.
#[derive(Debug)]
pub struct AppState {
    pub book: Book,
    pub layout: Option<LayoutPlan>,
    pub project_path: Option<PathBuf>,
    pub status: String,
    pub status_is_error: bool,
    pub dirty: bool,
    /// true, wenn sich modellseitig etwas am Layout-Rohmaterial geändert hat.
    pub layout_dirty: bool,
    /// Zeitpunkt der letzten Layout-Anfrage (für den 80-ms-Debounce).
    pub last_layout_request_ms: Option<u128>,
    /// Letzter passiver Tausch-Vorschlag des `layout`-Slices (kein Persistenzformat).
    pub swap_hint: Option<SwapHint>,
    /// Letzter passiver Vorschlag „Seite hinzufügen" (kein Persistenzformat).
    pub page_hint: Option<PageHint>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            book: Book::default(),
            layout: None,
            project_path: None,
            status: "Bereit".to_owned(),
            status_is_error: false,
            dirty: false,
            layout_dirty: true,
            last_layout_request_ms: None,
            swap_hint: None,
            page_hint: None,
        }
    }
}

impl AppState {
    /// Setzt einen normalen Status.
    pub fn info(&mut self, message: impl Into<String>) {
        self.status = message.into();
        self.status_is_error = false;
    }

    /// Setzt einen Fehlerstatus.
    pub fn error(&mut self, message: impl Into<String>) {
        self.status = message.into();
        self.status_is_error = true;
    }

    /// Markiert das Buch als geändert und das Layout als veraltet. Ein
    /// zwischenzeitlich berechneter Tausch-Vorschlag ist damit veraltet.
    pub fn touch(&mut self) {
        self.dirty = true;
        self.layout_dirty = true;
        self.swap_hint = None;
        self.page_hint = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_marks_layout_dirty() {
        let mut state = AppState {
            layout_dirty: false,
            ..AppState::default()
        };
        state.touch();
        assert!(state.dirty && state.layout_dirty);
    }

    #[test]
    fn touch_discards_a_stale_page_hint() {
        use crate::kernel::model::{PageHint, SectionId};
        let mut state = AppState {
            page_hint: Some(PageHint {
                section_id: SectionId::from_literal("s"),
                gain: 4.0,
            }),
            ..AppState::default()
        };
        state.touch();
        assert!(state.page_hint.is_none());
    }

    #[test]
    fn touch_discards_a_stale_swap_hint() {
        use crate::kernel::model::{PhotoId, SectionId, SwapHint};
        let mut state = AppState {
            swap_hint: Some(SwapHint {
                section_id: SectionId::from_literal("s"),
                photo_id: PhotoId::from_literal("a"),
                partner_id: PhotoId::from_literal("b"),
                gain: 1.0,
            }),
            ..AppState::default()
        };
        state.touch();
        assert!(state.swap_hint.is_none());
    }
}
