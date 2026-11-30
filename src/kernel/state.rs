//! Gemeinsamer, mutable Zustand. Nur Domain-Daten und Status — keine UI-Widgets,
//! keine Slice-Interna (AGENTS.md §3).

use std::path::PathBuf;

use crate::kernel::{layout::LayoutPlan, model::Book};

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

    /// Markiert das Buch als geändert und das Layout als veraltet.
    pub const fn touch(&mut self) {
        self.dirty = true;
        self.layout_dirty = true;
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
}
