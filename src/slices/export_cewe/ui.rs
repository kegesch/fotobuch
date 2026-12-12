//! UI des `export_cewe`-Slices.

use std::collections::VecDeque;

use eframe::egui::Ui;

use crate::kernel::{events::Event, state::AppState};

/// Export-Panel. Die harte L3-Regel wird im Status-Text explizit benannt.
pub fn ui(ui: &mut Ui, state: &AppState, events: &mut VecDeque<Event>) {
    ui.heading("Export (.mcfx)");
    if state.book.embedded_template.is_some() {
        ui.label("Vorlage: kompakt im Projekt gespeichert (standalone-Export möglich)");
    } else if let Some(path) = state.book.template.as_ref() {
        ui.label(format!("Vorlage (extern): {}", path.display()));
    } else {
        ui.label("Keine Vorlage im Projekt gespeichert.");
    }
    if ui.button("Vorlage wählen / ersetzen…").clicked() {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("dm-Projekt", &["mcfx"])
            .pick_file()
        {
            events.push_back(Event::TemplateChanged(path));
        }
    }
    if ui.button("Als .mcfx exportieren…").clicked() {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("CEWE Fotobuch", &["mcfx"])
            .set_file_name("fotobuch.mcfx")
            .save_file()
        {
            events.push_back(Event::RequestExport(path));
        }
    }
    // Anti-Halluzinations-Regel: nie behaupten, dm habe das Projekt geöffnet.
    ui.label("Headless validiert (L0–L2). GUI-Öffnen in dm ausstehend (L3).");
}
