//! UI des `sections`-Slices: Liste, Umbenennen, Seiten-Spinner, Reorder.

use std::collections::VecDeque;

use eframe::egui::{self, Ui};

use crate::kernel::{events::Event, state::AppState};

/// Sektionsliste im linken Bereich.
pub fn ui(ui: &mut Ui, state: &mut AppState, events: &mut VecDeque<Event>) {
    ui.heading("Sektionen");
    ui.horizontal(|ui| {
        if ui.button("+ Sektion").clicked() {
            let name = format!("Sektion {}", state.book.sections.len() + 1);
            events.push_back(Event::SectionAdd(name));
        }
        ui.label(format!("{} Sektionen", state.book.sections.len()));
    });

    let count = state.book.sections.len();
    let sections = &state.book.sections;
    for (index, section) in sections.iter().enumerate() {
        let id = section.id.clone();
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label(format!("{}", index + 1));
                let mut name = section.name.clone();
                if ui.text_edit_singleline(&mut name).changed() {
                    events.push_back(Event::SectionRename(id.clone(), name));
                }
                if ui.small_button("↑").clicked() && index > 0 {
                    events.push_back(Event::SectionMove {
                        from: index,
                        to: index - 1,
                    });
                }
                if ui.small_button("↓").clicked() && index + 1 < count {
                    events.push_back(Event::SectionMove {
                        from: index,
                        to: index + 1,
                    });
                }
                if ui.small_button("✕").clicked() {
                    events.push_back(Event::SectionRemove(id.clone()));
                }
            });
            ui.horizontal(|ui| {
                ui.label("Seiten:");
                let mut pages = state.book.sections[index].pages;
                if ui
                    .add(egui::DragValue::new(&mut pages).range(1..=250))
                    .changed()
                {
                    events.push_back(Event::SectionPagesChanged(id.clone(), pages));
                }
                let photo_count = section.photos.len();
                ui.label(format!("{photo_count} Fotos"));
            });
        });
    }
    if state.book.sections.is_empty() {
        ui.label("Noch keine Sektion — „+ Sektion“ klicken.");
    }
}
