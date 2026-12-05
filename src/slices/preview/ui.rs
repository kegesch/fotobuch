//! Buchvorschau als **einheitliche Folge von Doppelseiten** (M4).
//!
//! `LayoutPlan` bleibt der einzige Vertrag (AGENTS.md §3.5): Vorschau und
//! `export_cewe` lesen dieselben `rect_mm` bzw. `LayoutPlan.spans`. Die
//! Paarung (`spread_indices`, SPEC-08) liegt im Kernel und ist **global** —
//! ein Spread überschreitet also Sektionsgrenzen; Seite 1 steht allein
//! rechts. Wie im Export wird der sichtbare Ausschnitt über `cover_crop_uv`
//! abgeleitet — **kein Strecken**, Bilddaten bleiben vollständig.
//!
//! Bewusst kein Buch-Rendering: keine Schriften im Layout, kein Beschnitt,
//! kein CMYK (PLAN.md Kapitel 4).

use std::collections::HashMap;

use eframe::egui::{self, Color32, Pos2, Rect as EguiRect, Stroke, Ui, Vec2};

use crate::kernel::{
    events::{Event, ThumbData},
    layout::{cover_crop_uv, LayoutPlan, PageLayout, Rect, SpanPlacement},
    model::{Book, PhotoId, SectionId, Settings},
    state::AppState,
};

/// Gemeinsame Spread-Paarung (SPEC-08) — einzige Quelle der Wahrheit, hier
/// re-exportiert, damit die Composition Root sie ohne Slice-Import nutzt.
pub use crate::kernel::layout::spread_indices;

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

/// Globaler Seitenindex (0-basiert) -> Index in `Book.sections`.
/// Die Paarung ist **global**, damit Spreads Sektionsgrenzen überschreiten.
#[must_use]
pub fn page_section_indices(book: &Book) -> Vec<usize> {
    let mut result = Vec::new();
    for (index, section) in book.sections.iter().enumerate() {
        for _ in 0..section.pages {
            result.push(index);
        }
    }
    result
}

/// Anzahl der Doppelseiten für die Kopfzeile.
#[must_use]
pub fn spread_count(page_count: usize) -> usize {
    spread_indices(page_count).len()
}

/// Referenz auf den Plan — für die Composition Root (kein Slice-Import nötig).
#[must_use]
pub fn page_count(plan: &LayoutPlan) -> usize {
    plan.pages.len()
}

/// Zeichnet **eine** Doppelseite (zwei Blätter + Falz + optionaler Streifen).
///
/// `left`/`right` sind globale 0-basierte Seitenindizes aus `spread_indices`;
/// `None` = leere Innenseite des Umschlags (Seite 1) bzw. leere letzte Seite.
/// Ein Klick auf ein Bild (Area oder Streifen) liefert `(SectionId, PhotoId)`.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn draw_spread(
    ui: &mut Ui,
    state: &AppState,
    ui_state: &mut UiState,
    spread_index: usize,
    left: Option<usize>,
    right: Option<usize>,
    page_sections: &[usize],
) -> Option<(SectionId, PhotoId)> {
    ui_state.ingest(ui.ctx());

    let settings = &state.book.settings;
    let base = 190.0_f32 * ui_state.zoom;
    let aspect = (settings.page_width_mm / settings.page_height_mm).max(0.2);
    let page_size = Vec2::new(base * as_f32(aspect), base);
    let spread_w = 2.0 * page_size.x;
    let label_h = 18.0;
    let caption_h = 30.0;
    let cell_size = Vec2::new(spread_w, page_size.y + label_h + caption_h);

    let (cell, _) = ui.allocate_exact_size(cell_size, egui::Sense::hover());
    let pages_top = cell.min + Vec2::new(0.0, label_h);
    let left_slot = EguiRect::from_min_size(pages_top, page_size);
    let right_slot = EguiRect::from_min_size(pages_top + Vec2::new(page_size.x, 0.0), page_size);
    let spread_rect = EguiRect::from_min_size(pages_top, Vec2::new(spread_w, page_size.y));

    // Rahmen + Überschrift machen die Zusammengehörigkeit sichtbar. Der
    // Painter wird geklont, damit danach `&mut ui` für Interaktionen frei ist.
    let painter = ui.painter().clone();
    painter.rect_stroke(
        spread_rect,
        3.0,
        Stroke::new(1.5, Color32::from_gray(105)),
        egui::StrokeKind::Middle,
    );
    let page_numbers = |index: Option<usize>| -> String {
        index.map_or_else(|| "–".to_owned(), |value| (value + 1).to_string())
    };
    painter.text(
        cell.min + Vec2::new(2.0, 1.0),
        egui::Align2::LEFT_TOP,
        format!(
            "Doppelseite {} · Seiten {} / {}",
            spread_index + 1,
            page_numbers(left),
            page_numbers(right)
        ),
        egui::FontId::proportional(11.0),
        Color32::from_gray(150),
    );

    // Plan nur verwenden, wenn er zur aktuellen Seitenzahl passt (vor dem
    // ersten Debounce-Lauf gibt es noch keinen ⇒ Platzhalter).
    let plan: Option<&LayoutPlan> = state
        .layout
        .as_ref()
        .filter(|plan| plan.pages.len() == page_sections.len());
    let page_at =
        |index: usize| -> Option<&PageLayout> { plan.and_then(|plan| plan.pages.get(index)) };
    let band: Option<&SpanPlacement> = plan.and_then(|plan| {
        plan.spans
            .iter()
            .find(|span| span.spread_index == spread_index)
    });

    let mut clicked = None;

    // Linkes Blatt (bei Seite 1 = leere Innenseite des Umschlags).
    if let Some(index) = left {
        let slot = left_slot;
        let page = page_at(index);
        draw_page(
            ui,
            settings,
            page,
            slot,
            &ui_state.textures,
            band.is_some(),
            "leere Seite",
        );
        page_caption(ui, slot, index, page_sections, state);
        if let Some(page) = page {
            if let Some(hit) = collect_clicks(ui, settings, page, slot, spread_index, 0) {
                clicked = Some(hit);
            }
        }
    } else {
        draw_blank(ui, left_slot, "Innenseite\ndes Umschlags");
        // Seite 1 beginnt rechts — links bleibt bewusst leer.
    }

    // Rechtes Blatt.
    if let Some(index) = right {
        let slot = right_slot;
        let page = page_at(index);
        draw_page(
            ui,
            settings,
            page,
            slot,
            &ui_state.textures,
            band.is_some(),
            "leere Seite",
        );
        page_caption(ui, slot, index, page_sections, state);
        if let Some(page) = page {
            if let Some(hit) = collect_clicks(ui, settings, page, slot, spread_index, 1) {
                clicked = Some(hit);
            }
        }
    } else {
        draw_blank(ui, right_slot, "leere\nRückseite");
    }

    // Falz in der Seitenmitte (sichtbare Trennlinie + Schatten).
    let fold_x = pages_top.x + page_size.x;
    painter.rect_filled(
        EguiRect::from_min_size(
            Pos2::new(fold_x - 1.0, pages_top.y),
            Vec2::new(2.0, page_size.y),
        ),
        0.0,
        Color32::from_gray(120),
    );
    painter.rect_filled(
        EguiRect::from_min_size(
            Pos2::new(fold_x - 9.0, pages_top.y),
            Vec2::new(8.0, page_size.y),
        ),
        0.0,
        Color32::from_black_alpha(16),
    );
    painter.rect_filled(
        EguiRect::from_min_size(
            Pos2::new(fold_x + 1.0, pages_top.y),
            Vec2::new(8.0, page_size.y),
        ),
        0.0,
        Color32::from_black_alpha(16),
    );

    // Streifen über die Falz (M4): Spread-Koordinaten → Bildschirm.
    if let Some(span) = band {
        let sx = f64::from(spread_w) / (2.0 * settings.page_width_mm).max(1.0);
        let sy = f64::from(page_size.y) / settings.page_height_mm.max(1.0);
        let rect = EguiRect::from_min_size(
            pages_top + Vec2::new(as_f32(span.rect_mm.x * sx), as_f32(span.rect_mm.y * sy)),
            Vec2::new(as_f32(span.rect_mm.w * sx), as_f32(span.rect_mm.h * sy)),
        );
        draw_band(ui, span, rect, &ui_state.textures);
        let response = ui.interact(
            rect,
            egui::Id::new(("span", spread_index)),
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
            clicked = Some((span.section_id.clone(), span.photo_id.clone()));
        }
    }

    clicked
}

/// Seitenzahl + Sektionsname unter einem Blatt. Bei sektionsübergreifenden
/// Spreads stehen links/rechts unterschiedliche Namen — die Grenze ist damit
/// direkt sichtbar.
fn page_caption(ui: &Ui, slot: EguiRect, index: usize, page_sections: &[usize], state: &AppState) {
    let section_name = page_sections
        .get(index)
        .and_then(|&section_index| state.book.sections.get(section_index))
        .map_or("–", |section| section.name.as_str());
    ui.painter().text(
        slot.min + Vec2::new(0.0, slot.height() + 3.0),
        egui::Align2::LEFT_TOP,
        format!("Seite {} · {}", index + 1, section_name),
        egui::FontId::proportional(11.0),
        Color32::from_gray(150),
    );
}

/// Sammelt Klicks auf die Areas eines Blatts (mit Hover-Rahmen).
fn collect_clicks(
    ui: &Ui,
    settings: &Settings,
    page: &PageLayout,
    slot: EguiRect,
    spread_index: usize,
    half: usize,
) -> Option<(SectionId, PhotoId)> {
    let mut clicked = None;
    for (area_index, area) in page.areas.iter().enumerate() {
        let rect = area_rect(settings, area.rect_mm, slot);
        let response = ui.interact(
            rect,
            egui::Id::new(("area", spread_index, half, area_index)),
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
            clicked = Some((page.section_id.clone(), area.photo_id.clone()));
        }
    }
    clicked
}

/// Zeichnet ein weißes Blatt mit den (nicht gestreckten) Bildrahmen.
/// `suppress_empty` verhindert den „leere Seite"-Hinweis auf Streifen-Seiten,
/// weil dort der Streifen als Overlay liegt.
#[allow(clippy::too_many_arguments)]
fn draw_page(
    ui: &Ui,
    settings: &Settings,
    page: Option<&PageLayout>,
    slot: EguiRect,
    textures: &HashMap<PhotoId, egui::TextureHandle>,
    suppress_empty: bool,
    blank_label: &str,
) {
    let painter = ui.painter();
    painter.rect_filled(slot, 0.0, Color32::WHITE);
    painter.rect_stroke(
        slot,
        0.0,
        Stroke::new(1.0, Color32::from_gray(120)),
        egui::StrokeKind::Middle,
    );

    let Some(page) = page else {
        if !suppress_empty {
            draw_blank_label(painter, slot, blank_label);
        }
        return;
    };
    if page.areas.is_empty() {
        if !suppress_empty {
            draw_blank_label(painter, slot, blank_label);
        }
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

/// Zeichnet das Bild über der Falz **wie ein normales Foto** (nicht-destruktiver
/// Crop-Viewport). Bewusst ohne Text-Overlay und ohne dauerhaften Rahmen
/// (Nutzerbeschluss 2026-12-04); die Hover-Markierung in `draw_spread` bleibt
/// als Interaktions-Feedback erhalten.
fn draw_band(
    ui: &Ui,
    span: &SpanPlacement,
    rect: EguiRect,
    textures: &HashMap<PhotoId, egui::TextureHandle>,
) {
    let painter = ui.painter();
    if let Some(texture) = textures.get(&span.photo_id) {
        let uv = cover_crop_uv(span.rect_mm, texture_aspect(texture));
        let uv_rect = EguiRect::from_min_max(
            Pos2::new(as_f32(uv.x), as_f32(uv.y)),
            Pos2::new(as_f32(uv.right()), as_f32(uv.bottom())),
        );
        painter.image(texture.id(), rect, uv_rect, Color32::WHITE);
    } else {
        painter.rect_filled(rect, 0.0, Color32::from_gray(205));
    }
}

fn draw_blank(ui: &Ui, slot: EguiRect, label: &str) {
    let painter = ui.painter();
    painter.rect_filled(slot, 0.0, Color32::from_gray(235));
    painter.rect_stroke(
        slot,
        0.0,
        Stroke::new(1.0, Color32::from_gray(160)),
        egui::StrokeKind::Middle,
    );
    draw_blank_label(painter, slot, label);
}

fn draw_blank_label(painter: &egui::Painter, slot: EguiRect, label: &str) {
    painter.text(
        slot.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(11.0),
        Color32::from_gray(170),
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
