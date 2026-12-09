//! UI des Auto-Modus. Die UI kennt nur Kernel-Typen und die reine Planung des
//! eigenen Slices; welche Bildquelle gerade geladen ist, übergibt `main.rs`.

use std::collections::VecDeque;

use eframe::egui::{self, Ui};

use crate::kernel::{
    events::{AutoGrouping, AutoOptions, AutoSourcePhoto, Event},
    state::AppState,
};

use super::use_case;

/// UI-Zustand des Auto-Modus (gehört zum Slice, nicht zum Kernel).
#[derive(Debug, Default)]
pub struct UiState {
    pub options: AutoOptions,
}

/// Einstellungsfenster für den Auto-Modus.
pub fn ui(
    ui: &mut Ui,
    state: &AppState,
    events: &mut VecDeque<Event>,
    ui_state: &mut UiState,
    source: &[AutoSourcePhoto],
    busy: bool,
) {
    let options = use_case::normalized_options(&ui_state.options);
    ui_state.options = options.clone();
    let preview = use_case::preview(&options, source, state);

    ui.label(
        "Erstellt Sektionen aus der zuletzt geöffneten Bildquelle. \
         Kleine benachbarte Aufnahmetage werden zusammengeführt; große Tage \
         werden auf die maximale Sektionsgröße aufgeteilt.",
    );
    ui.separator();

    ui.horizontal(|ui| {
        ui.radio_value(
            &mut ui_state.options.grouping,
            AutoGrouping::ByDay,
            "Nach Aufnahmedatum",
        );
        ui.radio_value(
            &mut ui_state.options.grouping,
            AutoGrouping::ByCount,
            "Feste Bildanzahl",
        );
    });
    if ui_state.options.grouping == AutoGrouping::ByDay {
        ui.label(
            egui::RichText::new("Empfohlen: chronologisch und mit lesbaren Datumsnamen.")
                .weak()
                .small(),
        );
    }

    let max_photos = ui_state.options.max_photos;
    let size_label = if ui_state.options.grouping == AutoGrouping::ByDay {
        "Max. Bilder pro Sektion"
    } else {
        "Bilder pro Sektion"
    };
    ui.add(egui::Slider::new(&mut ui_state.options.max_photos, 8..=100).text(size_label));
    ui.add_enabled(
        ui_state.options.grouping == AutoGrouping::ByDay,
        egui::Slider::new(&mut ui_state.options.min_photos, 1..=max_photos)
            .text("Min. Bilder pro Sektion"),
    );
    ui.add(egui::Slider::new(&mut ui_state.options.photos_per_page, 1..=8).text("Fotos pro Seite"));
    ui.checkbox(
        &mut ui_state.options.only_unused,
        "Nur noch nicht benutzte Bilder",
    );

    ui.separator();
    ui.label(format!("{} Bilder in der Quelle", source.len()));
    if preview.photos > 0 {
        ui.strong(format!(
            "{} Bilder → {} Sektion(en)",
            preview.photos, preview.sections
        ));
    } else {
        ui.label("Keine passenden Bilder.");
    }
    if preview.unknown_dates > 0 {
        ui.label(format!(
            "{} Bild(er) ohne Aufnahmedatum → eigene Sektion am Ende",
            preview.unknown_dates
        ));
    }
    if source.is_empty() {
        ui.label("Zuerst einen Ordner oder ein Immich-Album öffnen.");
    }
    if busy {
        ui.label("Originale werden noch nachgeladen …");
    }

    let can_create = preview.photos > 0 && !busy;
    if ui
        .add_enabled(can_create, egui::Button::new("Sektionen erstellen"))
        .clicked()
    {
        events.push_back(Event::AutoCreateRequested(ui_state.options.clone()));
    }
}
