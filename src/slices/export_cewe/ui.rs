//! UI des `export_cewe`-Slices.

use std::collections::VecDeque;

use eframe::egui::Ui;

use crate::kernel::{events::Event, state::AppState};

/// Export-Panel. Die harte L3-Regel wird im Status-Text explizit benannt.
pub fn ui(ui: &mut Ui, state: &AppState, events: &mut VecDeque<Event>) {
    ui.heading("Export (.mcfx)");
    let template = state.book.template.as_ref().map_or_else(
        || "keine Vorlage gewählt".to_owned(),
        |path| path.display().to_string(),
    );
    ui.label(template);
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
