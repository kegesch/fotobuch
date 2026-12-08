//! Composition Root: eframe-App, Slice-Registry und Event-Bus (`VecDeque`).
//!
//! Layout der Oberfläche (Nutzervorgabe):
//! * **links** (`SidePanel`): die Bilder-Ablage (`photos`) und darüber die
//!   aufklappbare Immich-Quelle (`immich`) als zweite Bildquelle.
//! * **Mitte** (`CentralPanel`): kompakte Sektions-Editierleiste (Kopf,
//!   Drag&Drop-Ziel, „+ Sektion") und darunter die einheitliche, globale
//!   Doppelseiten-Vorschau (`board`); Klick auf ein Bild öffnet die Bildoptionen.
//! * **oben**: Projekt-Aktionen, Status, Tore zu Einstellungen/Export (als
//!   Fenster, damit links nichts anderes steht).
//!
//! Alle Fachlogik liegt in `fotobuch::slices`; dieses Modul verdrahtet nur.

use std::{collections::VecDeque, fmt::Write as _, path::PathBuf};

use eframe::egui;
use fotobuch::{
    kernel::{
        events::Event,
        model::{PhotoId, SectionId},
        state::AppState,
    },
    slices::{
        export_cewe, immich, layout, photos, preview, project, sections, settings, spans, weights,
    },
};

/// Die App: gemeinsamer State, Event-Queue und UI-Zustände der Slices.
#[derive(Default)]
struct App {
    state: AppState,
    events: VecDeque<Event>,
    project_ui: project::ui::UiState,
    photos_ui: photos::ui::UiState,
    immich_ui: immich::ui::UiState,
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
            spans::use_case::handle(&event, &mut self.state, &mut self.events);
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

        // Immich-Slice: der Slice liefert nur `Outcome`s, die Verdrahtung mit
        // der Bilder-Ablage bleibt bewusst hier in der Composition Root.
        for outcome in self.immich_ui.poll() {
            match outcome {
                immich::use_case::Outcome::Info(message) => {
                    self.events.push_back(Event::Notify(message));
                }
                immich::use_case::Outcome::Failure(message) => {
                    self.events.push_back(Event::Error(message));
                }
                immich::use_case::Outcome::AlbumReady {
                    dir,
                    album_name,
                    total,
                    unsupported,
                    failed,
                } => match photos::use_case::open_folder(&mut self.photos_ui, &self.state, &dir) {
                    Ok(loaded) => {
                        let mut hint = String::new();
                        if unsupported > 0 {
                            let _ = write!(
                                hint,
                                " ({unsupported} ohne Format-Unterstützung, z. B. HEIC/RAW)"
                            );
                        }
                        if failed > 0 {
                            let _ = write!(hint, " ({failed} Download-Fehler)");
                        }
                        self.events.push_back(Event::Notify(format!(
                            "{loaded} von {total} Bild-Assets aus Immich-Album „{album_name}“ geladen{hint}"
                        )));
                    }
                    Err(error) => self.events.push_back(Event::Error(error)),
                },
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
                immich::ui::ui(ui, &mut self.immich_ui);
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
                    ui.separator();
                    spans::ui::span_toggle(ui, &self.state, &mut self.events, &self.selected);
                });
            if !open {
                self.selected = None;
            }
        }

        // eframe geht ohne explizite Anforderung in den Wartezustand; ein
        // Hintergrundauftrag des Immich-Slices würde sonst sein Ergebnis nie
        // abholen (endloses Spinner). Solange ein Auftrag läuft: repainten.
        if self.immich_ui.is_busy() {
            ctx.request_repaint();
        }
    }
}

/// Hauptfläche: kompakte Sektions-Editierleiste + einheitliche, globale
/// Doppelseiten-Vorschau (M4). Jeder Sektions-Kopf ist eine `dnd_drop_zone`
/// für die `PathBuf`-Payload der linken Bilder-Ablage; ein Drop meldet
/// `PhotosAdd`. Ein Klick auf ein Bild (auch auf einen Streifen über der Falz)
/// wird als Auswahl nach oben gereicht (`selected`). Die Widgets kommen aus
/// den Slices — hier wird nur verdrahtet (VSA, AGENTS.md §3).
fn board(
    ui: &mut egui::Ui,
    state: &AppState,
    events: &mut VecDeque<Event>,
    preview_ui: &mut preview::ui::UiState,
    selected: &mut Option<(SectionId, PhotoId)>,
) {
    let page_sections = preview::ui::page_section_indices(&state.book);
    ui.horizontal(|ui| {
        ui.heading("Fotobuch");
        preview::ui::zoom_slider(ui, preview_ui);
        ui.label(format!(
            "{} Seiten · {} Doppelseiten",
            state.book.total_pages(),
            preview::ui::spread_count(page_sections.len())
        ));
    });
    ui.label(
        "Bilder links per Drag & Drop auf eine Sektion ziehen · auf ein Bild klicken → Optionen",
    );
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 12.0;

            // Kompakte Editier-Leiste: ein Drop-Ziel + Kopf pro Sektion.
            ui.label(egui::RichText::new("Sektionen").strong());
            if state.book.sections.is_empty() {
                sections::ui::add_button(ui, state, events);
                ui.label("Noch keine Sektion vorhanden.");
            } else {
                for index in 0..state.book.sections.len() {
                    let section_id = state.book.sections[index].id.clone();
                    let frame = egui::Frame::group(ui.style());
                    let (_, dropped) = ui.dnd_drop_zone::<PathBuf, _>(frame, |ui| {
                        sections::ui::section_header(ui, state, events, index);
                        ui.label(
                            egui::RichText::new(
                                "Bilder hier ablegen oder unten auf eine Doppelseite ziehen",
                            )
                            .weak()
                            .small(),
                        );
                    });
                    if let Some(path) = dropped {
                        events.push_back(Event::PhotosAdd(section_id, vec![(*path).clone()]));
                    }
                }
                sections::ui::add_button(ui, state, events);
            }

            ui.separator();
            ui.label(egui::RichText::new("Doppelseiten-Vorschau").strong());
            ui.label("Seite 1 beginnt rechts · die Falz liegt in der Seitenmitte");

            // Einheitliche, globale Spread-Galerie — auch über Sektionsgrenzen.
            // Jeder Spread ist zusätzlich ein Drop-Ziel (früher war die ganze
            // Sektionskarte das Ziel): landet das Bild auf der linken/rechten
            // Hälfte, geht es in die Sektion genau dieser Seite.
            let spreads = preview::ui::spread_indices(page_sections.len());
            let section_of = |page: Option<usize>| -> Option<SectionId> {
                page.and_then(|index| page_sections.get(index).copied())
                    .and_then(|section_index| state.book.sections.get(section_index))
                    .map(|section| section.id.clone())
            };
            for (spread_index, &(left, right)) in spreads.iter().enumerate() {
                let left_section = section_of(left);
                let right_section = section_of(right);
                let mut dropped_on_right = false;
                let (inner, dropped) = ui.dnd_drop_zone::<PathBuf, _>(egui::Frame::NONE, |ui| {
                    dropped_on_right = ui.input(|input| {
                        input
                            .pointer
                            .hover_pos()
                            .is_some_and(|position| position.x > ui.max_rect().center().x)
                    });
                    preview::ui::draw_spread(
                        ui,
                        state,
                        preview_ui,
                        spread_index,
                        left,
                        right,
                        &page_sections,
                    )
                });
                if let Some(click) = inner.inner {
                    *selected = Some(click);
                }
                if let Some(path) = dropped {
                    let target = if dropped_on_right {
                        right_section.clone().or_else(|| left_section.clone())
                    } else {
                        left_section.clone().or_else(|| right_section.clone())
                    };
                    if let Some(section_id) = target {
                        events.push_back(Event::PhotosAdd(section_id, vec![(*path).clone()]));
                    }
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
