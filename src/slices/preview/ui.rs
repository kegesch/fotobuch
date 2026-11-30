//! Preview-Canvas: Einzelblätter paarweise nebeneinander, weiße Blätter,
//! echte Seitenverhältnisse, Falzlinie, Seitennummern, Warn-Badges.
//!
//! Bewusst **kein** Buch-Rendering: keine Schriften im Layout, kein Beschnitt,
//! kein CMYK (PLAN.md Kapitel 4).

use std::collections::HashMap;

use eframe::egui::{self, Color32, Pos2, Rect as EguiRect, Stroke, Ui, Vec2};

use crate::kernel::{
    events::{Event, ThumbData},
    layout::{LayoutPlan, PageLayout},
    model::{Book, PhotoId},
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

/// Zeichnet den Canvas.
pub fn ui(ui: &mut Ui, state: &AppState, ui_state: &mut UiState) {
    ui_state.ingest(ui.ctx());
    ui.heading("Vorschau");
    ui.horizontal(|ui| {
        ui.label("Zoom");
        ui.add(egui::Slider::new(&mut ui_state.zoom, 0.4..=2.0).text("×"));
        ui.label(format!(
            "{} Einzelblätter",
            state.layout.as_ref().map_or(0, |p| p.pages.len())
        ));
    });
    ui.separator();

    let Some(plan) = &state.layout else {
        ui.label("Layout wird berechnet …");
        return;
    };

    egui::ScrollArea::both().show(ui, |ui| {
        let base = 300.0_f32 * ui_state.zoom;
        let aspect =
            (state.book.settings.page_width_mm / state.book.settings.page_height_mm).max(0.2);
        let page_w = base * as_f32(aspect);
        let gap = 16.0;
        let spread_w = page_w * 2.0 + gap;
        let spread_h = base + 34.0;

        for pair in plan.pages.chunks(2) {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(spread_w, spread_h), egui::Sense::hover());
            let painter = ui.painter();
            let origin = rect.min;
            let left = EguiRect::from_min_size(origin, Vec2::new(page_w, base));
            let right = EguiRect::from_min_size(
                origin + Vec2::new(page_w + gap, 0.0),
                Vec2::new(page_w, base),
            );

            for (slot, page) in [(left, pair.first()), (right, pair.get(1))] {
                if let Some(page) = page {
                    draw_page(painter, &state.book, page, slot, &ui_state.textures);
                    let text = format!(
                        "{} · Seite {}",
                        section_name(&state.book, page),
                        page.page_index
                    );
                    painter.text(
                        slot.min + Vec2::new(0.0, base + 4.0),
                        egui::Align2::LEFT_TOP,
                        text,
                        egui::FontId::proportional(13.0),
                        Color32::from_gray(180),
                    );
                    draw_warnings(painter, &state.book, page, slot);
                } else {
                    painter.rect_filled(slot, 0.0, Color32::from_gray(28));
                }
            }
            let fold_x = left.max.x + gap / 2.0;
            painter.line_segment(
                [
                    Pos2::new(fold_x, origin.y),
                    Pos2::new(fold_x, origin.y + base),
                ],
                Stroke::new(1.0_f32, Color32::from_gray(70)),
            );
        }
    });
}

fn section_name(book: &Book, page: &PageLayout) -> String {
    book.sections
        .iter()
        .find(|section| section.id == page.section_id)
        .map_or_else(|| "–".to_owned(), |section| section.name.clone())
}

fn draw_page(
    painter: &egui::Painter,
    book: &Book,
    page: &PageLayout,
    slot: EguiRect,
    textures: &HashMap<PhotoId, egui::TextureHandle>,
) {
    painter.rect_filled(slot, 0.0, Color32::WHITE);
    painter.rect_stroke(
        slot,
        0.0,
        Stroke::new(1.0_f32, Color32::from_gray(90)),
        egui::StrokeKind::Middle,
    );
    if page.empty {
        return;
    }
    let sx = f64::from(slot.width()) / book.settings.page_width_mm.max(1.0);
    let sy = f64::from(slot.height()) / book.settings.page_height_mm.max(1.0);
    for area in &page.areas {
        let rect = EguiRect::from_min_size(
            slot.min + Vec2::new(as_f32(area.rect_mm.x * sx), as_f32(area.rect_mm.y * sy)),
            Vec2::new(as_f32(area.rect_mm.w * sx), as_f32(area.rect_mm.h * sy)),
        );
        if let Some(texture) = textures.get(&area.photo_id) {
            painter.image(
                texture.id(),
                rect,
                EguiRect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            painter.rect_filled(rect, 0.0, Color32::from_gray(200));
        }
    }
}

fn draw_warnings(painter: &egui::Painter, book: &Book, page: &PageLayout, slot: EguiRect) {
    let mut warnings = Vec::new();
    if page.areas.len() > 6 {
        warnings.push(format!("{} Bilder auf 1 Seite", page.areas.len()));
    }
    for area in &page.areas {
        let photo = book
            .sections
            .iter()
            .flat_map(|section| &section.photos)
            .find(|photo| photo.id == area.photo_id);
        if let Some(photo) = photo {
            let printed_mm = area.rect_mm.w;
            if printed_mm > 1.0 {
                #[allow(clippy::cast_precision_loss)]
                let dpi = f64::from(photo.px.0) / (printed_mm / 25.4);
                if dpi < 150.0 {
                    warnings.push(format!("< 150 dpi bei {}", photo.weight.label()));
                }
            }
        }
    }
    if let Some(text) = warnings.first() {
        painter.rect_filled(
            EguiRect::from_min_size(slot.min + Vec2::new(4.0, 4.0), Vec2::new(120.0, 18.0)),
            2.0,
            Color32::from_rgba_unmultiplied(180, 120, 20, 210),
        );
        painter.text(
            slot.min + Vec2::new(8.0, 6.0),
            egui::Align2::LEFT_TOP,
            text.clone(),
            egui::FontId::proportional(11.0),
            Color32::WHITE,
        );
    }
}

/// Kontrollierte mm (`f64`) → px (`f32`)-Umrechnung nur für die Darstellung.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
const fn as_f32(value: f64) -> f32 {
    value as f32
}

/// Referenz auf den Plan — für die Composition Root (kein Slice-Import nötig).
#[must_use]
pub fn page_count(plan: &LayoutPlan) -> usize {
    plan.pages.len()
}
