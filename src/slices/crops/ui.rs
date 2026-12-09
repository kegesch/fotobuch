//! UI des `crops`-Slices: Hinweis und Zurücksetzen in den Bildoptionen.

use std::collections::VecDeque;

use eframe::egui::{self, Ui};

use crate::kernel::{
    events::Event,
    model::{PhotoId, SectionId},
    state::AppState,
};

/// Zeigt den Zustand des Bildausschnitts und setzt ihn auf die Mitte zurück.
pub fn options(
    ui: &mut Ui,
    state: &AppState,
    events: &mut VecDeque<Event>,
    section_id: &SectionId,
    photo_id: &PhotoId,
) {
    let Some(center) = state
        .book
        .section(section_id)
        .and_then(|section| section.photos.iter().find(|photo| &photo.id == photo_id))
        .map(|photo| photo.crop_center)
    else {
        return;
    };
    ui.separator();
    ui.label("Bildausschnitt");
    ui.label(
        egui::RichText::new("Bild im Rahmen ziehen, um den sichtbaren Ausschnitt zu verschieben.")
            .small(),
    );
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !center.is_centered(),
                egui::Button::new("Bildausschnitt zurücksetzen"),
            )
            .clicked()
        {
            events.push_back(Event::CropCenterReset(section_id.clone(), photo_id.clone()));
        }
        if !center.is_centered() {
            ui.label(
                egui::RichText::new(format!(
                    "Mittelpunkt: {:.0} % / {:.0} %",
                    center.x * 100.0,
                    center.y * 100.0
                ))
                .small(),
            );
        }
    });
}
