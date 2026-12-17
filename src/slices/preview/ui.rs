//! Buchvorschau als **einheitliche Folge von Doppelseiten** (M4).
//!
//! `LayoutPlan` bleibt der einzige Vertrag (AGENTS.md §3.5): Vorschau und
//! `export_cewe` lesen dieselben `rect_mm` bzw. `LayoutPlan.spans`. Die
//! Paarung (`spread_indices`, SPEC-08) liegt im Kernel und ist **global** —
//! ein Spread überschreitet also Sektionsgrenzen; Seite 1 steht allein
//! rechts. Wie im Export wird der sichtbare Ausschnitt über
//! `positioned_crop_uv` abgeleitet — **kein Strecken**, Bilddaten bleiben
//! vollständig. Ziehen verschiebt nur den Bildmittelpunkt (SPEC-19).
//!
//! Bewusst kein Buch-Rendering: keine Schriften im Layout, kein Beschnitt,
//! kein CMYK (PLAN.md Kapitel 4).

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use eframe::egui::{self, Color32, Pos2, Rect as EguiRect, Stroke, Ui, Vec2};

use crate::kernel::{
    events::{Event, ThumbData},
    layout::{
        positioned_crop_uv, resize_frame, usable_rect, LayoutPlan, PageLayout, Rect, ResizeHandle,
        SpanPlacement,
    },
    model::{
        Book, CropCenter, FrameSpace, ManualFrame, Photo, PhotoId, SectionId, Settings, SwapHint,
    },
    state::AppState,
};

/// Gemeinsame Spread-Paarung (SPEC-08) — einzige Quelle der Wahrheit, hier
/// re-exportiert, damit die Composition Root sie ohne Slice-Import nutzt.
pub use crate::kernel::layout::spread_indices;

/// UI-Zustand des `preview`-Slices (eigener Texture-Cache, kein Slice-Import).
#[derive(Default)]
pub struct UiState {
    /// Texturen nach `Foto-ID -> Quellpfad`: ein Projektwechsel oder eine
    /// kollidierende ID aus der Ablage darf nie die Textur eines anderen Bilds
    /// unter derselben ID weiterverwenden. Die verschachtelte Map erlaubt
    /// Lookups mit geliehenem Pfad (keine Pfad-/ID-Klone pro Frame).
    textures: HashMap<PhotoId, HashMap<PathBuf, egui::TextureHandle>>,
    pending: Vec<(PhotoId, PathBuf, ThumbData)>,
    crop_drag: Option<CropDrag>,
    frame_drag: Option<FrameDrag>,
}

/// Obergrenze neu hochgeladener Texturen pro Frame: verhindert, dass ein
/// Schwall frisch dekodierter Thumbnails einen einzelnen Frame blockiert.
const TEXTURES_PER_FRAME: usize = 16;

/// Transienter Zustand eines laufenden Crop-Zugs. Erst beim Loslassen wird
/// ein Event gesendet (ein Undo-Schritt pro Zug, kein Event pro Frame).
#[derive(Debug)]
struct CropDrag {
    section_id: SectionId,
    photo_id: PhotoId,
    origin: Pos2,
    image_size: Vec2,
    centered_uv: Rect,
    start: CropCenter,
    current: CropCenter,
}

impl CropDrag {
    fn new(
        section_id: SectionId,
        photo_id: PhotoId,
        origin: Pos2,
        frame: EguiRect,
        centered_uv: Rect,
        start: CropCenter,
    ) -> Option<Self> {
        if centered_uv.w >= 1.0 - f64::EPSILON && centered_uv.h >= 1.0 - f64::EPSILON {
            return None;
        }
        Some(Self {
            section_id,
            photo_id,
            origin,
            image_size: Vec2::new(
                frame.width() / as_f32(centered_uv.w),
                frame.height() / as_f32(centered_uv.h),
            ),
            centered_uv,
            start,
            current: start,
        })
    }

    fn center_at(&self, pointer: Pos2) -> CropCenter {
        // Das Bild folgt der Mausbewegung; der Bildmittelpunkt
        // bewegt sich im Quellbild deshalb in die entgegengesetzte Richtung.
        let dx = -f64::from(pointer.x - self.origin.x) / f64::from(self.image_size.x);
        let dy = -f64::from(pointer.y - self.origin.y) / f64::from(self.image_size.y);
        let center = self.start.shifted(dx, dy);
        // Den **tatsächlich sichtbaren** Mittelpunkt speichern: sonst gäbe es
        // nach einem Zug bis an den Rand beim nächsten Zug eine tote Zone.
        CropCenter::new(
            center
                .x
                .clamp(self.centered_uv.w / 2.0, 1.0 - self.centered_uv.w / 2.0),
            center
                .y
                .clamp(self.centered_uv.h / 2.0, 1.0 - self.centered_uv.h / 2.0),
        )
    }

    fn targets(&self, section_id: &SectionId, photo_id: &PhotoId) -> bool {
        &self.section_id == section_id && &self.photo_id == photo_id
    }
}

/// Transienter Zustand eines laufenden Rahmen-Zugs. Wie beim Crop wird erst
/// beim Loslassen ein Event gesendet; dazwischen zeigt die Preview den Rahmen
/// bereits in seiner gezogenen Größe.
#[derive(Debug)]
struct FrameDrag {
    section_id: SectionId,
    photo_id: PhotoId,
    space: FrameSpace,
    handle: ResizeHandle,
    start: Rect,
    current: Rect,
    origin_px: Pos2,
    origin_mm: (f64, f64),
    mm_per_px: Vec2,
    bounds_mm: Rect,
    source_aspect: f64,
    min_size: f64,
    fold_x: Option<f64>,
}

impl FrameDrag {
    #[allow(clippy::too_many_arguments)]
    fn new(
        section_id: SectionId,
        photo_id: PhotoId,
        space: FrameSpace,
        handle: ResizeHandle,
        pointer: Pos2,
        rect_mm: Rect,
        bounds_mm: Rect,
        bounds_screen: EguiRect,
        source_aspect: f64,
        min_size: f64,
        fold_x: Option<f64>,
    ) -> Self {
        let mm_per_px = Vec2::new(
            as_f32(bounds_mm.w / f64::from(bounds_screen.width().max(f32::EPSILON))),
            as_f32(bounds_mm.h / f64::from(bounds_screen.height().max(f32::EPSILON))),
        );
        let origin_mm = (
            bounds_mm.x + f64::from((pointer.x - bounds_screen.min.x) * mm_per_px.x),
            bounds_mm.y + f64::from((pointer.y - bounds_screen.min.y) * mm_per_px.y),
        );
        Self {
            section_id,
            photo_id,
            space,
            handle,
            start: rect_mm,
            current: rect_mm,
            origin_px: pointer,
            origin_mm,
            mm_per_px,
            bounds_mm,
            source_aspect,
            min_size,
            fold_x,
        }
    }

    fn rect_at(&self, pointer: Pos2) -> Rect {
        let pointer_mm = (
            self.origin_mm.0 + f64::from((pointer.x - self.origin_px.x) * self.mm_per_px.x),
            self.origin_mm.1 + f64::from((pointer.y - self.origin_px.y) * self.mm_per_px.y),
        );
        resize_frame(
            self.start,
            self.handle,
            pointer_mm,
            self.bounds_mm,
            self.source_aspect,
            self.min_size,
            self.fold_x,
        )
    }

    fn targets(&self, section_id: &SectionId, photo_id: &PhotoId) -> bool {
        &self.section_id == section_id && &self.photo_id == photo_id
    }

    const fn manual_frame(&self) -> ManualFrame {
        ManualFrame {
            space: self.space,
            rect_mm: self.current,
        }
    }
}

impl std::fmt::Debug for UiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let texture_count: usize = self.textures.values().map(HashMap::len).sum();
        f.debug_struct("UiState")
            .field("pending", &self.pending.len())
            .field("textures", &texture_count)
            .field("crop_drag", &self.crop_drag)
            .field("frame_drag", &self.frame_drag)
            .finish_non_exhaustive()
    }
}

impl UiState {
    /// Nimmt ein fertiges Thumbnail entgegen (vom Event-Bus).
    pub fn receive(&mut self, id: PhotoId, path: PathBuf, data: ThumbData) {
        self.pending.push((id, path, data));
    }

    /// Anzahl noch nicht in Texturen umgewandelter Thumbnails.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    fn ingest(&mut self, ctx: &egui::Context, previews: &PhotoPreviews<'_>) {
        let pending = std::mem::take(&mut self.pending);
        let mut rest = Vec::new();
        let mut budget = TEXTURES_PER_FRAME;
        for (id, path, data) in pending {
            // Nur Bilder, die im aktuellen Buch stehen, brauchen eine
            // Vorschau-Textur. Die Ablage bekommt ihre Texturen vom
            // `photos`-Slice; doppelte Uploads für reine Bibliotheksbilder
            // kosteten auf schwachen Geräten spürbar GPU-Speicher und Zeit.
            let wanted = previews
                .get(&id)
                .is_some_and(|preview| preview.path == path.as_path());
            if !wanted {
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
            let texture = ctx.load_texture(
                format!("preview-{}", id.as_str()),
                image,
                egui::TextureOptions::LINEAR,
            );
            self.textures.entry(id).or_default().insert(path, texture);
            budget -= 1;
        }
        if !rest.is_empty() {
            ctx.request_repaint();
        }
        self.pending = rest;
    }

    fn texture(&self, id: &PhotoId, path: &Path) -> Option<&egui::TextureHandle> {
        self.textures.get(id)?.get(path)
    }

    /// Verwirft alle Bild-Texturen und ausstehenden Thumbnails nach einem
    /// Projekt-/Buchwechsel oder Undo. Der Loader liefert sie danach mit dem
    /// dann gültigen `(ID, Pfad)`-Paar frisch nach.
    fn clear_image_cache(&mut self) {
        self.textures.clear();
        self.pending.clear();
    }

    /// Aktualisiert den Live-Ausschnitt und gibt beim Loslassen genau ein
    /// Crop-Event zurück — auch wenn der Zeiger den Rahmen verlassen hat.
    fn advance_crop_drag(
        &mut self,
        ctx: &egui::Context,
    ) -> Option<(SectionId, PhotoId, CropCenter)> {
        let mut drag = self.crop_drag.take()?;
        let (pointer, released) =
            ctx.input(|input| (input.pointer.hover_pos(), input.pointer.any_released()));
        if let Some(pointer) = pointer {
            drag.current = drag.center_at(pointer);
        }
        if released {
            Some((drag.section_id, drag.photo_id, drag.current.normalized()))
        } else {
            self.crop_drag = Some(drag);
            None
        }
    }

    /// Aktualisiert den Live-Rahmen und gibt beim Loslassen genau ein
    /// Frame-Event zurück — auch wenn der Zeiger den Rahmen verlassen hat.
    fn advance_frame_drag(
        &mut self,
        ctx: &egui::Context,
    ) -> Option<(SectionId, PhotoId, ManualFrame)> {
        let mut drag = self.frame_drag.take()?;
        let (pointer, released) =
            ctx.input(|input| (input.pointer.hover_pos(), input.pointer.any_released()));
        if let Some(pointer) = pointer {
            drag.current = drag.rect_at(pointer);
        }
        if released {
            let frame = drag.manual_frame();
            Some((drag.section_id, drag.photo_id, frame))
        } else {
            self.frame_drag = Some(drag);
            None
        }
    }

    fn shown_frame(&self, fallback: Rect, photo_id: &PhotoId) -> Rect {
        self.frame_drag
            .as_ref()
            .filter(|drag| &drag.photo_id == photo_id)
            .map_or(fallback, |drag| drag.current)
    }

    fn is_frame_dragging(&self, section_id: &SectionId, photo_id: &PhotoId) -> bool {
        self.frame_drag
            .as_ref()
            .is_some_and(|drag| drag.targets(section_id, photo_id))
    }

    fn shown_center(&self, fallback: CropCenter, photo_id: &PhotoId) -> CropCenter {
        self.crop_drag
            .as_ref()
            .filter(|drag| &drag.photo_id == photo_id)
            .map_or(fallback, |drag| drag.current)
    }

    fn is_dragging(&self, section_id: &SectionId, photo_id: &PhotoId) -> bool {
        self.crop_drag
            .as_ref()
            .is_some_and(|drag| drag.targets(section_id, photo_id))
    }
}

/// Verarbeitet `preview`-Events.
pub fn handle(event: &Event, ui: &mut UiState) -> bool {
    match event {
        Event::ThumbnailReady(id, path, data) => {
            ui.receive(id.clone(), path.clone(), data.clone());
            true
        }
        Event::ProjectOpen(_) => {
            ui.crop_drag = None;
            ui.frame_drag = None;
            true
        }
        Event::ProjectNew | Event::BookLoaded(_) | Event::Undo | Event::Redo => {
            ui.crop_drag = None;
            ui.frame_drag = None;
            ui.clear_image_cache();
            true
        }
        _ => false,
    }
}

/// Native Bildausrichtung nach EXIF-Korrektur. Die Buchvorschau zeigt sie
/// als kleines Vektor-Symbol, damit keine Schrift-Glyphen fehlen können.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ImageOrientation {
    Portrait,
    Landscape,
    Square,
}

impl ImageOrientation {
    fn from_photo(photo: &Photo) -> Self {
        Self::from_aspect(photo.aspect_ratio())
    }

    const fn from_aspect(aspect: f64) -> Self {
        if aspect < 1.0 {
            Self::Portrait
        } else if aspect > 1.0 {
            Self::Landscape
        } else {
            Self::Square
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Portrait => "Hochformat",
            Self::Landscape => "Querformat",
            Self::Square => "Quadratisch",
        }
    }

    /// Umrißmaße des Bild-Symbols; bei Portrait ist Höhe > Breite, bei
    /// Landscape umgekehrt. Quadratische Bilder erhalten ein quadratisches Zeichen.
    const fn glyph_size(self, scale: f32) -> Vec2 {
        match self {
            Self::Portrait => Vec2::new(9.0 * scale, 13.0 * scale),
            Self::Landscape => Vec2::new(13.0 * scale, 9.0 * scale),
            Self::Square => Vec2::new(11.0 * scale, 11.0 * scale),
        }
    }
}

/// Vorschau-Metadaten eines Fotos. Einmal pro Board-Frame aufgebaut, damit
/// die Vorschau nicht für jeden Spread erneut durch alle Sektionen läuft und
/// keine Pfade geklont werden müssen.
#[derive(Clone, Copy, Debug)]
struct PhotoPreview<'a> {
    path: &'a Path,
    orientation: ImageOrientation,
    source_aspect: f64,
    crop_center: CropCenter,
}

/// Geliehene Vorschau-Metadaten aller Fotos im Buch. Wird pro Frame einmal in
/// der Composition Root gebaut und an alle sichtbaren Spreads weitergereicht.
#[derive(Debug)]
pub struct PhotoPreviews<'a> {
    previews: HashMap<&'a PhotoId, PhotoPreview<'a>>,
}

impl<'a> PhotoPreviews<'a> {
    #[must_use]
    pub fn new(book: &'a Book) -> Self {
        let previews = book
            .sections
            .iter()
            .flat_map(|section| &section.photos)
            .map(|photo| {
                (
                    &photo.id,
                    PhotoPreview {
                        path: photo.path.as_path(),
                        orientation: ImageOrientation::from_photo(photo),
                        source_aspect: photo.aspect_ratio(),
                        crop_center: photo.crop_center,
                    },
                )
            })
            .collect();
        Self { previews }
    }

    fn get(&self, id: &PhotoId) -> Option<&PhotoPreview<'a>> {
        self.previews.get(id)
    }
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

/// Gehört die globale Seite (0-basierter Index) zur Sektion `section_index`?
///
/// Die globale SPEC-08-Paarung bleibt unverändert. In einem
/// sektionsübergreifenden Spread gehört jede Hälfte genau einer Sektion; ein
/// Sektionsblock zeichnet nur seine eigene Hälfte, die fremde erscheint als
/// Platzhalter (keine doppelten Bilder oder Widget-IDs).
#[must_use]
pub fn page_belongs_to_section(
    page: Option<usize>,
    page_sections: &[usize],
    section_index: usize,
) -> bool {
    page.and_then(|page_index| page_sections.get(page_index))
        .is_some_and(|owner| *owner == section_index)
}

/// Ob ein Spread eine Seite der gegebenen Sektion enthält.
///
/// Die globale SPEC-08-Paarung bleibt unverändert. Ein sektionsübergreifender
/// Spread wird in beiden beteiligten Sektionsblöcken gezeigt, damit jede
/// Sektion ihre eigenen Seiten darstellt und kein Sektionsblock leer bleibt;
/// gezeichnet wird dort aber nur die jeweils eigene Seitenhälfte.
#[must_use]
pub fn spread_has_section(
    left: Option<usize>,
    right: Option<usize>,
    page_sections: &[usize],
    section_index: usize,
) -> bool {
    [left, right]
        .into_iter()
        .any(|page| page_belongs_to_section(page, page_sections, section_index))
}

/// Bildschirmgröße eines Spreads: die volle verfügbare Breite, die Höhe folgt
/// dem nativen Seitenverhältnis. Dadurch ersetzt die Vorschau den früheren
/// festen Zoom durch eine automatische Breitenanpassung.
#[must_use]
fn spread_size(available_width: f32, page_aspect: f64) -> Vec2 {
    let spread_w = available_width.max(1.0);
    let page_h = spread_w / (2.0 * as_f32(page_aspect.max(0.2)));
    Vec2::new(spread_w, page_h)
}

/// Referenz auf den Plan — für die Composition Root (kein Slice-Import nötig).
#[must_use]
pub fn page_count(plan: &LayoutPlan) -> usize {
    plan.pages.len()
}

/// Geometrie für manuelle Rahmen-Griffe auf einem Blatt oder einem Streifen.
#[derive(Clone, Copy)]
struct FrameContext {
    space: FrameSpace,
    bounds_mm: Rect,
    bounds_screen: EguiRect,
    min_size: f64,
    fold_x: Option<f64>,
}

/// Interaktionen einer Doppelseite: Auswahl per Klick bzw. ein fertiger
/// Crop- oder Rahmen-Zug. Die Composition Root wandelt letztere in Kernel-Events um.
#[derive(Debug, Default)]
pub struct SpreadInteraction {
    pub clicked: Option<(SectionId, PhotoId)>,
    pub crop_center: Option<(SectionId, PhotoId, CropCenter)>,
    pub frame: Option<(SectionId, PhotoId, ManualFrame)>,
    /// Der Tausch-Badge wurde angeklickt; die Composition Root wendet den
    /// Vorschlag aus `AppState.swap_hint` an.
    pub swap_clicked: bool,
}

/// Zeichnet **eine** Doppelseite (zwei Blätter + Falz + optionaler Streifen).
///
/// `left`/`right` sind globale 0-basierte Seitenindizes aus `spread_indices`;
/// `None` = leere Innenseite des Umschlags (Seite 1) bzw. leere letzte Seite.
/// `active_section` ist der Sektionsblock, in dem der Spread gezeichnet wird:
/// bei sektionsübergreifenden Spreads erscheint nur die eigene Hälfte, die
/// fremde wird als Platzhalter gezeichnet.
/// Ein Klick auf ein Bild (Area oder Streifen) liefert `(SectionId, PhotoId)`.
/// `previews` wird von `begin_frame`/der Composition Root einmal pro Frame
/// gebaut und hier nur gelesen.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn draw_spread(
    ui: &mut Ui,
    state: &AppState,
    ui_state: &mut UiState,
    previews: &PhotoPreviews<'_>,
    spread_index: usize,
    left: Option<usize>,
    right: Option<usize>,
    page_sections: &[usize],
    active_section: usize,
    selected: Option<&(SectionId, PhotoId)>,
    swap_hint: Option<&SwapHint>,
) -> SpreadInteraction {
    let settings = &state.book.settings;
    let aspect = (settings.page_width_mm / settings.page_height_mm).max(0.2);
    let size = spread_size(ui.available_width(), aspect);
    let spread_w = size.x;
    let page_size = Vec2::new(spread_w / 2.0, size.y);
    let label_h = LABEL_H;
    let caption_h = CAPTION_H;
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
        Stroke::new(1.5_f32, Color32::from_gray(105)),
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
    let active_section_id = state
        .book
        .sections
        .get(active_section)
        .map(|section| section.id.clone());
    let band: Option<&SpanPlacement> = plan.and_then(|plan| {
        plan.spans.iter().find(|span| {
            span.spread_index == spread_index
                && active_section_id
                    .as_ref()
                    .is_some_and(|id| *id == span.section_id)
        })
    });

    let mut interaction = SpreadInteraction::default();

    // Linkes Blatt (bei Seite 1 = leere Innenseite des Umschlags).
    if let Some(index) = left {
        let slot = left_slot;
        if page_belongs_to_section(Some(index), page_sections, active_section) {
            let page = page_at(index);
            draw_page(
                ui,
                settings,
                page,
                slot,
                ui_state,
                previews,
                band.is_some(),
                "leere Seite",
                swap_hint,
            );
            if let Some(page) = page {
                let hit = collect_interactions(
                    ui,
                    ui_state,
                    settings,
                    page,
                    slot,
                    active_section,
                    spread_index,
                    0,
                    previews,
                    selected,
                    swap_hint,
                );
                merge_interaction(&mut interaction, hit);
            }
        } else {
            draw_blank(ui, slot, "andere\nSektion");
        }
        page_caption(ui, slot, index, page_sections, state);
    } else {
        draw_blank(ui, left_slot, "Innenseite\ndes Umschlags");
        // Seite 1 beginnt rechts — links bleibt bewusst leer.
    }

    // Rechtes Blatt.
    if let Some(index) = right {
        let slot = right_slot;
        if page_belongs_to_section(Some(index), page_sections, active_section) {
            let page = page_at(index);
            draw_page(
                ui,
                settings,
                page,
                slot,
                ui_state,
                previews,
                band.is_some(),
                "leere Seite",
                swap_hint,
            );
            if let Some(page) = page {
                let hit = collect_interactions(
                    ui,
                    ui_state,
                    settings,
                    page,
                    slot,
                    active_section,
                    spread_index,
                    1,
                    previews,
                    selected,
                    swap_hint,
                );
                merge_interaction(&mut interaction, hit);
            }
        } else {
            draw_blank(ui, slot, "andere\nSektion");
        }
        page_caption(ui, slot, index, page_sections, state);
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
        let rect_mm = ui_state.shown_frame(span.rect_mm, &span.photo_id);
        let rect = EguiRect::from_min_size(
            pages_top + Vec2::new(as_f32(rect_mm.x * sx), as_f32(rect_mm.y * sy)),
            Vec2::new(as_f32(rect_mm.w * sx), as_f32(rect_mm.h * sy)),
        );
        draw_band(ui, span, rect_mm, rect, ui_state, previews);
        let margin = settings.margin_mm.max(0.0);
        let bounds_mm = Rect::new(
            margin,
            margin,
            (2.0 * settings.page_width_mm - 2.0 * margin).max(1.0),
            (settings.page_height_mm - 2.0 * margin).max(1.0),
        );
        let context = FrameContext {
            space: FrameSpace::Spread,
            bounds_mm,
            bounds_screen: EguiRect::from_min_size(pages_top, Vec2::new(spread_w, page_size.y)),
            min_size: settings.min_slot_mm.max(1.0),
            fold_x: Some(settings.page_width_mm),
        };
        let hit = collect_interaction(
            ui,
            ui_state,
            rect,
            egui::Id::new(("span", active_section, spread_index)),
            &span.section_id,
            &span.photo_id,
            rect_mm,
            previews.get(&span.photo_id),
            context,
            selected,
            None,
        );
        merge_interaction(&mut interaction, hit);
    }

    interaction
}

fn merge_interaction(target: &mut SpreadInteraction, hit: SpreadInteraction) {
    if target.clicked.is_none() {
        target.clicked = hit.clicked;
    }
    if target.crop_center.is_none() {
        target.crop_center = hit.crop_center;
    }
    if target.frame.is_none() {
        target.frame = hit.frame;
    }
    target.swap_clicked |= hit.swap_clicked;
}

/// Höhe der Kopfzeile über und der Seitenunterschrift unter einem Spread.
const LABEL_H: f32 = 18.0;
const CAPTION_H: f32 = 30.0;

/// Bildschirmgröße einer Spread-Zelle inklusive Kopf- und Unterschriftszeile.
///
/// Die Composition Root nutzt sie, um nicht sichtbare Spreads nur als leeren
/// Platz zu reservieren (Virtualisierung beim Scrollen).
#[must_use]
pub fn spread_cell_size(available_width: f32, settings: &Settings) -> Vec2 {
    let aspect = (settings.page_width_mm / settings.page_height_mm).max(0.2);
    let size = spread_size(available_width, aspect);
    Vec2::new(size.x, size.y / 2.0 + LABEL_H + CAPTION_H)
}

/// Reserviert den Platz eines nicht sichtbaren Spreads, ohne Bilder,
/// Interaktionen oder Text zu erzeugen. Die Scroll-Höhe bleibt dadurch gleich.
pub fn allocate_spread_placeholder(ui: &mut Ui, settings: &Settings) {
    let cell_size = spread_cell_size(ui.available_width(), settings);
    let _ = ui.allocate_exact_size(cell_size, egui::Sense::hover());
}

/// Verarbeitet frame-globale Vorschau-Aufgaben genau einmal pro Board-Frame:
/// Texturen hochladen sowie laufende Crop-/Rahmen-Züge fortschreiben.
///
/// Vorher hing das an jedem einzelnen `draw_spread` — bei virtualisierten,
/// komplett übersprungenen Spreads gingen Loslass-Events sonst verloren.
pub fn begin_frame(
    ctx: &egui::Context,
    ui_state: &mut UiState,
    previews: &PhotoPreviews<'_>,
) -> SpreadInteraction {
    ui_state.ingest(ctx, previews);
    let crop_release = ui_state.advance_crop_drag(ctx);
    let frame_release = ui_state.advance_frame_drag(ctx);
    if ui_state.frame_drag.is_some() {
        ctx.request_repaint();
    }
    SpreadInteraction {
        crop_center: crop_release,
        frame: frame_release,
        ..SpreadInteraction::default()
    }
}

/// Globaler Spread-Index, in dem die 0-basierte Seite liegt (SPEC-08:
/// Seite 1 allein rechts, danach (2,3), (4,5), …).
#[must_use]
pub const fn spread_index_for_page(page: usize) -> usize {
    if page == 0 {
        0
    } else {
        page.div_ceil(2)
    }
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

/// Sammelt Klicks, Crop-Züge und Rahmen-Züge auf den Areas eines Blatts.
#[allow(clippy::too_many_arguments)]
fn collect_interactions(
    ui: &Ui,
    ui_state: &mut UiState,
    settings: &Settings,
    page: &PageLayout,
    slot: EguiRect,
    active_section: usize,
    spread_index: usize,
    half: usize,
    previews: &PhotoPreviews<'_>,
    selected: Option<&(SectionId, PhotoId)>,
    swap_hint: Option<&SwapHint>,
) -> SpreadInteraction {
    let mut result = SpreadInteraction::default();
    let bounds_mm = usable_rect(settings, page.page_index);
    let context = FrameContext {
        space: FrameSpace::Page,
        bounds_mm,
        bounds_screen: area_rect(settings, bounds_mm, slot),
        min_size: settings.min_slot_mm.max(1.0),
        fold_x: None,
    };
    for (area_index, area) in page.areas.iter().enumerate() {
        let rect_mm = ui_state.shown_frame(area.rect_mm, &area.photo_id);
        let rect = area_rect(settings, rect_mm, slot);
        let hit = collect_interaction(
            ui,
            ui_state,
            rect,
            egui::Id::new(("area", active_section, spread_index, half, area_index)),
            &page.section_id,
            &area.photo_id,
            rect_mm,
            previews.get(&area.photo_id),
            context,
            selected,
            swap_hint,
        );
        merge_interaction(&mut result, hit);
    }
    result
}

/// Ein Foto reagiert auf Klick (Auswahl), Ziehen im Bild (Crop-Mittelpunkt)
/// und Ziehen an den acht Griffen des ausgewählten Rahmens.
#[allow(clippy::too_many_arguments)]
fn collect_interaction(
    ui: &Ui,
    ui_state: &mut UiState,
    rect: EguiRect,
    id: egui::Id,
    section_id: &SectionId,
    photo_id: &PhotoId,
    rect_mm: Rect,
    preview: Option<&PhotoPreview<'_>>,
    context: FrameContext,
    selected: Option<&(SectionId, PhotoId)>,
    swap_hint: Option<&SwapHint>,
) -> SpreadInteraction {
    let mut result = SpreadInteraction::default();
    let selected_here = selected_here(selected, section_id, photo_id) && preview.is_some();
    let resizing = ui_state.is_frame_dragging(section_id, photo_id);
    let hint_here =
        swap_hint.filter(|hint| hint.section_id == *section_id && hint.photo_id == *photo_id);
    let badge_rect = hint_here.and_then(|_| swap_badge_rect(rect));
    let handles = if selected_here {
        frame_handle_rects(rect)
    } else {
        Vec::new()
    };
    let pointer_over_control = ui.input(|input| {
        input.pointer.hover_pos().is_some_and(|pointer| {
            handles
                .iter()
                .any(|(_, handle_rect)| handle_rect.expand(2.5).contains(pointer))
                || badge_rect.is_some_and(|badge| badge.expand(2.5).contains(pointer))
        })
    });
    let centered_uv = preview.map_or_else(Rect::default, |photo| {
        crate::kernel::layout::cover_crop_uv(rect_mm, photo.source_aspect)
    });
    let movable = centered_uv.w < 1.0 - f64::EPSILON || centered_uv.h < 1.0 - f64::EPSILON;
    let mut response = if resizing {
        ui.interact(rect, id, egui::Sense::hover())
    } else {
        ui.interact(rect, id, egui::Sense::click_and_drag())
    };
    if let Some(photo) = preview {
        // Text erst im Hover-Fall bauen: der Tooltip wird bei jedem sichtbaren
        // Bild jeden Frame registriert, formatiert aber nur bei Bedarf.
        response = response.on_hover_ui(|ui| {
            let hint = if resizing {
                "Rahmen wird verändert".to_owned()
            } else if selected_here {
                format!(
                    "{} · Ziehen verschiebt den Ausschnitt; blaue Griffe ändern den Rahmen",
                    photo.orientation.label()
                )
            } else if movable {
                format!(
                    "{} · Ziehen, um den Bildausschnitt zu verschieben",
                    photo.orientation.label()
                )
            } else {
                photo.orientation.label().to_owned()
            };
            ui.set_max_width(ui.spacing().tooltip_width);
            ui.add(egui::Label::new(hint));
        });
    }
    if movable && !pointer_over_control && !resizing {
        response = response.on_hover_cursor(egui::CursorIcon::Grab);
    }

    if response.drag_started()
        && movable
        && !pointer_over_control
        && !resizing
        && ui_state.crop_drag.is_none()
    {
        let origin = ui.input(|input| input.pointer.hover_pos().unwrap_or_else(|| rect.center()));
        ui_state.crop_drag = CropDrag::new(
            section_id.clone(),
            photo_id.clone(),
            origin,
            rect,
            centered_uv,
            preview.map_or_else(CropCenter::default, |photo| photo.crop_center),
        );
    }

    let dragging = ui_state.is_dragging(section_id, photo_id);
    if response.hovered() || dragging || selected_here {
        ui.painter().rect_stroke(
            rect,
            0.0,
            Stroke::new(
                if dragging || resizing {
                    3.0_f32
                } else {
                    2.0_f32
                },
                if dragging || resizing {
                    Color32::from_rgb(255, 180, 40)
                } else {
                    Color32::from_rgb(80, 180, 255)
                },
            ),
            egui::StrokeKind::Middle,
        );
    }
    if dragging {
        response = response.on_hover_cursor(egui::CursorIcon::Grabbing);
    }
    if response.clicked() && ui_state.crop_drag.is_none() && !pointer_over_control && !resizing {
        result.clicked = Some((section_id.clone(), photo_id.clone()));
    }
    if let (Some(badge), Some(hint)) = (badge_rect, hint_here) {
        let swap = ui
            .interact(badge, id.with("swap-hint"), egui::Sense::click())
            .on_hover_text(format!(
                "Tausch mit {} verbessert die Seitenfüllung um {:.1} % — klicken zum Anwenden",
                hint.partner_id.as_str(),
                hint.gain.max(0.0)
            ));
        result.swap_clicked |= swap.clicked();
    }
    if selected_here {
        let hit = collect_frame_handles(
            ui,
            ui_state,
            &handles,
            id,
            section_id,
            photo_id,
            rect_mm,
            context,
            preview.map_or(1.0, |photo| photo.source_aspect),
        );
        merge_interaction(&mut result, hit);
    }
    result
}

fn selected_here(
    selected: Option<&(SectionId, PhotoId)>,
    section_id: &SectionId,
    photo_id: &PhotoId,
) -> bool {
    selected.is_some_and(|(selected_section, selected_photo)| {
        selected_section == section_id && selected_photo == photo_id
    })
}

/// Acht Griffe: vier Seiten und vier Ecken. Der Trefferbereich ist etwas größer
/// als das sichtbare Quadrat, damit man sie auch auf einem Laptop trifft.
fn frame_handle_rects(frame: EguiRect) -> Vec<(ResizeHandle, EguiRect)> {
    let size = 8.0_f32;
    let center = frame.center();
    [
        (ResizeHandle::Top, Pos2::new(center.x, frame.min.y)),
        (ResizeHandle::Bottom, Pos2::new(center.x, frame.max.y)),
        (ResizeHandle::Left, Pos2::new(frame.min.x, center.y)),
        (ResizeHandle::Right, Pos2::new(frame.max.x, center.y)),
        (ResizeHandle::TopLeft, frame.min),
        (ResizeHandle::TopRight, Pos2::new(frame.max.x, frame.min.y)),
        (
            ResizeHandle::BottomLeft,
            Pos2::new(frame.min.x, frame.max.y),
        ),
        (ResizeHandle::BottomRight, frame.max),
    ]
    .into_iter()
    .map(|(handle, position)| {
        (
            handle,
            EguiRect::from_center_size(position, Vec2::splat(size)),
        )
    })
    .collect()
}

#[allow(clippy::too_many_arguments)]
fn collect_frame_handles(
    ui: &Ui,
    ui_state: &mut UiState,
    handles: &[(ResizeHandle, EguiRect)],
    id: egui::Id,
    section_id: &SectionId,
    photo_id: &PhotoId,
    rect_mm: Rect,
    context: FrameContext,
    source_aspect: f64,
) -> SpreadInteraction {
    let result = SpreadInteraction::default();
    for (index, &(handle, visual)) in handles.iter().enumerate() {
        let hit = visual.expand(2.5);
        let mut response = ui.interact(hit, id.with(("frame-handle", index)), egui::Sense::drag());
        let color = if response.hovered() || response.dragged() {
            Color32::from_rgb(255, 180, 40)
        } else {
            Color32::from_rgb(80, 180, 255)
        };
        ui.painter().rect_filled(visual, 2.0, Color32::WHITE);
        ui.painter().rect_stroke(
            visual,
            1.0,
            Stroke::new(1.5_f32, color),
            egui::StrokeKind::Outside,
        );
        response = response.on_hover_cursor(resize_cursor(handle));
        if response.drag_started() && ui_state.frame_drag.is_none() {
            if let Some(pointer) = ui.input(|input| input.pointer.hover_pos()) {
                ui_state.frame_drag = Some(FrameDrag::new(
                    section_id.clone(),
                    photo_id.clone(),
                    context.space,
                    handle,
                    pointer,
                    rect_mm,
                    context.bounds_mm,
                    context.bounds_screen,
                    source_aspect,
                    context.min_size,
                    context.fold_x,
                ));
            }
        }
    }
    result
}

const fn resize_cursor(handle: ResizeHandle) -> egui::CursorIcon {
    match handle {
        ResizeHandle::Left | ResizeHandle::Right => egui::CursorIcon::ResizeHorizontal,
        ResizeHandle::Top | ResizeHandle::Bottom => egui::CursorIcon::ResizeVertical,
        ResizeHandle::TopLeft | ResizeHandle::BottomRight => egui::CursorIcon::ResizeNwSe,
        ResizeHandle::TopRight | ResizeHandle::BottomLeft => egui::CursorIcon::ResizeNeSw,
    }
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
    ui_state: &UiState,
    previews: &PhotoPreviews<'_>,
    suppress_empty: bool,
    blank_label: &str,
    swap_hint: Option<&SwapHint>,
) {
    let painter = ui.painter();
    painter.rect_filled(slot, 0.0, Color32::WHITE);
    painter.rect_stroke(
        slot,
        0.0,
        Stroke::new(1.0_f32, Color32::from_gray(120)),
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

    let mut areas: Vec<&crate::kernel::layout::PlacedPhoto> = page.areas.iter().collect();
    areas.sort_by_key(|area| !ui_state.is_frame_dragging(&page.section_id, &area.photo_id));
    for area in areas {
        let rect_mm = ui_state.shown_frame(area.rect_mm, &area.photo_id);
        let rect = area_rect(settings, rect_mm, slot);
        let Some(preview) = previews.get(&area.photo_id) else {
            continue;
        };
        let center = ui_state.shown_center(preview.crop_center, &area.photo_id);
        if let Some(texture) = ui_state.texture(&area.photo_id, preview.path) {
            // Kein Strecken: derselbe nicht-destruktive `<cutout>`-Viewport
            // wie im Export (SPEC-11/19), nur mit verschobenem Mittelpunkt.
            let uv = positioned_crop_uv(rect_mm, preview.source_aspect, center);
            let uv_rect = EguiRect::from_min_max(
                Pos2::new(as_f32(uv.x), as_f32(uv.y)),
                Pos2::new(as_f32(uv.right()), as_f32(uv.bottom())),
            );
            painter.image(texture.id(), rect, uv_rect, Color32::WHITE);
        } else {
            painter.rect_filled(rect, 0.0, Color32::from_gray(205));
        }
        draw_orientation_badge(painter, rect, preview.orientation);
        if swap_hint.is_some_and(|hint| {
            hint.section_id == page.section_id && hint.photo_id == area.photo_id
        }) {
            draw_swap_badge(painter, rect);
        }
    }
}

/// Kleines, blaues Tausch-Badge oben rechts im Bildrahmen (gegenüber dem
/// Orientierungs-Badge). Vector-Glyph statt Unicode, wie dort.
fn draw_swap_badge(painter: &egui::Painter, frame: EguiRect) {
    let Some(badge) = swap_badge_rect(frame) else {
        return;
    };
    painter.rect_filled(badge, 4.0, Color32::from_rgb(30, 120, 220));
    let inset = badge.width() * 0.22;
    let y = badge.center().y;
    let left = EguiRect::from_min_max(
        Pos2::new(badge.min.x + inset, y - 1.0),
        Pos2::new(badge.center().x - 1.0, y + 1.0),
    );
    let right = EguiRect::from_min_max(
        Pos2::new(badge.center().x + 1.0, y - 1.0),
        Pos2::new(badge.max.x - inset, y + 1.0),
    );
    for arrow in [left, right] {
        painter.rect_filled(arrow, 0.0, Color32::WHITE);
    }
    // Pfeilspitzen: zwei kurze, schräge Striche an den äußeren Enden.
    let tip = badge.width() * 0.16;
    for (x, direction) in [(badge.min.x + inset, 1.0), (badge.max.x - inset, -1.0)] {
        painter.line_segment(
            [Pos2::new(x, y), Pos2::new(x + direction * tip, y - tip)],
            Stroke::new(1.2_f32, Color32::WHITE),
        );
        painter.line_segment(
            [Pos2::new(x, y), Pos2::new(x + direction * tip, y + tip)],
            Stroke::new(1.2_f32, Color32::WHITE),
        );
    }
}

fn swap_badge_rect(frame: EguiRect) -> Option<EguiRect> {
    const INSET: f32 = 4.0;
    let side = 18.0_f32
        .min(frame.width() - 2.0 * INSET)
        .min(frame.height() - 2.0 * INSET);
    // Auf schmalen Rahmen würde das Badge das Orientierungs-Badge überdecken.
    if side < 8.0 || frame.width() < 60.0 {
        return None;
    }
    Some(EguiRect::from_min_size(
        Pos2::new(frame.max.x - INSET - side, frame.min.y + INSET),
        Vec2::splat(side),
    ))
}

/// Zeichnet das Bild über der Falz **wie ein normales Foto** (nicht-destruktiver
/// Crop-Viewport). Bewusst ohne Text-Overlay und ohne dauerhaften Rahmen
/// (Nutzerbeschluss 2026-12-04); die Hover-Markierung in `draw_spread` bleibt
/// als Interaktions-Feedback erhalten.
fn draw_band(
    ui: &Ui,
    span: &SpanPlacement,
    rect_mm: Rect,
    rect: EguiRect,
    ui_state: &UiState,
    previews: &PhotoPreviews<'_>,
) {
    let painter = ui.painter();
    let Some(preview) = previews.get(&span.photo_id) else {
        return;
    };
    let center = ui_state.shown_center(preview.crop_center, &span.photo_id);
    if let Some(texture) = ui_state.texture(&span.photo_id, preview.path) {
        let uv = positioned_crop_uv(rect_mm, preview.source_aspect, center);
        let uv_rect = EguiRect::from_min_max(
            Pos2::new(as_f32(uv.x), as_f32(uv.y)),
            Pos2::new(as_f32(uv.right()), as_f32(uv.bottom())),
        );
        painter.image(texture.id(), rect, uv_rect, Color32::WHITE);
    } else {
        painter.rect_filled(rect, 0.0, Color32::from_gray(205));
    }
    draw_orientation_badge(painter, rect, preview.orientation);
}

/// Kleines, kontrastreiches Ausrichtungs-Symbol oben links im Bildrahmen.
/// Alle Maße sind begrenzt durch den Rahmen; sehr kleine Slots bekommen kein
/// überstehendes Badge. Gezeichnet wird ausschließlich mit Vektoren, nicht mit
/// Unicode-Glyphen (die in eguis Standardschrift teilweise als Kästchen erscheinen).
fn draw_orientation_badge(painter: &egui::Painter, frame: EguiRect, orientation: ImageOrientation) {
    let Some(badge) = orientation_badge_rect(frame) else {
        return;
    };
    painter.rect_filled(badge, 4.0, Color32::from_black_alpha(155));
    let glyph = orientation_glyph_rect(badge, orientation);
    painter.rect_stroke(
        glyph,
        1.0,
        Stroke::new(1.25_f32, Color32::WHITE),
        egui::StrokeKind::Inside,
    );
}

fn orientation_badge_rect(frame: EguiRect) -> Option<EguiRect> {
    const INSET: f32 = 4.0;
    let side = 22.0_f32
        .min(frame.width() - 2.0 * INSET)
        .min(frame.height() - 2.0 * INSET);
    if side < 8.0 {
        return None;
    }
    Some(EguiRect::from_min_size(
        frame.min + Vec2::splat(INSET),
        Vec2::splat(side),
    ))
}

fn orientation_glyph_rect(badge: EguiRect, orientation: ImageOrientation) -> EguiRect {
    EguiRect::from_center_size(badge.center(), orientation.glyph_size(badge.width() / 22.0))
}

fn draw_blank(ui: &Ui, slot: EguiRect, label: &str) {
    let painter = ui.painter();
    painter.rect_filled(slot, 0.0, Color32::from_gray(235));
    painter.rect_stroke(
        slot,
        0.0,
        Stroke::new(1.0_f32, Color32::from_gray(160)),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(px: (u32, u32), exif_rot: u16) -> Photo {
        Photo {
            id: PhotoId::from_literal("orientation"),
            path: std::path::PathBuf::from("bild.jpg"),
            px,
            exif_rot,
            size: crate::kernel::model::PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        }
    }

    #[test]
    fn dragging_moves_the_image_with_the_pointer_not_the_frame() {
        let frame = EguiRect::from_min_size(Pos2::new(20.0, 30.0), Vec2::new(100.0, 50.0));
        let uv = crate::kernel::layout::cover_crop_uv(Rect::new(0.0, 0.0, 100.0, 50.0), 1.0);
        let mut drag = CropDrag::new(
            SectionId::from_literal("s"),
            PhotoId::from_literal("p"),
            Pos2::new(50.0, 50.0),
            frame,
            uv,
            CropCenter::default(),
        )
        .expect("bild hat vertikalen Crop-Spielraum");

        // 25 px nach rechts/unten ⇒ Bildinhalt folgt. Hier ist nur die
        // Höhe cropped: der Mittelpunkt wandert 0.25 nach oben, x bleibt mittig.
        let center = drag.center_at(Pos2::new(75.0, 75.0));
        assert!((center.x - 0.5).abs() < f64::from(f32::EPSILON));
        assert!((center.y - 0.25).abs() < f64::from(f32::EPSILON));

        drag.current = drag.center_at(Pos2::new(1000.0, -1000.0));
        assert!((drag.current.x - 0.5).abs() < f64::from(f32::EPSILON));
        assert!((drag.current.y - 0.75).abs() < f64::from(f32::EPSILON));
        assert!(!drag.targets(
            &SectionId::from_literal("other"),
            &PhotoId::from_literal("p")
        ));

        let mut next = CropDrag::new(
            SectionId::from_literal("s"),
            PhotoId::from_literal("p"),
            Pos2::new(50.0, 50.0),
            frame,
            uv,
            drag.current,
        )
        .expect("Crop bleibt verschiebbar");
        next.current = next.center_at(Pos2::new(50.0, 51.0));
        assert!(
            next.current.y < 0.75,
            "vom Rand aus darf der nächste Zug nicht in einer toten Zone hängen"
        );
    }

    #[test]
    fn frame_drag_converts_screen_pixels_to_page_millimetres() {
        let start = Rect::new(20.0, 30.0, 100.0, 50.0);
        let bounds = Rect::new(0.0, 0.0, 300.0, 200.0);
        let mut drag = FrameDrag::new(
            SectionId::from_literal("s"),
            PhotoId::from_literal("p"),
            FrameSpace::Page,
            ResizeHandle::Right,
            Pos2::new(120.0, 55.0),
            start,
            bounds,
            EguiRect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 200.0)),
            2.0,
            20.0,
            None,
        );
        drag.current = drag.rect_at(Pos2::new(170.0, 55.0));
        assert!((drag.current.x - start.x).abs() < f64::EPSILON);
        assert!((drag.current.h - start.h).abs() < f64::EPSILON);
        assert!((drag.current.w - 150.0).abs() < f64::EPSILON);
        let frame = drag.manual_frame();
        assert_eq!(frame.space, FrameSpace::Page);
        assert_eq!(frame.rect_mm, drag.current);
    }

    #[test]
    fn an_uncropped_image_cannot_start_a_crop_drag() {
        let frame = EguiRect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 50.0));
        let uv = crate::kernel::layout::cover_crop_uv(Rect::new(0.0, 0.0, 100.0, 50.0), 2.0);
        assert!(CropDrag::new(
            SectionId::from_literal("s"),
            PhotoId::from_literal("p"),
            Pos2::ZERO,
            frame,
            uv,
            CropCenter::default(),
        )
        .is_none());
    }

    #[test]
    fn orientation_uses_native_aspect_after_exif_rotation() {
        assert_eq!(
            ImageOrientation::from_photo(&photo((4000, 3000), 0)),
            ImageOrientation::Landscape
        );
        assert_eq!(
            ImageOrientation::from_photo(&photo((3000, 4000), 0)),
            ImageOrientation::Portrait
        );
        // Die Datei ist quer gespeichert, wird nach EXIF-Drehung aber hochkant angezeigt.
        assert_eq!(
            ImageOrientation::from_photo(&photo((4000, 3000), 6)),
            ImageOrientation::Portrait
        );
        assert_eq!(
            ImageOrientation::from_photo(&photo((3000, 4000), 90)),
            ImageOrientation::Landscape
        );
        assert_eq!(
            ImageOrientation::from_photo(&photo((1000, 1000), 0)),
            ImageOrientation::Square
        );
    }

    #[test]
    fn orientation_badge_stays_inside_its_photo_frame() {
        let frame = EguiRect::from_min_size(Pos2::new(30.0, 40.0), Vec2::new(120.0, 80.0));
        for orientation in [
            ImageOrientation::Portrait,
            ImageOrientation::Landscape,
            ImageOrientation::Square,
        ] {
            let badge = orientation_badge_rect(frame).expect("Badge passt in den Rahmen");
            assert!(frame.contains(badge.min) && frame.contains(badge.max));

            let glyph = orientation_glyph_rect(badge, orientation);
            assert!(badge.contains(glyph.min) && badge.contains(glyph.max));
            match orientation {
                ImageOrientation::Portrait => assert!(glyph.height() > glyph.width()),
                ImageOrientation::Landscape => assert!(glyph.width() > glyph.height()),
                ImageOrientation::Square => {
                    assert!((glyph.width() - glyph.height()).abs() < f32::EPSILON);
                }
            }
        }
    }

    #[test]
    fn very_small_frames_do_not_get_an_oversized_badge() {
        let frame = EguiRect::from_min_size(Pos2::ZERO, Vec2::new(10.0, 10.0));
        assert!(orientation_badge_rect(frame).is_none());
    }

    /// Das Tausch-Badge sitzt oben rechts, bleibt im Rahmen und überdeckt das
    /// Orientierungs-Badge nicht. Auf schmalen Rahmen gibt es keins.
    #[test]
    fn swap_badge_stays_top_right_inside_its_frame() {
        let frame = EguiRect::from_min_size(Pos2::new(30.0, 40.0), Vec2::new(120.0, 80.0));
        let badge = swap_badge_rect(frame).expect("Badge passt in den Rahmen");
        assert!(frame.contains(badge.min) && frame.contains(badge.max));
        let orientation = orientation_badge_rect(frame).expect("Orientierungs-Badge passt");
        assert!(!badge.intersects(orientation));
        assert!(badge.center().x > frame.center().x);
        assert!(badge.center().y < frame.center().y);

        let narrow = EguiRect::from_min_size(Pos2::ZERO, Vec2::new(40.0, 80.0));
        assert!(swap_badge_rect(narrow).is_none());
    }

    #[test]
    fn spread_fills_the_available_width_and_keeps_its_aspect() {
        let square = spread_size(1000.0, 1.0);
        assert!((square.x - 1000.0).abs() < f32::EPSILON);
        assert!((square.y - 500.0).abs() < f32::EPSILON);

        let portrait_page = spread_size(1000.0, 210.0 / 297.0);
        assert!((portrait_page.x - 1000.0).abs() < f32::EPSILON);
        assert!((portrait_page.y - 707.142_8).abs() < 0.001);
    }

    #[test]
    fn clear_image_cache_drops_pending_thumbnails_with_paths() {
        let mut ui = UiState::default();
        let id = PhotoId::from_literal("p");
        let path = std::path::PathBuf::from("a.jpg");
        let data = ThumbData {
            width: 1,
            height: 1,
            rgba: std::sync::Arc::new(vec![0; 4]),
        };
        ui.receive(id, path, data);
        assert_eq!(ui.pending_count(), 1);
        ui.clear_image_cache();
        assert_eq!(ui.pending_count(), 0);
    }
}
