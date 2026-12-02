//! Composition Root: eframe-App, Slice-Registry und Event-Bus (`VecDeque`).
//!
//! Layout der Oberfläche (Nutzervorgabe):
//! * **links** (`SidePanel`): ausschließlich die Bilder-Ablage (`photos`).
//! * **Mitte** (`CentralPanel`): Sektionen mit Buchvorschau (`board`), jeweils
//!   ein „+ Sektion"-Button dazwischen; Drop-Ziel für Bilder; Klick auf ein
//!   Bild öffnet die Bildoptionen.
//! * **oben**: Projekt-Aktionen, Status, Tore zu Einstellungen/Export (als
//!   Fenster, damit links nichts anderes steht).
//!
//! Alle Fachlogik liegt in `fotobuch::slices`; dieses Modul verdrahtet nur.

use std::{collections::VecDeque, path::PathBuf};

use eframe::egui;
use fotobuch::{
    kernel::{
        events::Event,
        model::{PhotoId, SectionId},
        state::AppState,
    },
    slices::{export_cewe, layout, photos, preview, project, sections, settings, weights},
};

/// Die App: gemeinsamer State, Event-Queue und UI-Zustände der Slices.
#[derive(Default)]
struct App {
    state: AppState,
    events: VecDeque<Event>,
    project_ui: project::ui::UiState,
    photos_ui: photos::ui::UiState,
    preview_ui: preview::ui::UiState,
    show_settings: bool,
    show_export: bool,
    /// Ausgewähltes Foto für die Bildoptionen (transienter UI-Zustand).
    selected: Option<(SectionId, PhotoId)>,
}

impl App {
    /// Verarbeitet alle anstehenden Events, bis die Queue leer ist.
    fn drain_events(&mut self) {
        while let Some(event) = self.events.pop_front() {
            let was_dirty = self.state.layout_dirty;
            let before = if matches!(event, Event::Undo | Event::Redo) {
                None
            } else {
                Some(self.state.book.clone())
            };

            match &event {
                Event::Notify(message) => self.state.info(message.clone()),
                Event::Error(message) => self.state.error(message.clone()),
                _ => {}
            }

            project::use_case::handle(
                &event,
                &mut self.state,
                &mut self.events,
                &mut self.project_ui,
            );
            sections::use_case::handle(&event, &mut self.state, &mut self.events);
            photos::use_case::handle(
                &event,
                &mut self.state,
                &mut self.events,
                &mut self.photos_ui,
            );
            weights::use_case::handle(&event, &mut self.state, &mut self.events);
            settings::use_case::handle(&event, &mut self.state, &mut self.events);
            layout::use_case::handle(&event, &mut self.state, &mut self.events);
            preview::ui::handle(&event, &mut self.preview_ui);
            export_cewe::use_case::handle(&event, &mut self.state, &mut self.events);

            if let Some(before) = before {
                if self.state.book != before {
                    self.project_ui.push_undo(&before);
                }
            }

            if self.state.layout_dirty && !was_dirty {
                layout::use_case::note_change(&mut self.state);
            }
        }
    }

    /// Verwirft eine Auswahl, deren Foto inzwischen entfernt wurde.
    fn prune_selection(&mut self) {
        let Some((section_id, photo_id)) = self.selected.clone() else {
            return;
        };
        let exists = self
            .state
            .book
            .section(&section_id)
            .is_some_and(|section| section.photos.iter().any(|photo| photo.id == photo_id));
        if !exists {
            self.selected = None;
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Some(result) = self.photos_ui.loader.try_recv() {
            match result.data {
                Ok(data) => self
                    .events
                    .push_back(Event::ThumbnailReady(result.id, data)),
                Err(message) => self
                    .events
                    .push_back(Event::Error(format!("Thumbnail: {message}"))),
            }
        }

        self.drain_events();
        layout::use_case::tick(&self.state, &mut self.events);
        self.drain_events();
        self.prune_selection();

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            project::ui::ui(ui, &self.state, &mut self.events, &self.project_ui);
            ui.horizontal(|ui| {
                ui.toggle_value(&mut self.show_settings, "Einstellungen");
                ui.toggle_value(&mut self.show_export, "Export (.mcfx)");
                let color = if self.state.status_is_error {
                    egui::Color32::from_rgb(230, 90, 90)
                } else {
                    egui::Color32::from_gray(190)
                };
                ui.colored_label(color, &self.state.status);
            });
        });

        // Breite begrenzen: ein SidePanel misst seinen Inhalt in einem
        // Sizing-Pass mit unbegrenzter Breite; ohne Obergrenze wächst es auf
        // die ganze Fensterbreite, sobald ein Raster viele Kacheln hat.
        egui::SidePanel::left("bilder")
            .default_width(360.0)
            .min_width(260.0)
            .max_width(480.0)
            .resizable(true)
            .show(ctx, |ui| {
                photos::ui::ui(ui, &self.state, &mut self.events, &mut self.photos_ui);
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            board(
                ui,
                &self.state,
                &mut self.events,
                &mut self.preview_ui,
                &mut self.selected,
            );
        });

        if self.show_settings {
            let mut open = self.show_settings;
            egui::Window::new("Einstellungen")
                .open(&mut open)
                .show(ctx, |ui| {
                    settings::ui::ui(ui, &mut self.state, &mut self.events);
                });
            self.show_settings = open;
        }
        if self.show_export {
            let mut open = self.show_export;
            egui::Window::new("Export (.mcfx)")
                .open(&mut open)
                .show(ctx, |ui| {
                    export_cewe::ui::ui(ui, &self.state, &mut self.events);
                });
            self.show_export = open;
        }
        if self.selected.is_some() {
            let mut open = true;
            egui::Window::new("Bildoptionen")
                .resizable(false)
                .open(&mut open)
                .show(ctx, |ui| {
                    weights::ui::photo_options(
                        ui,
                        &self.state,
                        &mut self.events,
                        &mut self.selected,
                    );
                });
            if !open {
                self.selected = None;
            }
        }
    }
}

/// Hauptfläche: Sektionen als Karten mit kompakter Buchvorschau.
///
/// Jede Karte ist eine `dnd_drop_zone` für die `PathBuf`-Payload der linken
/// Bilder-Ablage; ein Drop meldet `PhotosAdd`. Ein Klick auf ein Bild wird als
/// Auswahl nach oben gereicht (`selected`). Die einzelnen Widgets kommen aus
/// den Slices — hier wird nur verdrahtet (VSA, AGENTS.md §3).
fn board(
    ui: &mut egui::Ui,
    state: &AppState,
    events: &mut VecDeque<Event>,
    preview_ui: &mut preview::ui::UiState,
    selected: &mut Option<(SectionId, PhotoId)>,
) {
    ui.horizontal(|ui| {
        ui.heading("Fotobuch");
        preview::ui::zoom_slider(ui, preview_ui);
        ui.label(format!("{} Seiten", state.book.total_pages()));
    });
    ui.label(
        "Bilder links per Drag & Drop auf eine Sektion ziehen · auf ein Bild klicken → Optionen",
    );
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            if state.book.sections.is_empty() {
                sections::ui::add_button(ui, state, events);
                ui.label("Noch keine Sektion vorhanden.");
            } else {
                for index in 0..state.book.sections.len() {
                    let section_id = state.book.sections[index].id.clone();
                    let frame = egui::Frame::group(ui.style());
                    let (inner, dropped) = ui.dnd_drop_zone::<PathBuf, _>(frame, |ui| {
                        sections::ui::section_header(ui, state, events, index);
                        preview::ui::section_pages(ui, state, preview_ui, &section_id)
                    });
                    if let Some(photo) = inner.inner {
                        *selected = Some(photo);
                    }
                    if let Some(path) = dropped {
                        events
                            .push_back(Event::PhotosAdd(section_id.clone(), vec![(*path).clone()]));
                    }
                    sections::ui::add_button(ui, state, events);
                }
            }
        });
    });
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1400.0, 900.0]),
        ..eframe::NativeOptions::default()
    };
    eframe::run_native(
        "fotobuch",
        options,
        Box::new(|_cc| Ok(Box::new(App::default()))),
    )
}
