//! UI des `sections`-Slices: kompakter Sektions-Kopf, Seiten-Buttons am
//! Sektionsende und der „+ Sektion"-Button.

use std::collections::VecDeque;

use eframe::egui::{self, Color32, Id, Pos2, Rect, Response, Stroke, Ui, Vec2};

use super::MAX_SECTION_PAGES;
use crate::kernel::{events::Event, model::Section, state::AppState};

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
        ui.strong(format!("Sektion {}", index + 1));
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
        ui.label(page_count_label(section.pages));
        ui.label(format!("{} Fotos", section.photos.len()));

        if icon_button(
            ui,
            Id::new(("section-up", id.as_str())),
            SectionIcon::Up,
            index > 0,
        )
        .on_hover_text("Sektion nach oben")
        .clicked()
        {
            events.push_back(Event::SectionMove {
                from: index,
                to: index - 1,
            });
        }
        if icon_button(
            ui,
            Id::new(("section-down", id.as_str())),
            SectionIcon::Down,
            index + 1 < section_count,
        )
        .on_hover_text("Sektion nach unten")
        .clicked()
        {
            events.push_back(Event::SectionMove {
                from: index,
                to: index + 1,
            });
        }
        if icon_button(
            ui,
            Id::new(("section-remove", id.as_str())),
            SectionIcon::Remove,
            true,
        )
        .on_hover_text("Sektion entfernen")
        .clicked()
        {
            events.push_back(Event::SectionRemove(id.clone()));
        }
    });
}

#[derive(Clone, Copy)]
enum SectionIcon {
    Up,
    Down,
    Remove,
}

/// Kompakter Button mit Vektor-Icon. Bewusst ohne Schrift-Glyphe: eguis
/// Standardfont stellt Pfeile und ✕ sonst als leere Kästchen dar.
fn icon_button(ui: &mut Ui, id: Id, icon: SectionIcon, enabled: bool) -> Response {
    let response = ui
        .push_id(id, |ui| {
            ui.add_enabled(
                enabled,
                egui::Button::new("").min_size(Vec2::new(28.0, 24.0)),
            )
        })
        .inner;
    let color = if !enabled {
        Color32::from_gray(90)
    } else if response.hovered() {
        Color32::from_rgb(80, 180, 255)
    } else {
        Color32::from_gray(180)
    };
    let stroke = Stroke::new(1.5_f32, color);
    for segment in icon_segments(response.rect, icon) {
        ui.painter().line_segment(segment, stroke);
    }
    response
}

fn icon_segments(rect: Rect, icon: SectionIcon) -> Vec<[Pos2; 2]> {
    let center_x = rect.center().x;
    match icon {
        SectionIcon::Up => vec![
            [
                Pos2::new(center_x, rect.bottom() - 5.0),
                Pos2::new(center_x, rect.top() + 5.0),
            ],
            [
                Pos2::new(center_x - 4.0, rect.top() + 9.0),
                Pos2::new(center_x, rect.top() + 5.0),
            ],
            [
                Pos2::new(center_x, rect.top() + 5.0),
                Pos2::new(center_x + 4.0, rect.top() + 9.0),
            ],
        ],
        SectionIcon::Down => vec![
            [
                Pos2::new(center_x, rect.top() + 5.0),
                Pos2::new(center_x, rect.bottom() - 5.0),
            ],
            [
                Pos2::new(center_x - 4.0, rect.bottom() - 9.0),
                Pos2::new(center_x, rect.bottom() - 5.0),
            ],
            [
                Pos2::new(center_x, rect.bottom() - 5.0),
                Pos2::new(center_x + 4.0, rect.bottom() - 9.0),
            ],
        ],
        SectionIcon::Remove => vec![
            [
                Pos2::new(rect.left() + 8.0, rect.top() + 7.0),
                Pos2::new(rect.right() - 8.0, rect.bottom() - 7.0),
            ],
            [
                Pos2::new(rect.right() - 8.0, rect.top() + 7.0),
                Pos2::new(rect.left() + 8.0, rect.bottom() - 7.0),
            ],
        ],
    }
}

/// Passiver Hinweis: eine zusätzliche Seite würde hier helfen.
///
/// Beschluss 2026-12-14. Der Klick fügt genau eine Seite hinzu (ein
/// Undo-Schritt); ohne Klick bleibt alles unverändert.
pub fn page_hint_badge(ui: &mut Ui, state: &AppState, events: &mut VecDeque<Event>, index: usize) {
    let Some(hint) = state.page_hint.as_ref() else {
        return;
    };
    let Some(section) = state.book.sections.get(index) else {
        return;
    };
    if hint.section_id != section.id || section.pages >= super::MAX_SECTION_PAGES {
        return;
    }
    let button = egui::Button::new(format!("+ Seite? (+{:.0} %)", hint.gain.max(0.0)));
    if ui
        .add(button)
        .on_hover_text(format!(
            "Eine zusätzliche Seite verbessert die Gesamt-Fitness um ca. {:.0} %.
Nur nach einem Klick wird sie eingefügt ( ein Undo-Schritt).",
            hint.gain.max(0.0)
        ))
        .clicked()
    {
        events.push_back(Event::SectionPagesChanged(
            section.id.clone(),
            section.pages + 1,
        ));
    }
}

/// Deutsche Seitenanzahl für Kopf und Seiten-Buttons.
#[must_use]
pub fn page_count_label(pages: u16) -> String {
    if pages == 1 {
        "1 Seite".to_owned()
    } else {
        format!("{pages} Seiten")
    }
}

/// Seiten werden bewusst nicht mehr per Drag-Wert geändert, sondern über
/// Buttons am Ende der Sektion. Jeder Klick ändert genau ein Einzelblatt.
pub fn page_buttons(ui: &mut Ui, section: &Section, events: &mut VecDeque<Event>) {
    ui.horizontal(|ui| {
        if ui
            .add_enabled(section.pages > 1, egui::Button::new("- Seite"))
            .on_hover_text("Eine Seite am Ende der Sektion entfernen")
            .clicked()
        {
            events.push_back(Event::SectionPagesChanged(
                section.id.clone(),
                section.pages - 1,
            ));
        }
        if ui
            .add_enabled(
                section.pages < MAX_SECTION_PAGES,
                egui::Button::new("+ Seite"),
            )
            .on_hover_text("Eine Seite am Ende der Sektion hinzufügen")
            .clicked()
        {
            events.push_back(Event::SectionPagesChanged(
                section.id.clone(),
                section.pages + 1,
            ));
        }
        ui.label(page_count_label(section.pages));
    });
}

/// „+ Sektion anlegen"-Button: steht nach der letzten Sektion und ist bei
/// leerer Hauptfläche der einzige Button.
pub fn add_button(ui: &mut Ui, state: &AppState, events: &mut VecDeque<Event>) {
    if ui.button("+ Sektion anlegen").clicked() {
        let name = format!("Sektion {}", state.book.sections.len() + 1);
        events.push_back(Event::SectionAdd(name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_icons_stay_inside_their_buttons() {
        let rect = Rect::from_min_size(Pos2::new(20.0, 30.0), Vec2::new(28.0, 24.0));
        for icon in [SectionIcon::Up, SectionIcon::Down, SectionIcon::Remove] {
            for [start, end] in icon_segments(rect, icon) {
                assert!(rect.contains(start) && rect.contains(end));
            }
        }
    }

    #[test]
    fn page_count_uses_singular_and_plural() {
        assert_eq!(page_count_label(1), "1 Seite");
        assert_eq!(page_count_label(2), "2 Seiten");
    }
}
