//! Orchestrierung des `.mcfx`-Exports: Template → Mapping → DOM → SQLite.

use std::{collections::VecDeque, path::Path};

use crate::kernel::{events::Event, layout::LayoutPlan, model::Book, state::AppState};

use super::{data_mcf, mcfx, page_mapper, template::Template};

/// Exportiert ein Buch mit fertigem `LayoutPlan` in eine `.mcfx`-Datei.
///
/// Die Vorlage wird hier aus einem Pfad gelesen. Projekte mit eingebetteter
/// Vorlage (SPEC-24) verwenden [`export_embedded`].
pub fn export(
    book: &Book,
    plan: &LayoutPlan,
    template_path: &Path,
    destination: &Path,
) -> Result<(), String> {
    let template = Template::load(template_path)?;
    export_with_template(book, plan, &template, destination)
}

/// Exportiert ausschließlich aus den im Projekt gespeicherten Vorlagendaten.
pub fn export_embedded(book: &Book, plan: &LayoutPlan, destination: &Path) -> Result<(), String> {
    let embedded = book
        .embedded_template
        .as_ref()
        .ok_or_else(|| "Projekt enthält keine eingebettete dm-Vorlage".to_owned())?;
    let template = Template::from_embedded(embedded)?;
    export_with_template(book, plan, &template, destination)
}

/// Exportiert mit einer bereits geladenen Vorlage.
fn export_with_template(
    book: &Book,
    plan: &LayoutPlan,
    template: &Template,
    destination: &Path,
) -> Result<(), String> {
    let mapped = page_mapper::map(book, plan, template)?;
    let prototype = template
        .normalpage_prototype()
        .cloned()
        .ok_or_else(|| "Kein normalpage-Prototyp im Template".to_owned())?;
    let mut root = template.root.clone();
    data_mcf::apply(&mut root, &mapped, &prototype)?;
    let xml = data_mcf::serialize(&root)?;
    mcfx::write(destination, template, &xml, &mapped)
}

/// Verarbeitet `export_cewe`-Events.
pub fn handle(event: &Event, state: &mut AppState, events: &mut VecDeque<Event>) -> bool {
    match event {
        Event::TemplateChanged(path) => {
            apply_template(state, path, events);
            true
        }
        Event::TemplateRemoved => {
            state.book.template = None;
            state.book.embedded_template = None;
            state.touch();
            events.push_back(Event::Notify(
                "Vorlage entfernt · Seitenmaße bleiben erhalten und sind wieder manuell editierbar"
                    .to_owned(),
            ));
            true
        }
        // Das Projekt-Slice hat zu diesem Zeitpunkt das Buch bereits geladen.
        // Eine darin gespeicherte Vorlage synchronisiert wieder die Seitenmaße
        // (SPEC-21), damit alte Projekte nicht mit Cover- oder Default-Maßen
        // exportieren. Projekte mit eingebetteter Vorlage (SPEC-24) brauchen
        // die externe Datei nicht mehr.
        Event::ProjectOpen(_) => {
            if state.book.embedded_template.is_none() {
                if let Some(path) = state.book.template.clone() {
                    apply_template(state, &path, events);
                }
            }
            true
        }
        Event::RequestExport(destination) => {
            let template = if let Some(embedded) = state.book.embedded_template.as_ref() {
                Template::from_embedded(embedded)
            } else if let Some(path) = state.book.template.as_ref() {
                Template::load(path)
            } else {
                events.push_back(Event::Error(
                    "Keine dm-Vorlage im Projekt gespeichert und keine externe Vorlage gewählt"
                        .to_owned(),
                ));
                return true;
            };
            let template = match template {
                Ok(template) => template,
                Err(error) => {
                    events.push_back(Event::Error(format!("Vorlage nicht nutzbar: {error}")));
                    return true;
                }
            };
            if let Some((width, height)) = template.normalpage_size_mm() {
                if (width - state.book.settings.page_width_mm).abs() > 1e-6
                    || (height - state.book.settings.page_height_mm).abs() > 1e-6
                {
                    events.push_back(Event::Error(format!(
                        "Seitenmaße passen nicht zur Vorlage: Projekt {}×{} mm, Vorlage {width}×{height} mm",
                        state.book.settings.page_width_mm, state.book.settings.page_height_mm
                    )));
                    return true;
                }
            }
            let Some(plan) = state.layout.clone() else {
                events.push_back(Event::Error("Layout noch nicht berechnet".to_owned()));
                return true;
            };
            match export_with_template(&state.book, &plan, &template, destination) {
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

/// Lädt eine Vorlage, übernimmt ihre inneren Einzelblattmaße (SPEC-21) und
/// speichert die für den Export benötigten Daten kompakt im Projekt (SPEC-24).
/// Das Cover bleibt vollständig unangetastet.
fn apply_template(state: &mut AppState, path: &Path, events: &mut VecDeque<Event>) {
    match Template::load(path) {
        Ok(template) => {
            let embedded = match template.to_embedded() {
                Ok(embedded) => embedded,
                Err(error) => {
                    events.push_back(Event::Error(format!(
                        "Vorlage lässt sich nicht ins Projekt übernehmen ({}): {error}",
                        path.display()
                    )));
                    return;
                }
            };
            if let Some((width, height)) = template.normalpage_size_mm() {
                state.book.settings.page_width_mm = width;
                state.book.settings.page_height_mm = height;
            }
            state.book.template = Some(path.to_path_buf());
            state.book.embedded_template = Some(embedded);
            state.touch();
        }
        Err(error) => events.push_back(Event::Error(format!(
            "Template fehlgeschlagen ({}): {error}",
            path.display()
        ))),
    }
}
