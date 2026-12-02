//! UI des `weights`-Slices: Bildoptionen (Größe/Gewicht + Sortierung), die
//! erscheinen, wenn in der Buchvorschau auf ein Bild geklickt wird.

use std::collections::VecDeque;

use eframe::egui::{self, Ui};

use crate::kernel::{
    events::Event,
    model::{PhotoId, SectionId, Weight},
    state::AppState,
};

/// Optionen für das ausgewählte Foto `(Sektion, Foto)`.
///
/// `selected` wird geleert, wenn „Schließen" oder „Aus Sektion entfernen"
/// geklickt wird (die Auswahl ist transienter UI-Zustand der Composition Root).
pub fn photo_options(
    ui: &mut Ui,
    state: &AppState,
    events: &mut VecDeque<Event>,
    selected: &mut Option<(SectionId, PhotoId)>,
) {
    let Some((section_id, photo_id)) = selected.clone() else {
        return;
    };
    let Some(section) = state.book.section(&section_id) else {
        ui.label("Sektion nicht mehr vorhanden.");
        close_button(ui, selected);
        return;
    };
    let Some(index) = section.photos.iter().position(|photo| photo.id == photo_id) else {
        ui.label("Bild nicht mehr in der Sektion.");
        close_button(ui, selected);
        return;
    };

    let photo = &section.photos[index];
    let name = photo.path.file_name().map_or_else(
        || photo.path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    ui.label(egui::RichText::new(name).strong());
    ui.label(format!("{} × {} px", photo.px.0, photo.px.1));

    ui.separator();
    ui.label("Größe / Gewicht");
    ui.horizontal_wrapped(|ui| {
        for weight in Weight::all() {
            let is_selected = photo.weight == weight;
            if ui.selectable_label(is_selected, weight.label()).clicked() && !is_selected {
                events.push_back(Event::WeightSet(
                    section_id.clone(),
                    photo_id.clone(),
                    weight,
                ));
            }
        }
    });

    ui.separator();
    ui.label("Reihenfolge in der Sektion");
    let count = section.photos.len();
    ui.horizontal(|ui| {
        if ui
            .add_enabled(index > 0, egui::Button::new("← früher"))
            .clicked()
        {
            events.push_back(Event::PhotoMove {
                section_id: section_id.clone(),
                from: index,
                to: index - 1,
            });
        }
        if ui
            .add_enabled(index + 1 < count, egui::Button::new("später →"))
            .clicked()
        {
            events.push_back(Event::PhotoMove {
                section_id: section_id.clone(),
                from: index,
                to: index + 1,
            });
        }
    });

    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("Aus Sektion entfernen").clicked() {
            events.push_back(Event::PhotoRemove(section_id.clone(), photo_id.clone()));
            *selected = None;
        }
        close_button(ui, selected);
    });
}

fn close_button(ui: &mut Ui, selected: &mut Option<(SectionId, PhotoId)>) {
    if ui.button("Schließen").clicked() {
        *selected = None;
    }
}
