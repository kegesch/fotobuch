//! UI des `project`-Slices.

use std::collections::VecDeque;
use std::sync::mpsc;

use eframe::egui::{self, Ui};

use crate::kernel::{events::Event, model::Book, state::AppState};

/// UI-Zustand des `project`-Slices: Undo/Redo-Historie (M4).
#[derive(Default)]
#[allow(missing_debug_implementations)]
pub struct UiState {
    undo: Vec<Book>,
    redo: Vec<Book>,
    open_rx: Option<mpsc::Receiver<Option<std::path::PathBuf>>>,
}

impl UiState {
    /// Merkt sich ein Buch vor einer Änderung.
    pub fn push_undo(&mut self, book: &Book) {
        self.undo.push(book.clone());
        self.redo.clear();
    }

    /// Macht die letzte Änderung rückgängig und ersetzt das Buch.
    pub fn undo(&mut self, state: &mut AppState) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        self.redo.push(state.book.clone());
        state.book = previous;
        state.touch();
        true
    }

    /// Stellt die letzte rückgängig gemachte Änderung wieder her.
    pub fn redo(&mut self, state: &mut AppState) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(state.book.clone());
        state.book = next;
        state.touch();
        true
    }

    /// Ob Undo-Historie vorhanden ist.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Ob Redo-Historie vorhanden ist.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

/// Projekt-Kopfzeile: Neu / Öffnen / Speichern / Speichern als.
pub fn ui(ui: &mut Ui, state: &AppState, events: &mut VecDeque<Event>, ui_state: &mut UiState) {
    // Ausstehenden Öffnen-Dialog aus Hintergrund-Thread abholen.
    if let Some(rx) = ui_state.open_rx.take() {
        match rx.try_recv() {
            Ok(Some(path)) => events.push_back(Event::ProjectOpen(path)),
            Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {}
            Err(mpsc::TryRecvError::Empty) => {
                ui_state.open_rx = Some(rx);
                ui.ctx().request_repaint();
            }
        }
    }
    ui.horizontal(|ui| {
        if ui.button("Neu").clicked() {
            events.push_back(Event::ProjectNew);
        }
        if ui.button("Öffnen…").clicked() && ui_state.open_rx.is_none() {
            let (tx, rx) = mpsc::channel();
            ui_state.open_rx = Some(rx);
            std::thread::spawn(move || {
                let path = rfd::FileDialog::new().pick_file();
                let _ = tx.send(path);
            });
        }
        if ui.button("Speichern").clicked() {
            if let Some(path) = state.project_path.clone() {
                events.push_back(Event::ProjectSave(path));
            } else if let Some(path) = rfd::FileDialog::new()
                .add_filter("Fotobuch-Projekt", &["json"])
                .set_file_name("buch.foto.json")
                .save_file()
            {
                events.push_back(Event::ProjectSave(path));
            }
        }
        if ui.button("Speichern als…").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Fotobuch-Projekt", &["json"])
                .set_file_name("buch.foto.json")
                .save_file()
            {
                events.push_back(Event::ProjectSave(path));
            }
        }
        ui.separator();
        if ui
            .add_enabled(ui_state.can_undo(), egui::Button::new("Rückgängig"))
            .clicked()
        {
            events.push_back(Event::Undo);
        }
        if ui
            .add_enabled(ui_state.can_redo(), egui::Button::new("Wiederholen"))
            .clicked()
        {
            events.push_back(Event::Redo);
        }
    });

    ui.horizontal(|ui| {
        let name = state
            .project_path
            .as_ref()
            .map_or_else(|| "unbenannt".to_owned(), |path| path.display().to_string());
        ui.label(format!("Projekt: {name}"));
        if state.dirty {
            ui.colored_label(egui::Color32::from_rgb(230, 170, 40), "ungespeichert");
        }
    });
}
