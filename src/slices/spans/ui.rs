//! UI des `spans`-Slices (M4): der Toggle in den „Bildoptionen".

use std::collections::VecDeque;

use eframe::egui::Ui;

use crate::kernel::{
    events::Event,
    model::{PhotoId, SectionId},
    state::AppState,
};

/// Toggle „über die Seitenmitte spannen" für das aktuell ausgewählte Foto.
/// Die Auswahl (`selected`) ist transienter UI-Zustand der Composition Root.
pub fn span_toggle(
    ui: &mut Ui,
    state: &AppState,
    events: &mut VecDeque<Event>,
    selected: &Option<(SectionId, PhotoId)>,
) {
    let Some((section_id, photo_id)) = selected else {
        return;
    };
    let Some(section) = state.book.section(section_id) else {
        return;
    };
    let Some(photo) = section.photos.iter().find(|photo| &photo.id == photo_id) else {
        return;
    };

    let mut value = photo.span;
    if ui
        .checkbox(&mut value, "Über die Seitenmitte spannen (Doppelseite)")
        .on_hover_text(
            "Das Bild liegt mittig über der Falz; die übrigen Bilder \
             ordnen sich rundherum ein — auch links und rechts daneben.",
        )
        .changed()
    {
        events.push_back(Event::SpanSet(section_id.clone(), photo_id.clone(), value));
    }
}
