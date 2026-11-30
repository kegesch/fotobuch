//! Composition Root: eframe-App, Slice-Registry und Event-Bus (`VecDeque`).
//!
//! Alle Fachlogik liegt in `fotobuch::slices`; dieses Modul verdrahtet nur.

use std::collections::VecDeque;

use eframe::egui;
use fotobuch::{
    kernel::{events::Event, state::AppState},
    slices::{export_cewe, layout, photos, preview, project, sections, settings, weights},
};

/// Die App: gemeinsamer State, Event-Queue und UI-Zustände der zustandsbehafteten Slices.
#[derive(Default)]
struct App {
    state: AppState,
    events: VecDeque<Event>,
    project_ui: project::ui::UiState,
    photos_ui: photos::ui::UiState,
    preview_ui: preview::ui::UiState,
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

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            project::ui::ui(ui, &self.state, &mut self.events, &self.project_ui);
            let color = if self.state.status_is_error {
                egui::Color32::from_rgb(230, 90, 90)
            } else {
                egui::Color32::from_gray(190)
            };
            ui.colored_label(color, &self.state.status);
        });

        egui::SidePanel::left("links")
            .default_width(330.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    sections::ui::ui(ui, &mut self.state, &mut self.events);
                    ui.separator();
                    photos::ui::ui(ui, &mut self.state, &mut self.events, &mut self.photos_ui);
                    ui.separator();
                    weights::ui::ui(ui, &mut self.state, &mut self.events);
                    ui.separator();
                    settings::ui::ui(ui, &mut self.state, &mut self.events);
                    ui.separator();
                    export_cewe::ui::ui(ui, &self.state, &mut self.events);
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            preview::ui::ui(ui, &self.state, &mut self.preview_ui);
        });
    }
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
