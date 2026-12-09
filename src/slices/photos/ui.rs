//! UI des `photos`-Slices: **nur** die Bilder-Ablage links.
//!
//! Ein Ordner wird geöffnet, alle Bilddateien erscheinen als Vorschau-Raster.
//! Jede Kachel ist eine Drag-Quelle (`PathBuf`-Payload) für die Sektionen in
//! der Hauptfläche; bereits zugeordnete Bilder tragen ein „benutzt"-Abzeichen.
//! Absichtlich **keine** Sektions-, Gewichts-, Settings- oder Export-Widgets hier
//! (AGENTS.md §3, Nutzervorgabe „links nichts anderes").
//!
//! Das Raster wird in **explizite Zeilen** zerlegt statt `horizontal_wrapped`:
//! ein `SidePanel` misst seinen Inhalt in einem Sizing-Pass mit praktisch
//! unbegrenzter Breite, wodurch ein Wrapping-Layout alles in eine Zeile legt und
//! das Panel auf die ganze Fensterbreite wachsen lässt. Feste Spaltenzahl aus
//! der verfügbaren Breite (+ Panel-Breitenbegrenzung in `main.rs`) verhindert das.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
};

use eframe::egui::{self, Color32, Id, Pos2, Rect, Ui, Vec2};

use crate::kernel::{
    events::{Event, ThumbData},
    model::PhotoId,
    state::AppState,
};

use super::thumbcache::ThumbLoader;

/// Kantenlänge einer Vorschau-Kachel in px.
const CELL: f32 = 96.0;
/// Abstand zwischen Kacheln in px.
const SPACING: f32 = 8.0;
/// Obergrenze der Spalten (Schutz gegen unbegrenzte Breite im Sizing-Pass).
const MAX_COLUMNS: f32 = 8.0;

/// Ein Bild in der Ablage. `id` ist stabil für den Thumbnail-Cache; `path` ist
/// zugleich die Drop-Nutzlast und der Schlüssel für die „benutzt"-Markierung.
#[derive(Clone, Debug)]
pub struct LibraryEntry {
    pub id: PhotoId,
    pub path: PathBuf,
    /// Aufnahmetag (`YYYY-MM-DD`) aus EXIF oder Immich-Metadaten.
    pub captured_on: Option<String>,
    /// true ⇒ das EXIF-Datum wurde schon gelesen (oder die Quelle hat keines).
    /// Verhindert, dass jeder Frame alle Originaldateien erneut liest.
    pub capture_date_loaded: bool,
    /// true ⇒ kommt aus der zuletzt geöffneten Quelle. Bereits im Buch benutzte
    /// Bilder aus anderen Quellen werden nur zusätzlich angezeigt.
    pub in_source: bool,
}

/// UI-Zustand des `photos`-Slices (gehört zum Slice, nicht zum Kernel).
#[derive(Default)]
pub struct UiState {
    pub loader: ThumbLoader,
    pub incoming: Vec<(PhotoId, ThumbData)>,
    pub textures: HashMap<PhotoId, egui::TextureHandle>,
    pub library: Vec<LibraryEntry>,
}

impl std::fmt::Debug for UiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiState")
            .field("incoming", &self.incoming.len())
            .field("textures", &self.textures.len())
            .field("library", &self.library.len())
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

/// Linke Seite: Bilder-Ablage mit Vorschau-Raster.
pub fn ui(ui: &mut Ui, state: &AppState, events: &mut VecDeque<Event>, ui_state: &mut UiState) {
    super::use_case::sync_used(ui_state, state);
    super::use_case::request_thumbnails(state, ui_state);
    ui_state.ingest_textures(ui.ctx());

    ui.heading("Bilder");
    if ui.button("Ordner öffnen…").clicked() {
        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
            match super::use_case::open_folder(ui_state, state, &folder) {
                Ok(count) => events.push_back(Event::Notify(format!(
                    "{count} Bilder aus {} geladen",
                    folder.display()
                ))),
                Err(message) => events.push_back(Event::Error(message)),
            }
        }
    }
    ui.label(format!(
        "{} Bilder · „benutzt“ = einer Sektion zugeordnet",
        ui_state.library.len()
    ));
    ui.separator();

    if ui_state.library.is_empty() {
        ui.label("Noch kein Ordner geöffnet.");
        ui.label("„Ordner öffnen…“, dann Bilder per Drag & Drop auf eine Sektion ziehen.");
        return;
    }

    let used: HashSet<PathBuf> = state
        .book
        .sections
        .iter()
        .flat_map(|section| section.photos.iter().map(|photo| photo.path.clone()))
        .collect();

    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = SPACING;
        let columns = columns_for(ui.available_width());
        for row in ui_state.library.chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SPACING;
                for entry in row {
                    let is_used = used.contains(&entry.path);
                    let path = entry.path.clone();
                    let id = entry.id.clone();
                    let texture = ui_state.textures.get(&id).cloned();
                    ui.dnd_drag_source(Id::new(("library", id.as_str())), path.clone(), |ui| {
                        draw_cell(ui, &path, texture.as_ref(), is_used);
                    });
                }
            });
        }
    });
}

/// Spaltenzahl aus der verfügbaren Breite. Werte sind klein, positiv und auf
/// `MAX_COLUMNS` begrenzt — daher die gezielte, begründete f32→usize-Umrechnung.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn columns_for(width: f32) -> usize {
    (((width + SPACING) / (CELL + SPACING))
        .floor()
        .clamp(1.0, MAX_COLUMNS)) as usize
}

/// Zeichnet eine Vorschau-Kachel: seitenverhältnistreu (kein Strecken),
/// „benutzt"-Abzeichen und Dateiname als Hover-Text. Solange das Thumbnail
/// noch dekodiert wird, erscheint stattdessen der (gekürzte) Dateiname.
fn draw_cell(ui: &mut Ui, path: &Path, texture: Option<&egui::TextureHandle>, used: bool) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(CELL), egui::Sense::hover());
    response.on_hover_text(path.display().to_string());

    let painter = ui.painter();
    let background = if used {
        Color32::from_rgb(38, 66, 48)
    } else {
        Color32::from_gray(45)
    };
    painter.rect_filled(rect, 4.0, background);

    if let Some(tex) = texture {
        let [width, height] = tex.size();
        let aspect = width as f32 / (height.max(1) as f32);
        let inner = CELL - 8.0;
        let fitted = if aspect >= 1.0 {
            Vec2::new(inner, inner / aspect)
        } else {
            Vec2::new(inner * aspect, inner)
        };
        let image_rect = Rect::from_center_size(rect.center(), fitted);
        painter.image(
            tex.id(),
            image_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        let name = path
            .file_name()
            .map_or_else(|| "Bild".to_owned(), |n| n.to_string_lossy().into_owned());
        let short: String = name.chars().take(13).collect();
        painter.text(
            rect.center() - Vec2::new(0.0, 8.0),
            egui::Align2::CENTER_CENTER,
            "…",
            egui::FontId::proportional(16.0),
            Color32::from_gray(150),
        );
        painter.text(
            rect.center() + Vec2::new(0.0, 10.0),
            egui::Align2::CENTER_CENTER,
            short,
            egui::FontId::proportional(9.0),
            Color32::from_gray(135),
        );
    }

    if used {
        let badge = Rect::from_min_size(rect.min + Vec2::new(4.0, 4.0), Vec2::new(62.0, 16.0));
        painter.rect_filled(badge, 3.0, Color32::from_rgb(60, 160, 90));
        painter.text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            "benutzt",
            egui::FontId::proportional(10.0),
            Color32::WHITE,
        );
    }
}
