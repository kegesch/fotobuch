//! UI des `weights`-Slices: 4-Wege-Toggle pro Foto + Bulk-Set pro Sektion.

use std::collections::VecDeque;

use eframe::egui::Ui;

use crate::kernel::{events::Event, model::Weight, state::AppState};

/// Panel „Gewichte" — zeigt alle Fotos aller Sektionen.
pub fn ui(ui: &mut Ui, state: &mut AppState, events: &mut VecDeque<Event>) {
    ui.heading("Gewichte");
    ui.label("Groß 5× · Mittel 3× · Klein 1× · Sehr klein 0,5×");

    for section in &state.book.sections {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.strong(&section.name);
                for weight in Weight::all() {
                    if ui
                        .small_button(format!("Alle {}", weight.label()))
                        .clicked()
                    {
                        events.push_back(Event::WeightBulkSet(section.id.clone(), weight));
                    }
                }
            });
            for photo in &section.photos {
                ui.horizontal(|ui| {
                    let name = photo.path.file_name().map_or_else(
                        || photo.path.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    ui.label(name);
                    for weight in Weight::all() {
                        let selected = photo.weight == weight;
                        let button = ui.selectable_label(selected, weight.label());
                        if button.clicked() && !selected {
                            events.push_back(Event::WeightSet(
                                section.id.clone(),
                                photo.id.clone(),
                                weight,
                            ));
                        }
                    }
                });
            }
        });
    }
}
