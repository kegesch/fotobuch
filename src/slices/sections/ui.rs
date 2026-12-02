//! UI des `sections`-Slices: kompakter Sektions-Kopf (Einstellungen) und
//! der „+ Sektion"-Button zwischen den Sektionen der Hauptfläche.

use std::collections::VecDeque;

use eframe::egui::{self, Ui};

use crate::kernel::{events::Event, state::AppState};

/// Kopf einer Sektion: Name, Seitenanzahl, Reihenfolge, Entfernen.
/// Die Werte werden nicht direkt mutiert, sondern als Events gemeldet
/// (Kommunikation nur über `kernel`-Events, AGENTS.md §3).
pub fn section_header(ui: &mut Ui, state: &AppState, events: &mut VecDeque<Event>, index: usize) {
    let Some(section) = state.book.sections.get(index) else {
        return;
    };
    let id = section.id.clone();
    let section_count = state.book.sections.len();

    ui.horizontal(|ui| {
        ui.strong(format!("{}", index + 1));
        let mut name = section.name.clone();
        if ui
            .add(
                egui::TextEdit::singleline(&mut name)
                    .id(egui::Id::new(("section-name", id.as_str())))
                    .desired_width(170.0),
            )
            .changed()
        {
            events.push_back(Event::SectionRename(id.clone(), name));
        }
        ui.label("Seiten:");
        let mut pages = section.pages;
        if ui
            .add(egui::DragValue::new(&mut pages).range(1..=250))
            .changed()
        {
            events.push_back(Event::SectionPagesChanged(id.clone(), pages));
        }
        ui.label(format!("{} Fotos", section.photos.len()));

        if ui.small_button("↑").clicked() && index > 0 {
            events.push_back(Event::SectionMove {
                from: index,
                to: index - 1,
            });
        }
        if ui.small_button("↓").clicked() && index + 1 < section_count {
            events.push_back(Event::SectionMove {
                from: index,
                to: index + 1,
            });
        }
        if ui.small_button("✕").clicked() {
            events.push_back(Event::SectionRemove(id.clone()));
        }
    });
}

/// „+ Sektion anlegen"-Button: steht nach jeder Sektion (damit zwischen
/// Sektionen) und ist bei leerer Hauptfläche der einzige Button.
pub fn add_button(ui: &mut Ui, state: &AppState, events: &mut VecDeque<Event>) {
    if ui.button("+ Sektion anlegen").clicked() {
        let name = format!("Sektion {}", state.book.sections.len() + 1);
        events.push_back(Event::SectionAdd(name));
    }
}
