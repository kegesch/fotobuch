//! Orchestrierung des `.mcfx`-Exports: Template → Mapping → DOM → SQLite.

use std::{collections::VecDeque, path::Path};

use crate::kernel::{events::Event, layout::LayoutPlan, model::Book, state::AppState};

use super::{data_mcf, mcfx, page_mapper, template::Template};

/// Exportiert ein Buch mit fertigem `LayoutPlan` in eine `.mcfx`-Datei.
pub fn export(
    book: &Book,
    plan: &LayoutPlan,
    template_path: &Path,
    destination: &Path,
) -> Result<(), String> {
    let template = Template::load(template_path)?;
    let mapped = page_mapper::map(book, plan, &template)?;
    let prototype = template
        .normalpage_prototype()
        .cloned()
        .ok_or_else(|| "Kein normalpage-Prototyp im Template".to_owned())?;
    let mut root = template.root.clone();
    data_mcf::apply(&mut root, &mapped, &prototype)?;
    let xml = data_mcf::serialize(&root)?;
    mcfx::write(destination, &template, &xml, &mapped)
}

/// Verarbeitet `export_cewe`-Events.
pub fn handle(event: &Event, state: &mut AppState, events: &mut VecDeque<Event>) -> bool {
    match event {
        Event::TemplateChanged(path) => {
            apply_template(state, path, events);
            true
        }
        // Das Projekt-Slice hat zu diesem Zeitpunkt das Buch bereits geladen.
        // Eine darin gespeicherte Vorlage synchronisiert wieder die Seitenmaße
        // (SPEC-21), damit alte Projekte nicht mit Cover- oder Default-Maßen
        // exportieren.
        Event::ProjectOpen(_) => {
            if let Some(path) = state.book.template.clone() {
                apply_template(state, &path, events);
            }
            true
        }
        Event::RequestExport(destination) => {
            let Some(template_path) = state.book.template.clone() else {
                events.push_back(Event::Error("Keine dm-Vorlage gewählt".to_owned()));
                return true;
            };
            let Some(plan) = state.layout.clone() else {
                events.push_back(Event::Error("Layout noch nicht berechnet".to_owned()));
                return true;
            };
            match export(&state.book, &plan, &template_path, destination) {
                Ok(()) => {
                    events.push_back(Event::ExportFinished(destination.clone()));
                    events.push_back(Event::Notify(format!(
                        "Exportiert: {} (L0–L2 headless; GUI-Öffnen in dm ausstehend)",
                        destination.display()
                    )));
                }
                Err(error) => {
                    events.push_back(Event::Error(format!("Export fehlgeschlagen: {error}")));
                }
            }
            true
        }
        _ => false,
    }
}

/// Lädt eine Vorlage und übernimmt ihre inneren Einzelblattmaße (SPEC-21).
/// Das Cover bleibt vollständig unangetastet.
fn apply_template(state: &mut AppState, path: &Path, events: &mut VecDeque<Event>) {
    match Template::load(path) {
        Ok(template) => {
            if let Some((width, height)) = template.normalpage_size_mm() {
                state.book.settings.page_width_mm = width;
                state.book.settings.page_height_mm = height;
            }
            state.book.template = Some(path.to_path_buf());
            state.touch();
        }
        Err(error) => events.push_back(Event::Error(format!(
            "Template fehlgeschlagen ({}): {error}",
            path.display()
        ))),
    }
}
