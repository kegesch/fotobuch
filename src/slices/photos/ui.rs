//! UI des `photos`-Slices: **nur** die Bilder-Ablage links.
//!
//! Ein Ordner wird geöffnet, alle Bilddateien erscheinen als Vorschau-Raster.
//! Jede Kachel ist eine Drag-Quelle (`PathBuf`-Payload) für die Sektionen in
//! der Hauptfläche; `Shift + Klick` fügt ein Bild direkt ganz hinten in die
//! letzte Sektion ein. Bereits zugeordnete Bilder tragen ein „benutzt"-Abzeichen.
//! Absichtlich **keine** Sektions-, Gewichts-, Settings- oder Export-Widgets hier
//! (AGENTS.md §3, Nutzervorgabe „links nichts anderes").
//!
//! Das Raster wird in **explizite Zeilen** zerlegt statt `horizontal_wrapped`:
//! ein `SidePanel` misst seinen Inhalt in einem Sizing-Pass mit praktisch
//! unbegrenzter Breite, wodurch ein Wrapping-Layout alles in eine Zeile legt und
//! das Panel auf die ganze Fensterbreite wachsen lässt. Die Spaltenzahl wird
//! deshalb aus der verfügbaren Breite und der per Regler gewählten Kachelgröße
//! berechnet (+ Panel-Breitenbegrenzung in `main.rs`). Nach 1,5 Sekunden über
//! einem fertig geladenen Bild erscheint eine größere, schwebende Vorschau.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    time::Duration,
};

use eframe::egui::{self, Color32, Id, Pos2, Rect, Ui, Vec2};

use crate::kernel::{
    events::{Event, ThumbData},
    model::{ImmichRef, PhotoId},
    state::AppState,
};

use super::thumbcache::ThumbLoader;

/// Standard-Kantenlänge einer Vorschau-Kachel in px.
const DEFAULT_CELL: f32 = 96.0;
/// Kleinste und größte einstellbare Kachelgröße in px.
const MIN_CELL: f32 = 64.0;
const MAX_CELL: f32 = 192.0;
/// Abstand zwischen Kacheln in px.
const SPACING: f32 = 8.0;
/// Obergrenze der Spalten (Schutz gegen unbegrenzte Breite im Sizing-Pass).
const MAX_COLUMNS: f32 = 8.0;
/// Verweildauer, bevor die große Bildvorschau erscheint.
const HOVER_DELAY_SECONDS: f64 = 1.5;
/// Maximale Kantenlänge der schwebenden Vorschau in px.
const MAX_PREVIEW_EDGE: f32 = 420.0;
/// Innenabstand des Bildes in einer Kachel.
const IMAGE_PADDING: f32 = 4.0;
/// Obergrenze neu hochgeladener Texturen pro Frame (siehe Preview-Slice).
const TEXTURES_PER_FRAME: usize = 16;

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

/// Laufender Hover-Zustand für die verzögerte Großvorschau.
#[derive(Debug)]
struct HoverPreview {
    id: PhotoId,
    started_at: f64,
}

/// UI-Zustand des `photos`-Slices (gehört zum Slice, nicht zum Kernel).
pub struct UiState {
    pub loader: ThumbLoader,
    pub incoming: Vec<(PhotoId, PathBuf, ThumbData)>,
    /// Nach Quellpfad abgelegt, nicht nach Foto-ID: dieselbe ID kann in Ablage
    /// und Buch (oder nach Projektwechsel) auf verschiedene Bilder zeigen.
    pub textures: HashMap<PathBuf, egui::TextureHandle>,
    pub library: Vec<LibraryEntry>,
    /// Pfad in der Ablage → persistente Immich-Referenz der zuletzt geöffneten
    /// Immich-Quelle. Bleibt auch nach dem Materialisieren erhalten, damit
    /// neue `Photo`s ihre Herkunft ins `*.foto.json` schreiben können.
    pub immich_sources: HashMap<PathBuf, ImmichRef>,
    /// Kachelgröße in px; bleibt bewusst transient und wird nicht persistiert.
    pub cell_size: f32,
    hover: Option<HoverPreview>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            loader: ThumbLoader::default(),
            incoming: Vec::new(),
            textures: HashMap::new(),
            library: Vec::new(),
            immich_sources: HashMap::new(),
            cell_size: DEFAULT_CELL,
            hover: None,
        }
    }
}

impl std::fmt::Debug for UiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiState")
            .field("incoming", &self.incoming.len())
            .field("textures", &self.textures.len())
            .field("library", &self.library.len())
            .field("cell_size", &self.cell_size)
            .field("hover", &self.hover)
            .finish_non_exhaustive()
    }
}

impl UiState {
    /// Wandelt neu eingetroffene Thumbnails in egui-Texturen um. Pro Frame
    /// wird nur ein begrenztes Kontingent hochgeladen, damit viele gleichzeitig
    /// fertige Thumbnails die Oberfläche nicht in einem Frame blockieren.
    pub fn ingest_textures(&mut self, ctx: &egui::Context) {
        let incoming = std::mem::take(&mut self.incoming);
        let library: HashSet<&Path> = self
            .library
            .iter()
            .map(|entry| entry.path.as_path())
            .collect();
        let mut rest = Vec::new();
        let mut budget = TEXTURES_PER_FRAME;
        for (id, path, data) in incoming {
            if !library.contains(path.as_path()) {
                continue;
            }
            if budget == 0 {
                rest.push((id, path, data));
                continue;
            }
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [data.width as usize, data.height as usize],
                &data.rgba,
            );
            let handle = ctx.load_texture(
                format!("thumb-{}", id.as_str()),
                image,
                egui::TextureOptions::LINEAR,
            );
            self.textures.insert(path, handle);
            budget -= 1;
        }
        if !rest.is_empty() {
            ctx.request_repaint();
        }
        self.incoming = rest;
    }

    /// Textur für ein Bild, falls das Thumbnail schon fertig ist.
    #[must_use]
    pub fn texture(&self, path: &Path) -> Option<&egui::TextureHandle> {
        self.textures.get(path)
    }

    /// Leert UI-Texturen und ausstehende Thumbnails nach einem
    /// Projektwechsel/-Undo; der Loader liefert sie danach frisch aus dem
    /// Decode-Cache erneut aus.
    pub fn reset_thumb_cache(&mut self) {
        self.incoming.clear();
        self.textures.clear();
        self.hover = None;
        self.loader.reset_deliveries();
    }

    /// Merkt sich den Beginn eines Hovers. Ein anderer Foto-ID startet die
    /// Wartezeit neu; true bedeutet, dass die Großvorschau fällig ist.
    fn hover_ready(&mut self, id: &PhotoId, now: f64) -> bool {
        if self.hover.as_ref().is_none_or(|hover| hover.id != *id) {
            self.hover = Some(HoverPreview {
                id: id.clone(),
                started_at: now,
            });
        }
        self.hover
            .as_ref()
            .is_some_and(|hover| now - hover.started_at >= HOVER_DELAY_SECONDS)
    }

    /// Beendet den Hover, sobald der Zeiger kein (fertig geladenes) Bild mehr
    /// berührt. Dadurch schließt sich auch die schwebende Vorschau.
    fn clear_hover(&mut self) {
        self.hover = None;
    }
}

/// Linke Seite: Bilder-Ablage mit Vorschau-Raster.
pub fn ui(ui: &mut Ui, state: &AppState, events: &mut VecDeque<Event>, ui_state: &mut UiState) {
    super::use_case::sync_used(ui_state, state);
    super::use_case::request_thumbnails(state, ui_state);
    ui_state.ingest_textures(ui.ctx());

    let quick_insert_mode =
        ui.input(|input| input.modifiers.shift) && !egui::DragAndDrop::has_any_payload(ui.ctx());

    ui.heading("Bilder");
    ui.horizontal(|ui| {
        ui.label("Zoom");
        ui.add(egui::Slider::new(&mut ui_state.cell_size, MIN_CELL..=MAX_CELL).show_value(false));
        let percent = (ui_state.cell_size / DEFAULT_CELL * 100.0).round();
        ui.label(format!("{percent:.0} %"));
    });
    ui.small("Große Vorschau: 1,5 s über einem Bild verweilen.");
    let quick_insert_hint = if quick_insert_mode {
        state.book.sections.last().map_or_else(
            || {
                egui::RichText::new("Shift + Klick: noch keine Sektion vorhanden")
                    .small()
                    .color(Color32::from_rgb(230, 130, 90))
            },
            |last| {
                egui::RichText::new(format!(
                    "Shift + Klick aktiv → ans Ende von „{}“",
                    last.name
                ))
                .small()
                .color(Color32::from_rgb(110, 190, 255))
            },
        )
    } else {
        egui::RichText::new("Shift + Klick: Bild hinten in die letzte Sektion einfügen.").small()
    };
    ui.add(egui::Label::new(quick_insert_hint).truncate());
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
        ui_state.clear_hover();
        ui.label("Noch kein Ordner geöffnet.");
        ui.label(
            "„Ordner öffnen…“, dann Bilder per Drag & Drop oder Shift + Klick auf eine Sektion einfügen.",
        );
        return;
    }

    let used: HashSet<&Path> = state
        .book
        .sections
        .iter()
        .flat_map(|section| section.photos.iter().map(|photo| photo.path.as_path()))
        .collect();

    let mut hovered = None;
    let cell_size = ui_state.cell_size;
    let columns = columns_for(ui.available_width(), cell_size).max(1);
    let rows = ui_state.library.len().div_ceil(columns);
    let pointer_down = ui.input(|input| input.pointer.any_down());
    // Nur sichtbare Zeilen zeichnen und interagieren (`show_rows`); vorher
    // wurden bei jedem Scroll-Frame alle Kacheln und Bilder aller Seiten
    // aufgebaut, was bei großen Ordnern zunehmend ruckelte.
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = SPACING;
        egui::ScrollArea::vertical().show_rows(ui, cell_size, rows, |ui, row_range| {
            ui.spacing_mut().item_spacing.x = SPACING;
            ui.spacing_mut().item_spacing.y = SPACING;
            for row_index in row_range {
                let start = row_index * columns;
                let end = (start + columns).min(ui_state.library.len());
                ui.horizontal(|ui| {
                    for entry in &ui_state.library[start..end] {
                        let is_used = used.contains(entry.path.as_path());
                        let path = entry.path.clone();
                        let texture = ui_state.textures.get(&entry.path);
                        let drag_id = Id::new(("library", entry.id.as_str()));
                        let response = if quick_insert_mode {
                            let rect = draw_cell(ui, &path, texture, is_used, cell_size);
                            let response = ui
                                .interact(rect, drag_id, egui::Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if response.hovered() {
                                ui.painter().rect_stroke(
                                    rect,
                                    4.0,
                                    egui::Stroke::new(2.0_f32, Color32::from_rgb(90, 175, 255)),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            if response.clicked() {
                                super::use_case::quick_insert_into_last_section(
                                    state, events, path,
                                );
                            }
                            response
                        } else {
                            let response = ui
                                .dnd_drag_source(drag_id, path.clone(), |ui| {
                                    draw_cell(ui, &path, texture, is_used, cell_size);
                                })
                                .response;
                            // Klick-Sense dauerhaft am selben `drag_id` anmelden, damit ein
                            // Shift + Klick bereits im allerersten Frame nach dem Drücken
                            // von Shift funktioniert (egui nutzt für Hit-Tests die
                            // WidgetRects des vorherigen Frames).
                            if ui.ctx().is_being_dragged(drag_id) {
                                response
                            } else {
                                ui.interact(response.rect, drag_id, egui::Sense::click()) | response
                            }
                        };
                        // Die äußere Response deckt den künstlichen Drag-Sense über
                        // der Kachel ab; die innere Response verliert daran den Hover.
                        if response.hovered() && !pointer_down {
                            hovered = Some((entry.clone(), response));
                        }
                    }
                });
            }
        });
    });

    update_hover_preview(ui, ui_state, hovered);
}

/// Spaltenzahl aus der verfügbaren Breite und Kachelgröße. Werte sind klein,
/// positiv und auf `MAX_COLUMNS` begrenzt — daher die gezielte, begründete
/// f32→usize-Umrechnung.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn columns_for(width: f32, cell_size: f32) -> usize {
    (((width + SPACING) / (cell_size + SPACING))
        .floor()
        .clamp(1.0, MAX_COLUMNS)) as usize
}

/// Zeichnet eine Vorschau-Kachel: seitenverhältnistreu (kein Strecken) und mit
/// „benutzt"-Abzeichen. Solange das Thumbnail noch dekodiert wird, erscheint
/// stattdessen der (gekürzte) Dateiname. Die verzögerte Großvorschau wird erst
/// außerhalb des Rasters gezeichnet, damit sie alle Kacheln überlagert.
fn draw_cell(
    ui: &mut Ui,
    path: &Path,
    texture: Option<&egui::TextureHandle>,
    used: bool,
    cell_size: f32,
) -> Rect {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(cell_size), egui::Sense::hover());

    let painter = ui.painter();
    let background = if used {
        Color32::from_rgb(38, 66, 48)
    } else {
        Color32::from_gray(45)
    };
    painter.rect_filled(rect, 4.0, background);

    if let Some(tex) = texture {
        let [width, height] = tex.size();
        let fitted = fit_within(
            Vec2::new(width as f32, height as f32),
            Vec2::splat(cell_size - 2.0 * IMAGE_PADDING),
        );
        let image_rect = Rect::from_center_size(rect.center(), fitted);
        painter.image(
            tex.id(),
            image_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        let name = file_label(path);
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
        let badge_width = (cell_size - 2.0 * IMAGE_PADDING).min(62.0);
        let badge = Rect::from_min_size(
            rect.min + Vec2::splat(IMAGE_PADDING),
            Vec2::new(badge_width, 16.0),
        );
        painter.rect_filled(badge, 3.0, Color32::from_rgb(60, 160, 90));
        painter.text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            "benutzt",
            egui::FontId::proportional(10.0),
            Color32::WHITE,
        );
    }
    rect
}

/// Aktualisiert die Hover-Verzögerung und zeigt die Großvorschau erst nach
/// 1,5 Sekunden über demselben, vollständig dekodierten Bild an.
fn update_hover_preview(
    ui: &Ui,
    ui_state: &mut UiState,
    hovered: Option<(LibraryEntry, egui::Response)>,
) {
    let Some((entry, response)) = hovered else {
        ui_state.clear_hover();
        return;
    };
    let Some(texture) = ui_state.texture(&entry.path).cloned() else {
        ui_state.clear_hover();
        return;
    };

    let now = ui.input(|input| input.time);
    if !ui_state.hover_ready(&entry.id, now) {
        let started_at = ui_state
            .hover
            .as_ref()
            .map_or(now, |hover| hover.started_at);
        let remaining = (HOVER_DELAY_SECONDS - (now - started_at)).max(0.0);
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(remaining));
        return;
    }

    egui::show_tooltip_for(
        ui.ctx(),
        response.layer_id,
        response.id,
        &response.rect,
        |ui| {
            let screen_edge = ui.ctx().screen_rect().size().min_elem();
            let max_edge = (screen_edge - 64.0).clamp(96.0, MAX_PREVIEW_EDGE);
            let [width, height] = texture.size();
            let fitted = fit_within(
                Vec2::new(width as f32, height as f32),
                Vec2::splat(max_edge),
            );
            ui.set_min_width(fitted.x);
            let (image_rect, _) = ui.allocate_exact_size(fitted, egui::Sense::hover());
            ui.painter().image(
                texture.id(),
                image_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            ui.add_space(4.0);
            ui.label(file_label(&entry.path));
        },
    );
}

/// Skaliert ein Rechteck seitenverhältnistreu in die angegebene Box.
fn fit_within(source: Vec2, max_size: Vec2) -> Vec2 {
    let source = Vec2::new(source.x.max(1.0), source.y.max(1.0));
    let max_size = Vec2::new(max_size.x.max(1.0), max_size.y.max(1.0));
    let scale = (max_size.x / source.x).min(max_size.y / source.y);
    source * scale
}

fn file_label(path: &Path) -> String {
    path.file_name().map_or_else(
        || "Bild".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_zoom_matches_the_previous_tile_size() {
        let state = UiState::default();
        assert!((state.cell_size - DEFAULT_CELL).abs() < f32::EPSILON);
    }

    #[test]
    fn column_count_follows_the_zoom_slider() {
        assert_eq!(columns_for(360.0, MIN_CELL), 5);
        assert_eq!(columns_for(360.0, DEFAULT_CELL), 3);
        assert_eq!(columns_for(360.0, MAX_CELL), 1);
        assert_eq!(columns_for(2_000.0, MIN_CELL), 8);
    }

    #[test]
    fn fitted_images_keep_their_aspect_ratio() {
        let landscape = fit_within(Vec2::new(400.0, 200.0), Vec2::splat(100.0));
        assert!((landscape.x - 100.0).abs() < f32::EPSILON);
        assert!((landscape.y - 50.0).abs() < f32::EPSILON);

        let portrait = fit_within(Vec2::new(200.0, 400.0), Vec2::splat(100.0));
        assert!((portrait.x - 50.0).abs() < f32::EPSILON);
        assert!((portrait.y - 100.0).abs() < f32::EPSILON);
    }

    #[test]
    fn hover_preview_waits_one_and_a_half_seconds_and_resets_for_another_photo() {
        let mut state = UiState::default();
        let first = PhotoId::from_literal("first");
        let second = PhotoId::from_literal("second");

        assert!(!state.hover_ready(&first, 10.0));
        assert!(!state.hover_ready(&first, 11.499));
        assert!(state.hover_ready(&first, 11.5));

        assert!(!state.hover_ready(&second, 11.5));
        assert!(!state.hover_ready(&second, 12.999));
        assert!(state.hover_ready(&second, 13.0));

        state.clear_hover();
        assert!(!state.hover_ready(&second, 13.0));
    }

    fn run_photos_frame(
        ctx: &egui::Context,
        input: egui::RawInput,
        state: &AppState,
        events: &mut VecDeque<Event>,
        ui_state: &mut UiState,
    ) {
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                super::ui(ui, state, events, ui_state);
            });
        });
    }

    fn click_at(
        ctx: &egui::Context,
        pos: Pos2,
        modifiers: egui::Modifiers,
        state: &AppState,
        events: &mut VecDeque<Event>,
        ui_state: &mut UiState,
    ) {
        let screen = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 600.0)));
        run_photos_frame(
            ctx,
            egui::RawInput {
                screen_rect: screen,
                modifiers,
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers,
                    },
                ],
                ..Default::default()
            },
            state,
            events,
            ui_state,
        );
        run_photos_frame(
            ctx,
            egui::RawInput {
                screen_rect: screen,
                modifiers,
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers,
                    },
                ],
                ..Default::default()
            },
            state,
            events,
            ui_state,
        );
    }

    #[test]
    fn shift_click_inserts_into_last_section_and_plain_click_does_not() {
        let mut state = AppState::default();
        state.book.sections.push(crate::kernel::model::Section::new(
            crate::kernel::model::SectionId::from_literal("s1"),
            "Erste".to_owned(),
        ));
        state.book.sections.push(crate::kernel::model::Section::new(
            crate::kernel::model::SectionId::from_literal("s2"),
            "Letzte".to_owned(),
        ));

        let path = PathBuf::from("C:/Bilder/neu.jpg");
        let mut ui_state = UiState::default();
        ui_state.library.push(LibraryEntry {
            id: PhotoId::from_literal("lib1"),
            path: path.clone(),
            captured_on: None,
            capture_date_loaded: true,
            in_source: true,
        });

        let ctx = egui::Context::default();
        let mut events = VecDeque::new();
        let screen = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 600.0)));

        // Erster Frame zum Messen der Kachel-Position.
        run_photos_frame(
            &ctx,
            egui::RawInput {
                screen_rect: screen,
                ..Default::default()
            },
            &state,
            &mut events,
            &mut ui_state,
        );
        let tile_rect = ctx
            .read_response(Id::new(("library", "lib1")))
            .expect("Kachel wurde gerendert")
            .rect;

        // Normaler Klick ohne Shift darf nichts einfügen.
        click_at(
            &ctx,
            tile_rect.center(),
            egui::Modifiers::NONE,
            &state,
            &mut events,
            &mut ui_state,
        );
        assert!(events.is_empty());

        // Shift + Klick fügt hinten in die letzte Sektion ein.
        click_at(
            &ctx,
            tile_rect.center(),
            egui::Modifiers::SHIFT,
            &state,
            &mut events,
            &mut ui_state,
        );
        assert_eq!(events.len(), 1);
        match events.pop_front() {
            Some(Event::PhotosAdd(section_id, paths)) => {
                assert_eq!(section_id.as_str(), "s2");
                assert_eq!(paths, vec![path]);
            }
            other => panic!("Unerwartetes Event: {other:?}"),
        }
    }

    #[test]
    fn shift_click_without_sections_emits_error() {
        let state = AppState::default();
        let mut ui_state = UiState::default();
        ui_state.library.push(LibraryEntry {
            id: PhotoId::from_literal("lib1"),
            path: PathBuf::from("C:/Bilder/neu.jpg"),
            captured_on: None,
            capture_date_loaded: true,
            in_source: true,
        });

        let ctx = egui::Context::default();
        let mut events = VecDeque::new();
        let screen = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 600.0)));
        run_photos_frame(
            &ctx,
            egui::RawInput {
                screen_rect: screen,
                ..Default::default()
            },
            &state,
            &mut events,
            &mut ui_state,
        );
        let tile_rect = ctx
            .read_response(Id::new(("library", "lib1")))
            .expect("Kachel wurde gerendert")
            .rect;

        click_at(
            &ctx,
            tile_rect.center(),
            egui::Modifiers::SHIFT,
            &state,
            &mut events,
            &mut ui_state,
        );
        assert!(matches!(events.pop_front(), Some(Event::Error(_))));
    }
}
