//! Buchvorschau je Sektion in der Hauptfläche.
//!
//! `section_pages` rendert die Einzelblätter einer Sektion als kompakte,
//! seitenverhältnistreue weiße Blätter. Jedes platzierte Foto ist anklickbar
//! (`ui.interact`), damit die Composition Root die Bildoptionen öffnen kann.
//! Wie im Export wird der sichtbare Ausschnitt über `cover_crop_uv`
//! (SPEC-11/19) abgeleitet — **kein Strecken**, die Bilddaten bleiben
//! vollständig. Bewusst kein Buch-Rendering: keine Schriften im Layout, kein
//! Beschnitt, kein CMYK (PLAN.md Kapitel 4).
//!
//! `LayoutPlan` bleibt der einzige Vertrag (AGENTS.md §3.5): Vorschau und
//! `export_cewe` lesen dieselben `rect_mm`.

use std::collections::HashMap;

use eframe::egui::{self, Color32, Pos2, Rect as EguiRect, Stroke, Ui, Vec2};

use crate::kernel::{
    events::{Event, ThumbData},
    layout::{cover_crop_uv, LayoutPlan, PageLayout, Rect},
    model::{PhotoId, SectionId, Settings},
    state::AppState,
};

/// UI-Zustand des `preview`-Slices (eigener Texture-Cache, kein Slice-Import).
pub struct UiState {
    textures: HashMap<PhotoId, egui::TextureHandle>,
    pending: Vec<(PhotoId, ThumbData)>,
    zoom: f32,
}

impl std::fmt::Debug for UiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiState")
            .field("pending", &self.pending.len())
            .field("textures", &self.textures.len())
            .field("zoom", &self.zoom)
            .finish_non_exhaustive()
    }
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            textures: HashMap::new(),
            pending: Vec::new(),
            zoom: 1.0,
        }
    }
}

impl UiState {
    /// Nimmt ein fertiges Thumbnail entgegen (vom Event-Bus).
    pub fn receive(&mut self, id: PhotoId, data: ThumbData) {
        self.pending.push((id, data));
    }

    /// Anzahl noch nicht in Texturen umgewandelter Thumbnails.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    fn ingest(&mut self, ctx: &egui::Context) {
        for (id, data) in self.pending.drain(..) {
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [data.width as usize, data.height as usize],
                &data.rgba,
            );
            let texture = ctx.load_texture(
                format!("preview-{}", id.as_str()),
                image,
                egui::TextureOptions::LINEAR,
            );
            self.textures.insert(id, texture);
        }
    }
}

/// Verarbeitet `preview`-Events.
pub fn handle(event: &Event, ui: &mut UiState) -> bool {
    if let Event::ThumbnailReady(id, data) = event {
        ui.receive(id.clone(), data.clone());
        return true;
    }
    false
}

/// Zoom-Regler für die Buchvorschau (in der Kopfzeile der Hauptfläche).
pub fn zoom_slider(ui: &mut Ui, ui_state: &mut UiState) {
    ui.add(egui::Slider::new(&mut ui_state.zoom, 0.4..=2.0).text("Zoom ×"));
}

/// Paart die Einzelblätter für die Vorschau nach SPEC-08.
///
/// Rückgabe: 0-basierte Indizes in `LayoutPlan.pages` pro Spread, `(links,
/// rechts)`. `None` = leere Innenseite des Umschlags bzw. leere letzte
/// Innenseite. Seite 1 (Index 0) ist eine einzelne **rechte** Seite, danach
/// folgen `(2,3), (4,5), …`. Diese Referenz-Paarung wird von den Vorschau-
/// Tests gegen `gutter_mm` an der Falz geprüft; die sektionsweise Darstellung
/// (`section_pages`) ordnet die Blätter stattdessen pro Sektion an.
#[must_use]
pub fn spread_indices(page_count: usize) -> Vec<(Option<usize>, Option<usize>)> {
    let mut spreads = Vec::new();
    if page_count == 0 {
        return spreads;
    }
    spreads.push((None, Some(0)));
    let mut index = 1;
    while index < page_count {
        let right = (index + 1 < page_count).then_some(index + 1);
        spreads.push((Some(index), right));
        index += 2;
    }
    spreads
}

/// Rendert die Seiten einer Sektion als kompakte Buchvorschau.
///
/// Ein Klick auf ein platziertes Bild liefert `(SectionId, PhotoId)` für die
/// Bildoptionen. Ist noch kein `LayoutPlan` vorhanden, werden `section.pages`
/// leere Platzhalter gezeigt (eine neue Sektion hat standardmäßig eine Seite).
#[must_use]
pub fn section_pages(
    ui: &mut Ui,
    state: &AppState,
    ui_state: &mut UiState,
    section_id: &SectionId,
) -> Option<(SectionId, PhotoId)> {
    ui_state.ingest(ui.ctx());

    let settings = &state.book.settings;
    let base = 190.0_f32 * ui_state.zoom;
    let aspect = (settings.page_width_mm / settings.page_height_mm).max(0.2);
    let page_size = Vec2::new(base * as_f32(aspect), base);
    let cell_size = page_size + Vec2::new(0.0, 18.0);

    let plan_pages: Vec<&PageLayout> = state
        .layout
        .as_ref()
        .map(|plan| {
            plan.pages
                .iter()
                .filter(|page| &page.section_id == section_id)
                .collect()
        })
        .unwrap_or_default();
    let fallback = state
        .book
        .section(section_id)
        .map_or(1, |section| usize::from(section.pages).max(1));
    let count = if plan_pages.is_empty() {
        fallback
    } else {
        plan_pages.len()
    };

    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(12.0);
        for index in 0..count {
            let page_index = u16::try_from(index + 1).unwrap_or(u16::MAX);
            let page = plan_pages.get(index).copied();
            let (cell, _) = ui.allocate_exact_size(cell_size, egui::Sense::hover());
            let slot = EguiRect::from_min_size(cell.min, page_size);
            draw_page(ui.painter(), settings, page, slot, &ui_state.textures);
            ui.painter().text(
                slot.min + Vec2::new(0.0, page_size.y + 2.0),
                egui::Align2::LEFT_TOP,
                format!("Seite {}", index + 1),
                egui::FontId::proportional(11.0),
                Color32::from_gray(160),
            );
            if let Some(page) = page {
                for (area_index, area) in page.areas.iter().enumerate() {
                    let rect = area_rect(settings, area.rect_mm, slot);
                    let response = ui.interact(
                        rect,
                        egui::Id::new(("area", section_id.as_str(), page_index, area_index)),
                        egui::Sense::click(),
                    );
                    if response.hovered() {
                        ui.painter().rect_stroke(
                            rect,
                            0.0,
                            Stroke::new(2.0, Color32::from_rgb(80, 180, 255)),
                            egui::StrokeKind::Middle,
                        );
                    }
                    if response.clicked() {
                        clicked = Some((section_id.clone(), area.photo_id.clone()));
                    }
                }
            }
        }
    });
    clicked
}

/// Zeichnet ein weißes Blatt mit den (nicht gestreckten) Bildrahmen.
fn draw_page(
    painter: &egui::Painter,
    settings: &Settings,
    page: Option<&PageLayout>,
    slot: EguiRect,
    textures: &HashMap<PhotoId, egui::TextureHandle>,
) {
    painter.rect_filled(slot, 0.0, Color32::WHITE);
    painter.rect_stroke(
        slot,
        0.0,
        Stroke::new(1.0, Color32::from_gray(120)),
        egui::StrokeKind::Middle,
    );

    let Some(page) = page else {
        empty_hint(painter, slot);
        return;
    };
    if page.areas.is_empty() {
        empty_hint(painter, slot);
        return;
    }

    for area in &page.areas {
        let rect = area_rect(settings, area.rect_mm, slot);
        if let Some(texture) = textures.get(&area.photo_id) {
            // Kein Strecken: derselbe zentrierte `<cutout>`-Viewport wie im
            // Export (SPEC-11), abgeleitet aus Rahmen + Textur-Seitenverhältnis.
            let uv = cover_crop_uv(area.rect_mm, texture_aspect(texture));
            let uv_rect = EguiRect::from_min_max(
                Pos2::new(as_f32(uv.x), as_f32(uv.y)),
                Pos2::new(as_f32(uv.right()), as_f32(uv.bottom())),
            );
            painter.image(texture.id(), rect, uv_rect, Color32::WHITE);
        } else {
            painter.rect_filled(rect, 0.0, Color32::from_gray(205));
        }
    }
}

fn empty_hint(painter: &egui::Painter, slot: EguiRect) {
    painter.text(
        slot.center(),
        egui::Align2::CENTER_CENTER,
        "leere Seite",
        egui::FontId::proportional(11.0),
        Color32::from_gray(180),
    );
}

/// Rahmenrechteck (mm) → Bildschirmrechteck (px) innerhalb eines Blatts.
fn area_rect(settings: &Settings, rect_mm: Rect, slot: EguiRect) -> EguiRect {
    let sx = f64::from(slot.width()) / settings.page_width_mm.max(1.0);
    let sy = f64::from(slot.height()) / settings.page_height_mm.max(1.0);
    EguiRect::from_min_size(
        slot.min + Vec2::new(as_f32(rect_mm.x * sx), as_f32(rect_mm.y * sy)),
        Vec2::new(as_f32(rect_mm.w * sx), as_f32(rect_mm.h * sy)),
    )
}

/// Kontrollierte mm (`f64`) → px (`f32`)-Umrechnung nur für die Darstellung.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
const fn as_f32(value: f64) -> f32 {
    value as f32
}

/// Seitenverhältnis der (bereits dekodierten) Textur. Kontrollierte
/// `usize → f64`-Umrechnung; die Textur ist mindestens 1 px groß.
#[allow(clippy::cast_precision_loss)]
fn texture_aspect(texture: &egui::TextureHandle) -> f64 {
    let [width, height] = texture.size();
    let (width, height) = (width.max(1), height.max(1));
    (width as f64) / (height as f64)
}

/// Referenz auf den Plan — für die Composition Root (kein Slice-Import nötig).
#[must_use]
pub fn page_count(plan: &LayoutPlan) -> usize {
    plan.pages.len()
}
