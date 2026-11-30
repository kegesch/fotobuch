//! UI des `settings`-Slices.

use std::collections::VecDeque;

use eframe::egui::{self, Ui};

use crate::kernel::{events::Event, model::Weight, state::AppState};

/// Einstellungen-Panel.
pub fn ui(ui: &mut Ui, state: &mut AppState, events: &mut VecDeque<Event>) {
    ui.heading("Einstellungen");
    let mut settings = state.book.settings.clone();

    ui.horizontal(|ui| {
        ui.label("Abstand mm");
        ui.add(egui::DragValue::new(&mut settings.gap_mm).range(0.0..=30.0));
    });
    ui.horizontal(|ui| {
        ui.label("Rand mm");
        ui.add(egui::DragValue::new(&mut settings.margin_mm).range(0.0..=50.0));
    });
    ui.horizontal(|ui| {
        ui.label("Falz mm");
        ui.add(egui::DragValue::new(&mut settings.gutter_mm).range(0.0..=50.0));
    });
    ui.horizontal(|ui| {
        ui.label("Min. Slot mm");
        ui.add(egui::DragValue::new(&mut settings.min_slot_mm).range(0.0..=100.0));
    });
    ui.horizontal(|ui| {
        ui.label("Seite mm");
        ui.add(egui::DragValue::new(&mut settings.page_width_mm).range(50.0..=600.0));
        ui.label("×");
        ui.add(egui::DragValue::new(&mut settings.page_height_mm).range(50.0..=600.0));
    });

    ui.separator();
    ui.label("Gewichts-Ratios");
    for weight in Weight::all() {
        ui.horizontal(|ui| {
            ui.label(weight.label());
            ui.add(egui::DragValue::new(&mut settings.ratios[weight.index()]).range(0.0..=20.0));
        });
    }
    if ui.button("Ratios zurücksetzen").clicked() {
        settings.ratios = [5.0, 3.0, 1.0, 0.5];
    }

    if settings != state.book.settings {
        events.push_back(Event::SettingsChanged(settings));
    }

    ui.separator();
    ui.label("dm-Vorlage (.mcfx)");
    let template = state
        .book
        .template
        .as_ref()
        .map_or_else(|| "keine".to_owned(), |path| path.display().to_string());
    ui.label(template);
    if ui.button("Vorlage wählen…").clicked() {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("dm-Projekt", &["mcfx"])
            .pick_file()
        {
            events.push_back(Event::TemplateChanged(path));
        }
    }
}
