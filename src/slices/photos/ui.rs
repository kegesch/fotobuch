//! UI des `photos`-Slices: Dateiauswahl, Liste, Reorder, Thumbnails.

use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
};

use eframe::egui::{self, Ui};

use crate::kernel::{
    events::{Event, ThumbData},
    model::PhotoId,
    state::AppState,
};

use super::thumbcache::ThumbLoader;

/// UI-Zustand des `photos`-Slices (gehört zum Slice, nicht zum Kernel).
#[derive(Default)]
pub struct UiState {
    pub loader: ThumbLoader,
    pub incoming: Vec<(PhotoId, ThumbData)>,
    pub textures: HashMap<PhotoId, egui::TextureHandle>,
    pub selected_section: usize,
}

impl std::fmt::Debug for UiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiState")
            .field("incoming", &self.incoming.len())
            .field("textures", &self.textures.len())
            .field("selected_section", &self.selected_section)
            .finish_non_exhaustive()
    }
}

impl UiState {
    /// Wandelt neu eingetroffene Thumbnails in egui-Texturen um.
    pub fn ingest_textures(&mut self, ctx: &egui::Context) {
        for (id, data) in self.incoming.drain(..) {
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [data.width as usize, data.height as usize],
                &data.rgba,
            );
            let handle = ctx.load_texture(
                format!("thumb-{}", id.as_str()),
                image,
                egui::TextureOptions::LINEAR,
            );
            self.textures.insert(id, handle);
        }
    }

    /// Textur für ein Foto, falls das Thumbnail schon fertig ist.
    #[must_use]
    pub fn texture(&self, id: &PhotoId) -> Option<&egui::TextureHandle> {
        self.textures.get(id)
    }
}

/// Foto-Liste der ausgewählten Sektion.
pub fn ui(ui: &mut Ui, state: &mut AppState, events: &mut VecDeque<Event>, ui_state: &mut UiState) {
    super::use_case::request_thumbnails(state, ui_state);
    ui_state.ingest_textures(ui.ctx());
    ui.heading("Fotos");
    if state.book.sections.is_empty() {
        ui.label("Zuerst eine Sektion anlegen.");
        return;
    }

    ui_state.selected_section = ui_state.selected_section.min(state.book.sections.len() - 1);
    ui.horizontal(|ui| {
        ui.label("Sektion:");
        egui::ComboBox::from_id_salt("photo-section")
            .selected_text(&state.book.sections[ui_state.selected_section].name)
            .show_ui(ui, |ui| {
                for (index, section) in state.book.sections.iter().enumerate() {
                    ui.selectable_value(&mut ui_state.selected_section, index, &section.name);
                }
            });
        if ui.button("+ Fotos…").clicked() {
            if let Some(paths) = rfd::FileDialog::new()
                .add_filter(
                    "Bilder",
                    &["jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff"],
                )
                .pick_files()
            {
                let id = state.book.sections[ui_state.selected_section].id.clone();
                events.push_back(Event::PhotosAdd(id, paths));
            }
        }
    });

    let section_id = state.book.sections[ui_state.selected_section].id.clone();
    let photos = &state.book.sections[ui_state.selected_section].photos;
    let count = photos.len();
    for (index, photo) in photos.iter().enumerate() {
        let id = photo.id.clone();
        let path: PathBuf = photo.path.clone();
        let px = photo.px;
        let weight = photo.weight.label();
        ui.horizontal(|ui| {
            let size = egui::vec2(34.0, 34.0);
            if let Some(texture) = ui_state.texture(&id) {
                ui.image((texture.id(), size));
            } else {
                ui.allocate_space(size);
                ui.label("…");
            }
            ui.vertical(|ui| {
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                ui.label(name);
                ui.label(egui::RichText::new(format!("{}×{} px · {weight}", px.0, px.1)).small());
            });
            if ui.small_button("↑").clicked() && index > 0 {
                events.push_back(Event::PhotoMove {
                    section_id: section_id.clone(),
                    from: index,
                    to: index - 1,
                });
            }
            if ui.small_button("↓").clicked() && index + 1 < count {
                events.push_back(Event::PhotoMove {
                    section_id: section_id.clone(),
                    from: index,
                    to: index + 1,
                });
            }
            if ui.small_button("✕").clicked() {
                events.push_back(Event::PhotoRemove(section_id.clone(), id.clone()));
            }
        });
    }
    if count == 0 {
        ui.label("Noch keine Fotos in dieser Sektion.");
    }
}
