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
    let Event::RequestExport(destination) = event else {
        return false;
    };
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
        Err(error) => events.push_back(Event::Error(format!("Export fehlgeschlagen: {error}"))),
    }
    true
}
