//! Preview-Canvas: Einzelblätter paarweise nebeneinander, weiße Blätter,
//! echte Seitenverhältnisse, Falzlinie, Seitennummern, Warn-Badges.
//!
//! Die Paarung folgt SPEC-08 (`docs/MCFX_SPEC.md`): Seite 1 liegt als einzelne
//! **rechte** Seite neben der leeren Innenseite vorn, danach folgen Spreads
//! `(2,3), (4,5), …`; eine verbleibende letzte gerade Seite steht allein links.
//! Nur so liegt `gutter_mm` (Innenrand zur Falz, AGENTS.md §4) an der Falz und
//! nicht an den Außenrändern. `layout` und `export_cewe` paaren genauso; die
//! Vorschau darf nicht abweichen, sonst wirken die Außenränder zu breit und die
//! Falz zu schmal.
//!
//! Bewusst **kein** Buch-Rendering: keine Schriften im Layout, kein Beschnitt,
//! kein CMYK (PLAN.md Kapitel 4).

use std::collections::HashMap;

use eframe::egui::{self, Color32, Pos2, Rect as EguiRect, Stroke, Ui, Vec2};

use crate::kernel::{
    events::{Event, ThumbData},
    layout::{cover_crop_uv, LayoutPlan, PageLayout},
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

/// Paart die Einzelblätter für die Vorschau nach SPEC-08.
///
/// Rückgabe: 0-basierte Indizes in `LayoutPlan.pages` pro Spread, `(links,
/// rechts)`. `None` = leere Innenseite des Umschlags bzw. leere letzte
/// Innenseite (SPEC-06/08) — bewusst als weißes Blatt gezeichnet, nicht als
/// dunkler Fehlerplatzhalter.
///
/// Seite 1 (Index 0) ist eine einzelne **rechte** Seite, danach folgen
/// `(2,3), (4,5), …`. Damit liegt der in `usable_rect` gesetzte `gutter_mm`
/// auf der Falzseite statt außen (AGENTS.md §4). `layout` und `export_cewe`
/// verwenden dieselbe Paarung; dies ist rein eine **Darstellungs**-Änderung,
/// der `LayoutPlan` und die Export-Koordinaten bleiben unangetastet.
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
    ui.label("Paarung nach SPEC-08: Seite 1 einzeln rechts, dann (2,3), (4,5), …");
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

        for (left_index, right_index) in spread_indices(plan.pages.len()) {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(spread_w, spread_h), egui::Sense::hover());
            let painter = ui.painter();
            let origin = rect.min;
            let left = EguiRect::from_min_size(origin, Vec2::new(page_w, base));
            let right = EguiRect::from_min_size(
                origin + Vec2::new(page_w + gap, 0.0),
                Vec2::new(page_w, base),
            );

            for (slot, index) in [(left, left_index), (right, right_index)] {
                // `page_index` ist sektionslokal; die Spread-Paarung ist global.
                // Die Beschriftung folgt deshalb dem globalen Blattindex, damit
                // z. B. Spread (2,3) auch „Seite 2 | Seite 3" zeigt.
                let placed =
                    index.and_then(|index| plan.pages.get(index).map(|page| (index + 1, page)));
                if let Some((page_number, page)) = placed {
                    draw_page(painter, &state.book, page, slot, &ui_state.textures);
                    let text = format!(
                        "{} · Seite {}",
                        section_name(&state.book, page),
                        page_number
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
                    draw_empty_inner_page(painter, slot);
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
            // Kein Strecken: derselbe zentrierte `<cutout>`-Viewport wie im
            // Export (SPEC-11), abgeleitet aus Rahmen + Textur-Seitenverhältnis.
            let uv = cover_crop_uv(area.rect_mm, texture_aspect(texture));
            let uv_rect = EguiRect::from_min_max(
                Pos2::new(as_f32(uv.x), as_f32(uv.y)),
                Pos2::new(as_f32(uv.right()), as_f32(uv.bottom())),
            );
            painter.image(texture.id(), rect, uv_rect, Color32::WHITE);
        } else {
            painter.rect_filled(rect, 0.0, Color32::from_gray(200));
        }
    }
}

/// Leere Innenseite des Umschlags bzw. letzte leere Innenseite (SPEC-06/08):
/// weißes Blatt mit dezentem Rand, kein dunkler Fehlerplatzhalter.
fn draw_empty_inner_page(painter: &egui::Painter, slot: EguiRect) {
    painter.rect_filled(slot, 0.0, Color32::from_gray(248));
    painter.rect_stroke(
        slot,
        0.0,
        Stroke::new(1.0_f32, Color32::from_gray(200)),
        egui::StrokeKind::Middle,
    );
    painter.text(
        slot.center(),
        egui::Align2::CENTER_CENTER,
        "leere Innenseite",
        egui::FontId::proportional(12.0),
        Color32::from_gray(170),
    );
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
