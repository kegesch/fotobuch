//! UI des `frames`-Slices: Status und Zurücksetzen in den Bildoptionen.

use std::collections::VecDeque;

use eframe::egui::Ui;

use crate::kernel::{
    events::Event,
    model::{PhotoId, SectionId},
    state::AppState,
};

/// Zeigt den manuellen Rahmenzustand und bietet das Zurücksetzen auf Auto an.
pub fn options(
    ui: &mut Ui,
    state: &AppState,
    events: &mut VecDeque<Event>,
    section_id: &SectionId,
    photo_id: &PhotoId,
) {
    let Some(photo) = state
        .book
        .section(section_id)
        .and_then(|section| section.photos.iter().find(|photo| &photo.id == photo_id))
    else {
        return;
    };
    ui.separator();
    ui.label("Rahmen / Größe");
    ui.label(
        eframe::egui::RichText::new(
            "Bild auswählen und an den blauen Griffen ziehen: Seiten ändern Breite oder Höhe, \
             Ecken skalieren proportional. Die übrigen Bilder rücken automatisch zurecht.",
        )
        .small(),
    );
    if let Some(frame) = photo.manual_frame {
        ui.label(format!(
            "Manueller Rahmen: {:.1} × {:.1} mm",
            frame.rect_mm.w, frame.rect_mm.h
        ));
        if ui.button("Rahmen auf Auto-Layout zurücksetzen").clicked() {
            events.push_back(Event::FrameReset(section_id.clone(), photo_id.clone()));
        }
    } else {
        ui.label("Rahmen folgt dem Auto-Layout.");
    }
    ui.label(
        eframe::egui::RichText::new(
            "Wenn nach dem Ziehen nicht genug Platz für alle Fotos bleibt, bleibt diese Seite automatisch angeordnet.",
        )
        .weak()
        .small(),
    );
}
