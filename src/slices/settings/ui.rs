//! UI des `settings`-Slices.

use std::collections::VecDeque;

use eframe::egui::{self, Ui};

use crate::kernel::{
    events::Event,
    layout::{sanitize_aspect_cap, FRAME_ASPECT_CAP},
    model::Weight,
    state::AppState,
};

/// Einstellungen-Panel.
pub fn ui(ui: &mut Ui, state: &mut AppState, events: &mut VecDeque<Event>) {
    ui.heading("Einstellungen");
    let mut settings = state.book.settings.clone();
    let has_embedded = state.book.embedded_template.is_some();

    ui.label("dm-Vorlage (.mcfx)");
    if has_embedded {
        ui.label("Vorlage ist kompakt im Projekt gespeichert · Seitenmaße übernommen");
    } else if let Some(path) = state.book.template.as_ref() {
        ui.label(format!(
            "Pfad gespeichert, aber nicht eingebettet: {}",
            path.display()
        ));
    } else {
        ui.label("Keine Vorlage · Seitenmaße werden manuell eingestellt");
    }
    let pick_label = if has_embedded {
        "Vorlage ersetzen…"
    } else {
        "Vorlage wählen…"
    };
    if ui.button(pick_label).clicked() {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("dm-Projekt", &["mcfx"])
            .pick_file()
        {
            events.push_back(Event::TemplateChanged(path));
        }
    }
    if has_embedded && ui.button("Vorlage entfernen").clicked() {
        events.push_back(Event::TemplateRemoved);
    }

    ui.separator();
    if has_embedded {
        ui.label("Seite mm (aus Vorlage)");
        ui.label(format!(
            "{:.1} × {:.1} mm",
            state.book.settings.page_width_mm, state.book.settings.page_height_mm
        ));
    } else {
        ui.horizontal(|ui| {
            ui.label("Seite mm");
            ui.add(egui::DragValue::new(&mut settings.page_width_mm).range(50.0..=600.0));
            ui.label("x");
            ui.add(egui::DragValue::new(&mut settings.page_height_mm).range(50.0..=600.0));
        });
    }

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
        ui.label("Crop-Limit");
        ui.add(
            egui::DragValue::new(&mut settings.max_aspect_factor)
                .range(1.0..=3.0)
                .speed(0.01)
                .suffix("×"),
        );
        let cap = sanitize_aspect_cap(settings.max_aspect_factor);
        ui.label(format!("max. {:.0} % Crop", (1.0 - 1.0 / cap) * 100.0));
        ui.label("(nur Auto-Layout; manuell gezogene Rahmen sind frei)");
        if ui.button("Zurücksetzen").clicked() {
            settings.max_aspect_factor = FRAME_ASPECT_CAP;
        }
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
}
