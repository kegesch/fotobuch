//! `LayoutPlan` ist der **einzige Vertrag** zwischen `layout`, `preview` und
//! `export_cewe` (AGENTS.md §3). Ein `PageLayout` ist genau ein Einzelblatt.

use serde::{Deserialize, Serialize};

use crate::kernel::model::{CropCenter, PhotoId, SectionId, Settings};

/// Achsenparalleles Rechteck in mm (Domain-Einheit).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    /// Neues Rechteck aus oberer linker Ecke und Größe.
    #[must_use]
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    /// Fläche in mm².
    #[must_use]
    pub const fn area(self) -> f64 {
        self.w * self.h
    }

    /// Rechte Kante.
    #[must_use]
    pub const fn right(self) -> f64 {
        self.x + self.w
    }

    /// Untere Kante.
    #[must_use]
    pub const fn bottom(self) -> f64 {
        self.y + self.h
    }

    /// Echtes Überlappen (Kante-an-Kante zählt nicht als Überlappung).
    #[must_use]
    pub fn overlaps(self, other: Self, eps: f64) -> bool {
        self.x < other.right() - eps
            && other.x < self.right() - eps
            && self.y < other.bottom() - eps
            && other.y < self.bottom() - eps
    }

    /// Sind alle vier Koordinaten endlich?
    #[must_use]
    pub const fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.w.is_finite() && self.h.is_finite()
    }

    /// Seitenverhältnis (Breite / Höhe), 1.0 bei degenerierter Höhe.
    #[must_use]
    pub fn aspect(self) -> f64 {
        if self.h.abs() < f64::EPSILON {
            return 1.0;
        }
        self.w / self.h
    }
}

/// Maximale relative Abweichung des Rahmen-Seitenverhältnisses vom nativen
/// Bildverhältnis (Beschluss 2026-12-06).
///
/// Ein Rahmen darf höchstens 1,5× flacher bzw. höher als das Original werden —
/// sonst entstehen die „sehr flachen", unbrauchbaren Ausschnitte aus dem
/// Nutzerbefund.
pub const FRAME_ASPECT_CAP: f64 = 1.5;

/// Erlaubtes Rahmen-Seitenverhältnis `f = w/h` (Beschluss 2026-12-06,
/// Kappe korrigiert 2026-12-06).
///
/// **Hart:** kein Orientierungswechsel — ein Querformatbild (`a > 1`) bekommt
/// nie einen Hochkant-Rahmen (`f ≥ 1`), ein Hochkantbild (`a < 1`) nie einen
/// Querformat-Rahmen (`f ≤ 1`); `1.0` (quadratisch) ist die Grenze. Ein
/// quadratisches Bild darf in beide Richtungen gedeckelt abweichen.
///
/// **Kappe:** zusätzlich `a / CAP ≤ f ≤ a · CAP`. Beide Regeln gelten
/// **gleichzeitig**: die `1.0`-Grenze darf die Kappe auf der zu ihr zeigenden
/// Seite nicht aufheben. Genau das war bis 2026-12-06 der Fehler — dort war
/// `lower`/`upper` auf dieser Seite einfach `1.0`, sodass ein 2:1-Bild einen
/// quadratischen Rahmen (`f = 1.0`, also `f/a = 0.5` ⇒ **50 % Crop**) bekam,
/// obwohl AGENTS.md §2 und L1.14 „höchstens 1,5× / ≤ 1/3" verlangen.
///
/// Damit gilt für **jedes** `a`: `min(f/a, a/f) ≥ 1/CAP`, der sichtbare
/// Bildanteil beträgt also mindestens `2/3` und der Crop-Verlust höchstens
/// `1/3`. Weiche Kosten im Solver halten den Crop darüber hinaus möglichst
/// klein.
///
/// Das ist Teil des `LayoutPlan`-Vertrags: `layout`, `preview` und
/// `export_cewe` lesen dieselben `rect_mm`; die Grenze gilt für jeden Rahmen.
#[must_use]
pub fn frame_aspect_bounds(source_aspect: f64) -> (f64, f64) {
    frame_aspect_bounds_with_cap(source_aspect, FRAME_ASPECT_CAP)
}

/// AR-Grenzen für **manuell** gezogene Rahmen (Beschluss 2026-12-13,
/// ausdrückliche Nutzer-Freigabe).
///
/// Nur die Orientierungsregel ist hart, es gibt **keine** Crop-Kappe.
/// `Settings.max_aspect_factor` gilt ausschließlich
/// für das Auto-Layout; der Nutzer darf einen Rahmen manuell beliebig flach
/// oder hoch ziehen. Der `<cutout>` bleibt auch dabei nicht-destruktiv und
/// verschiebbar (SPEC-11/19), die Bilddaten bleiben vollständig.
///
/// Quadratische Bilder (`a ≈ 1`) dürfen in beide Richtungen verändert werden.
#[must_use]
pub fn manual_frame_aspect_bounds(source_aspect: f64) -> (f64, f64) {
    if !source_aspect.is_finite() || source_aspect <= f64::EPSILON {
        return (0.0, f64::INFINITY);
    }
    if source_aspect > 1.0 {
        (1.0, f64::INFINITY)
    } else if source_aspect < 1.0 {
        (0.0, 1.0)
    } else {
        (0.0, f64::INFINITY)
    }
}

/// Klemmt einen konfigurierten Crop-Limit in den gültigen Bereich.
///
/// Werte `< 1.0` sind sinnlos (die Kappe wäre enger als das native Maß) und
/// werden auf `1.0` geklemmt — das ist die strengste zulässige Einstellung
/// (kein Crop). Nicht-endliche Werte (`NaN`, `Infinity`) fallen auf den
/// dokumentierten Standard `FRAME_ASPECT_CAP` zurück.
#[must_use]
pub const fn sanitize_aspect_cap(cap: f64) -> f64 {
    if cap.is_finite() {
        cap.max(1.0)
    } else {
        FRAME_ASPECT_CAP
    }
}

/// Wie `frame_aspect_bounds`, aber mit frei wählbarem Crop-Limit `cap`.
///
/// `cap` wird über [`sanitize_aspect_cap`] bereinigt; danach gelten exakt
/// dieselben zwei harten Regeln: kein Orientierungswechsel (`1.0`-Grenze) und
/// die Kappe `a / cap ≤ f ≤ a · cap` auf **beiden** Seiten. Die Kappe darf
/// niemals durch die Orientierungsregel aufgehoben werden (Dokumentation
/// oberhalb). Bei `cap = 1.0` ist `f = a` exakt, bei höheren Werten wächst der
/// maximal mögliche Crop auf `1 - 1/cap`.
#[must_use]
pub fn frame_aspect_bounds_with_cap(source_aspect: f64, cap: f64) -> (f64, f64) {
    let a = if source_aspect.is_finite() && source_aspect > f64::EPSILON {
        source_aspect
    } else {
        1.0
    };
    let cap = sanitize_aspect_cap(cap);
    // `max`/`min` mit 1.0 = Orientierungsregel; der andere Operand = Kappe.
    // Die Kappe muss auf BEIDEN Seiten wirken, sonst kippt sie bei extremen
    // Aspekten zur 1.0-Grenze hin weg (siehe Dokumentation oben).
    let lower = if a > 1.0 { (a / cap).max(1.0) } else { a / cap };
    let upper = if a < 1.0 { (a * cap).min(1.0) } else { a * cap };
    (lower, upper)
}

/// Kante oder Ecke eines Bildrahmens, an der gezogen wird.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResizeHandle {
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl ResizeHandle {
    /// Bewegt dieser Griff die linke oder rechte Kante?
    #[must_use]
    pub const fn moves_horizontally(self) -> bool {
        matches!(
            self,
            Self::Left
                | Self::Right
                | Self::TopLeft
                | Self::TopRight
                | Self::BottomLeft
                | Self::BottomRight
        )
    }

    /// Bewegt dieser Griff die obere oder untere Kante?
    #[must_use]
    pub const fn moves_vertically(self) -> bool {
        matches!(
            self,
            Self::Top
                | Self::Bottom
                | Self::TopLeft
                | Self::TopRight
                | Self::BottomLeft
                | Self::BottomRight
        )
    }

    /// Ecken halten das aktuelle Rahmen-Seitenverhältnis fest.
    #[must_use]
    pub const fn is_corner(self) -> bool {
        self.moves_horizontally() && self.moves_vertically()
    }

    /// Bewegt dieser Griff die linke Kante (also den linken Ankerpunkt)?
    #[must_use]
    pub const fn moves_left(self) -> bool {
        matches!(self, Self::Left | Self::TopLeft | Self::BottomLeft)
    }

    /// Bewegt dieser Griff die obere Kante (also den oberen Ankerpunkt)?
    #[must_use]
    pub const fn moves_top(self) -> bool {
        matches!(self, Self::Top | Self::TopLeft | Self::TopRight)
    }
}

/// Sicherheitsabstand der Falz, damit ein Streifen sie strikt kreuzt.
pub const FOLD_CROSSING_EPS_MM: f64 = 1e-6;

/// Zieht einen Rahmen an einer Kante/Ecke. Alle Koordinaten sind in derselben
/// Einheit (Domain: mm); `pointer` ist der Zeiger in diesem Koordinatensystem.
///
/// Die gegenüberliegende Kante bleibt Anker. Seiten verändern nur eine
/// Ausdehnung, Ecken skalieren proportional und halten damit den Crop-Ausschnitt
/// in seiner Form. `manual_frame_aspect_bounds` gilt hier: nur der
/// Orientierungswechsel ist hart, die Crop-Kappe des Auto-Layouts betrifft
/// manuelle Züge **nicht** (Beschluss 2026-12-13).
#[must_use]
pub fn resize_frame(
    start: Rect,
    handle: ResizeHandle,
    pointer: (f64, f64),
    bounds: Rect,
    source_aspect: f64,
    min_size: f64,
    fold_x: Option<f64>,
) -> Rect {
    if !start.is_finite()
        || !bounds.is_finite()
        || !pointer.0.is_finite()
        || !pointer.1.is_finite()
        || start.w <= 0.0
        || start.h <= 0.0
        || bounds.w <= 0.0
        || bounds.h <= 0.0
    {
        return start;
    }
    let min_size = min_size.max(f64::EPSILON).min(bounds.w).min(bounds.h);
    let (lower_aspect, upper_aspect) = manual_frame_aspect_bounds(source_aspect);

    if handle.is_corner() {
        let anchor_x = if handle.moves_left() {
            start.right()
        } else {
            start.x
        };
        let anchor_y = if handle.moves_top() {
            start.bottom()
        } else {
            start.y
        };
        let dx = if handle.moves_left() {
            anchor_x - pointer.0
        } else {
            pointer.0 - anchor_x
        };
        let dy = if handle.moves_top() {
            anchor_y - pointer.1
        } else {
            pointer.1 - anchor_y
        };
        let sx = dx / start.w;
        let sy = dy / start.h;
        let mut scale = if sx.abs() >= sy.abs() { sx } else { sy };
        let max_w = if handle.moves_left() {
            anchor_x - bounds.x
        } else {
            bounds.right() - anchor_x
        };
        let max_h = if handle.moves_top() {
            anchor_y - bounds.y
        } else {
            bounds.bottom() - anchor_y
        };
        let mut min_w = min_size;
        if let Some(fold) = fold_x {
            min_w = min_w.max(if handle.moves_left() {
                anchor_x - fold + FOLD_CROSSING_EPS_MM
            } else {
                fold - anchor_x + FOLD_CROSSING_EPS_MM
            });
        }
        let min_scale = (min_w / start.w).max(min_size / start.h);
        let max_scale = (max_w / start.w).min(max_h / start.h);
        scale = scale.clamp(min_scale.min(max_scale), max_scale);
        let w = start.w * scale;
        let h = start.h * scale;
        let x = if handle.moves_left() {
            anchor_x - w
        } else {
            anchor_x
        };
        let y = if handle.moves_top() {
            anchor_y - h
        } else {
            anchor_y
        };
        return Rect::new(x, y, w, h);
    }

    if handle.moves_horizontally() {
        let h = start.h;
        let ar_min = lower_aspect * h;
        let ar_max = upper_aspect * h;
        if handle.moves_left() {
            let anchor = start.right();
            let mut min_w = min_size.max(ar_min);
            if let Some(fold) = fold_x {
                min_w = min_w.max(anchor - fold + FOLD_CROSSING_EPS_MM);
            }
            let max_w = (anchor - bounds.x).min(ar_max);
            let w = (anchor - pointer.0).clamp(min_w.min(max_w), max_w);
            return Rect::new(anchor - w, start.y, w, h);
        }
        let anchor = start.x;
        let mut min_w = min_size.max(ar_min);
        if let Some(fold) = fold_x {
            min_w = min_w.max(fold - anchor + FOLD_CROSSING_EPS_MM);
        }
        let max_w = (bounds.right() - anchor).min(ar_max);
        let w = (pointer.0 - anchor).clamp(min_w.min(max_w), max_w);
        return Rect::new(anchor, start.y, w, h);
    }

    let w = start.w;
    let ar_min = w / upper_aspect;
    let ar_max = w / lower_aspect;
    if handle.moves_top() {
        let anchor = start.bottom();
        let min_h = min_size.max(ar_min);
        let max_h = (anchor - bounds.y).min(ar_max);
        let h = (anchor - pointer.1).clamp(min_h.min(max_h), max_h);
        return Rect::new(start.x, anchor - h, w, h);
    }
    let anchor = start.y;
    let min_h = min_size.max(ar_min);
    let max_h = (bounds.bottom() - anchor).min(ar_max);
    let h = (pointer.1 - anchor).clamp(min_h.min(max_h), max_h);
    Rect::new(start.x, anchor, w, h)
}

/// Klemmt einen gespeicherten/manuellen Rahmen in die Nutzfläche und die
/// harten AR-Grenzen.
///
/// `None` bedeutet: kein gültiger Rahmen (das Auto-Layout übernimmt). Bei einem
/// Streifen sorgt `fold_x` dafür, dass die Falz weiterhin innerhalb des Bildes liegt.
#[must_use]
pub fn fit_frame(
    rect: Rect,
    bounds: Rect,
    source_aspect: f64,
    min_size: f64,
    fold_x: Option<f64>,
) -> Option<Rect> {
    if !rect.is_finite()
        || !bounds.is_finite()
        || rect.w <= 0.0
        || rect.h <= 0.0
        || bounds.w <= 0.0
        || bounds.h <= 0.0
    {
        return None;
    }
    let min_size = min_size.max(f64::EPSILON).min(bounds.w).min(bounds.h);
    let (lower_aspect, upper_aspect) = manual_frame_aspect_bounds(source_aspect);
    let mut w = rect.w.clamp(min_size, bounds.w);
    let mut h = rect.h.clamp(min_size, bounds.h);
    if w / h < lower_aspect {
        // Lieber die Breite erhöhen; reicht die Seite nicht her, die Höhe
        // kürzen. Bei `upper = ∞` (Manual-Querformat) wäre die obsolete
        // Rückrechnung über `w/upper = 0` falsch (Rahmen wurde 20 mm hoch).
        let needed_w = lower_aspect * h;
        if needed_w <= bounds.w {
            w = needed_w.max(min_size);
        } else {
            h = (w / lower_aspect).max(min_size).min(bounds.h);
        }
    } else if w / h > upper_aspect {
        let needed_h = w / upper_aspect;
        if needed_h <= bounds.h {
            h = needed_h.max(min_size);
        } else {
            w = (h * upper_aspect).max(min_size).min(bounds.w);
        }
    }
    if w < min_size - f64::EPSILON
        || h < min_size - f64::EPSILON
        || w / h < lower_aspect - f64::EPSILON
        || w / h > upper_aspect + f64::EPSILON
    {
        return None;
    }
    let mut x = rect.x.clamp(bounds.x, bounds.right() - w);
    let y = rect.y.clamp(bounds.y, bounds.bottom() - h);
    if let Some(fold) = fold_x {
        if !fold.is_finite() || fold <= bounds.x || fold >= bounds.right() {
            return None;
        }
        let min_x = (fold - w + FOLD_CROSSING_EPS_MM).max(bounds.x);
        let max_x = (fold - FOLD_CROSSING_EPS_MM).min(bounds.right() - w);
        if min_x > max_x {
            return None;
        }
        x = x.clamp(min_x, max_x);
    }
    Some(Rect::new(x, y, w, h))
}

/// Zentrierter „Cover"-Crop als normiertes UV-Rechteck (0..1, nicht mm).
///
/// Der sichtbare Ausschnitt des Quellbilds füllt den Rahmen (`rect`) ohne
/// Strecken. Kein destruktives Cropping: die Bilddaten bleiben vollständig,
/// nur der `<cutout>`-Viewport (SPEC-11) wird gesetzt und bleibt in dm
/// verschiebbar. `source_aspect` = Breite/Höhe des (EXIF-korrigierten)
/// Quellbilds.
///
/// Das ist eine reine Funktion des `LayoutPlan`-Vertrags: `preview` und
/// `export_cewe` lesen beide dasselbe `rect_mm` und leiten denselben
/// Ausschnitt ab — kein zweites Layout-Modell (AGENTS.md §3.5).
#[must_use]
pub fn cover_crop_uv(rect: Rect, source_aspect: f64) -> Rect {
    positioned_crop_uv(rect, source_aspect, CropCenter::default())
}

/// Wie `cover_crop_uv`, aber mit wählbarem Bildmittelpunkt (SPEC-19).
///
/// Die **Größe** des Ausschnitts bleibt exakt dieselbe; nur seine Lage ändert
/// sich. Der Mittelpunkt wird an den Rand des möglichen Ausschnitts geklemmt,
/// sodass nie Bildränder außerhalb des Rahmens sichtbar werden. Ein zentrierter
/// Aufruf liefert denselben Ausschnitt wie das bisherige `cover_crop_uv`.
#[must_use]
pub fn positioned_crop_uv(rect: Rect, source_aspect: f64, center: CropCenter) -> Rect {
    let frame_aspect = rect.aspect();
    if !frame_aspect.is_finite()
        || !source_aspect.is_finite()
        || frame_aspect <= f64::EPSILON
        || source_aspect <= f64::EPSILON
    {
        return Rect::new(0.0, 0.0, 1.0, 1.0);
    }
    let (w, h) = if frame_aspect >= source_aspect {
        // Rahmen breiter als das Bild ⇒ oben/unten beschneiden.
        (1.0, (source_aspect / frame_aspect).min(1.0))
    } else {
        // Rahmen schmaler ⇒ links/rechts beschneiden.
        ((frame_aspect / source_aspect).min(1.0), 1.0)
    };
    let center = center.normalized();
    let x = (center.x - w / 2.0).clamp(0.0, 1.0 - w);
    let y = (center.y - h / 2.0).clamp(0.0, 1.0 - h);
    Rect::new(x, y, w, h)
}

/// Ein platziertes Foto: Rahmen auf dem Blatt.
///
/// `rect_mm` beschreibt den **Rahmen**; der sichtbare Bildausschnitt ergibt
/// sich über `positioned_crop_uv` mit `Photo.crop_center`
/// (nicht-destruktiver `<cutout>`, SPEC-11/19).
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PlacedPhoto {
    pub photo_id: PhotoId,
    pub rect_mm: Rect,
}

/// Paart die Einzelblätter eines `LayoutPlan` zu **Doppelseiten** (SPEC-08).
///
/// Rückgabe: 0-basierte Indizes in `LayoutPlan.pages` pro Spread,
/// `(links, rechts)`. `None` = leere Innenseite des Umschlags bzw. leere
/// letzte Innenseite. **Seite 1 (Index 0) ist eine einzelne rechte Seite**,
/// danach folgen `(2,3), (4,5), …`; eine verbleibende letzte gerade Seite
/// steht allein links. Die Paarung ist **global** (über alle Sektionen
/// hinweg), damit ein Spread auch eine Sektionsgrenze überschreiten kann.
/// Einzige Quelle der Wahrheit für `layout`, `preview` und `export_cewe`.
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

/// Nutzbares Rechteck eines Einzelblatts (SPEC-08).
///
/// `page_index` ist die **globale, 1-basierte** Seitenzahl über alle Sektionen.
/// Seite 1 ist eine rechte Seite (Falz links), gerade Seiten sind linke Seiten
/// (Falz rechts). Diese eine Geometrie benutzen Solver, Preview und manuelle
/// Rahmen-Korrektur.
#[must_use]
pub fn usable_rect(settings: &Settings, page_index: u16) -> Rect {
    let margin = settings.margin_mm.max(0.0);
    let gutter = settings.gutter_mm.max(0.0);
    let mut x = margin;
    let mut width = settings.page_width_mm - 2.0 * margin;
    if page_index % 2 == 1 {
        x += gutter;
    }
    width -= gutter;
    let height = settings.page_height_mm - 2.0 * margin;
    Rect::new(x, margin, width.max(1.0), height.max(1.0))
}

/// Ein als „über die Seitenmitte spannend" markiertes Foto als Streifen.
///
/// `rect_mm` liegt im **Spread-Koordinatensystem** (x: `0 … 2·page_width_mm`,
/// Falz bei `page_width_mm`; y: `0 … page_height_mm`) und überschreitet die
/// Falz (`x < W < right()`).
///
/// Gehört zum `LayoutPlan`-Vertrag: `preview` zeichnet den Streifen über beide
/// Blätter, `export_cewe` legt ihn auf den Carrier des Spreads (alle Areas
/// einer Doppelseite liegen auf dem geraden `pagenr`, SPEC-08) — ohne ein
/// zweites Layout-Modell (AGENTS.md §3.5).
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SpanPlacement {
    pub photo_id: PhotoId,
    pub section_id: SectionId,
    pub spread_index: usize,
    pub rect_mm: Rect,
}

/// Ein Einzelblatt.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PageLayout {
    pub section_id: SectionId,
    /// **Globale, 1-basierte** Seitenzahl über alle Sektionen (SPEC-08).
    /// Bestimmt die Gutter-Seite (`usable_rect`) und die Spread-Paarung.
    pub page_index: u16,
    pub areas: Vec<PlacedPhoto>,
    /// Vom Padding erzeugte Leerseite (enthält keine Areas).
    pub empty: bool,
}

impl PageLayout {
    /// Neues (zunächst leeres) Einzelblatt.
    #[must_use]
    pub const fn new(section_id: SectionId, page_index: u16) -> Self {
        Self {
            section_id,
            page_index,
            areas: Vec::new(),
            empty: false,
        }
    }
}

/// Ergebnis der Layout-Engine, gelesen von Preview und Export.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct LayoutPlan {
    pub pages: Vec<PageLayout>,
    /// Streifen über die Falz (M4). Leer, solange kein Foto `span=true` hat;
    /// `skip_serializing_if` hält den Golden-Snapshot bytegleich.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<SpanPlacement>,
}

impl LayoutPlan {
    /// Gesamtzahl der platzierten Fotos.
    #[must_use]
    pub fn photo_count(&self) -> usize {
        self.pages.iter().map(|page| page.areas.len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlap_uses_epsilon() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(10.0, 0.0, 10.0, 10.0);
        assert!(!a.overlaps(b, 1e-6));
        let c = Rect::new(9.0, 0.0, 10.0, 10.0);
        assert!(a.overlaps(c, 1e-6));
    }

    #[test]
    fn landscape_frame_never_becomes_portrait() {
        // 4:3 ⇒ nie schmaler als quadratisch, hoechstens 1,5x flacher.
        let (lo, hi) = frame_aspect_bounds(4.0 / 3.0);
        assert!((lo - 1.0).abs() < 1e-9);
        assert!((hi - 2.0).abs() < 1e-9);
        // 3:1 ⇒ die Kappe greift AUCH zur 1.0-Grenze hin: f >= a/1.5 = 2.0.
        // Vor der Korrektur war hier lo = 1.0 (50 % Crop erlaubt).
        let (lo, hi) = frame_aspect_bounds(3.0);
        assert!((lo - 2.0).abs() < 1e-9);
        assert!((hi - 4.5).abs() < 1e-9);
    }

    #[test]
    fn portrait_frame_never_becomes_landscape() {
        // 1:2 ⇒ nie breiter als 0.75 (= 1,5 x 0.5), hoechstens 1,5x hoeher.
        // Vor der Korrektur war hier hi = 1.0 (50 % Crop erlaubt).
        let (lo, hi) = frame_aspect_bounds(0.5);
        assert!((lo - 1.0 / 3.0).abs() < 1e-9);
        assert!((hi - 0.75).abs() < 1e-9);
    }

    /// Die Kappe gilt jetzt für **jedes** Seitenverhältnis: an beiden
    /// Intervall-Endpunkten bleibt mindestens `1/CAP` des Bildes sichtbar.
    #[test]
    fn cap_limits_crop_loss_to_one_third_for_every_aspect() {
        let min_visible = 1.0 / FRAME_ASPECT_CAP;
        for a in [0.25, 0.5, 0.9, 1.0, 1.1, 4.0 / 3.0, 2.0, 3.0, 8.0] {
            let (lo, hi) = frame_aspect_bounds(a);
            assert!(lo <= hi, "leeres Intervall bei a={a}: {lo}..{hi}");
            let visible = |f: f64| (f / a).min(a / f);
            assert!(
                visible(lo) >= min_visible - 1e-9,
                "a={a}: untere Grenze {lo} schneidet zu viel weg"
            );
            assert!(
                visible(hi) >= min_visible - 1e-9,
                "a={a}: obere Grenze {hi} schneidet zu viel weg"
            );
        }
    }

    #[test]
    fn square_frame_stays_capped_on_both_sides() {
        let (lo, hi) = frame_aspect_bounds(1.0);
        assert!((lo - 1.0 / 1.5).abs() < 1e-9);
        assert!((hi - 1.5).abs() < 1e-9);
    }

    #[test]
    fn cap_one_forces_the_native_aspect_without_crop() {
        for a in [0.5, 1.0, 4.0 / 3.0, 2.0] {
            let (lo, hi) = frame_aspect_bounds_with_cap(a, 1.0);
            assert!((lo - a).abs() < 1e-9 && (hi - a).abs() < 1e-9);
        }
    }

    #[test]
    fn default_cap_matches_the_plain_function() {
        for a in [0.25, 0.5, 0.9, 1.0, 4.0 / 3.0, 2.0, 3.0, 8.0] {
            assert_eq!(frame_aspect_bounds(a), frame_aspect_bounds_with_cap(a, 1.5));
        }
    }

    #[test]
    fn larger_cap_widens_the_interval_but_not_the_orientation() {
        let (lo, hi) = frame_aspect_bounds_with_cap(2.0, 3.0);
        // Querformat: die 1.0-Orientierungsgrenze schneidet die Kappe ab.
        assert!((lo - 1.0).abs() < 1e-9);
        assert!((hi - 6.0).abs() < 1e-9);
        let (lo, hi) = frame_aspect_bounds_with_cap(0.5, 3.0);
        assert!((lo - 0.5 / 3.0).abs() < 1e-9);
        // Hochkant bleibt Hochkant: die 1.0-Grenze schneidet die Kappe ab.
        assert!((hi - 1.0).abs() < 1e-9);
    }

    #[test]
    fn configurable_cap_limits_crop_on_both_sides_for_every_aspect() {
        for cap in [1.0, 1.5, 2.0, 3.0] {
            for a in [0.25, 0.5, 0.9, 1.0, 1.1, 4.0 / 3.0, 2.0, 3.0, 8.0] {
                let (lo, hi) = frame_aspect_bounds_with_cap(a, cap);
                assert!(lo <= hi, "leeres Intervall bei a={a}, cap={cap}");
                let visible = |f: f64| (f / a).min(a / f);
                assert!(
                    visible(lo) >= 1.0 / cap - 1e-9,
                    "a={a}, cap={cap}: untere Grenze {lo} schneidet zu viel weg"
                );
                assert!(
                    visible(hi) >= 1.0 / cap - 1e-9,
                    "a={a}, cap={cap}: obere Grenze {hi} schneidet zu viel weg"
                );
            }
        }
    }

    #[test]
    fn manual_frames_have_no_crop_cap_but_keep_the_orientation_rule() {
        assert_eq!(manual_frame_aspect_bounds(2.0), (1.0, f64::INFINITY));
        assert_eq!(manual_frame_aspect_bounds(0.5), (0.0, 1.0));
        let bounds = Rect::new(0.0, 0.0, 600.0, 200.0);
        let start = Rect::new(10.0, 10.0, 100.0, 50.0);
        // Querformat darf manuell extrem flach gezogen werden (hier ~9,8:1).
        let wide = resize_frame(
            start,
            ResizeHandle::Right,
            (500.0, 10.0),
            bounds,
            2.0,
            1.0,
            None,
        );
        assert!(wide.aspect() > 3.0, "manuell gibt es keine 1,5x-Kappe");
        // Aber nie in die andere Orientierung.
        let flipped = resize_frame(
            start,
            ResizeHandle::Bottom,
            (10.0, 500.0),
            bounds,
            2.0,
            1.0,
            None,
        );
        assert!(flipped.aspect() >= 1.0 - 1e-9, "Orientierung bleibt hart");
        let extreme = fit_frame(Rect::new(10.0, 10.0, 300.0, 30.0), bounds, 2.0, 1.0, None)
            .expect("extremer manueller Rahmen bleibt erhalten");
        assert!((extreme.aspect() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn invalid_caps_fall_back_to_strict_or_default() {
        assert!((sanitize_aspect_cap(0.5) - 1.0).abs() < 1e-9);
        assert!((sanitize_aspect_cap(f64::NAN) - FRAME_ASPECT_CAP).abs() < 1e-9);
        assert!((sanitize_aspect_cap(f64::INFINITY) - FRAME_ASPECT_CAP).abs() < 1e-9);
        assert_eq!(
            frame_aspect_bounds_with_cap(2.0, 0.5),
            frame_aspect_bounds_with_cap(2.0, 1.0)
        );
        assert_eq!(
            frame_aspect_bounds_with_cap(2.0, f64::NAN),
            frame_aspect_bounds(2.0)
        );
    }

    #[test]
    fn crop_is_identity_for_matching_aspect() {
        let uv = cover_crop_uv(Rect::new(0.0, 0.0, 40.0, 30.0), 4.0 / 3.0);
        assert!((uv.x).abs() < 1e-9 && (uv.y).abs() < 1e-9);
        assert!((uv.w - 1.0).abs() < 1e-9 && (uv.h - 1.0).abs() < 1e-9);
    }

    #[test]
    fn wider_frame_cuts_top_and_bottom_without_stretching() {
        // Rahmen 2:1, Quelle 1:1 ⇒ volle Breite, halbe Höhe, mittig.
        let uv = cover_crop_uv(Rect::new(0.0, 0.0, 100.0, 50.0), 1.0);
        assert!((uv.w - 1.0).abs() < 1e-9);
        assert!((uv.h - 0.5).abs() < 1e-9);
        assert!((uv.y - 0.25).abs() < 1e-9);
        // Der Ausschnitt hat exakt das Rahmen-Verhältnis ⇒ kein Strecken.
        assert!(((uv.w / uv.h) - 2.0).abs() < 1e-9);
    }

    #[test]
    fn narrower_frame_cuts_left_and_right_without_stretching() {
        // Rahmen 1:2, Quelle 1:1 ⇒ volle Höhe, halbe Breite, mittig.
        let uv = cover_crop_uv(Rect::new(0.0, 0.0, 50.0, 100.0), 1.0);
        assert!((uv.h - 1.0).abs() < 1e-9);
        assert!((uv.w - 0.5).abs() < 1e-9);
        assert!((uv.x - 0.25).abs() < 1e-9);
        assert!(((uv.w / uv.h) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn moved_crop_center_changes_only_the_viewport_position() {
        let frame = Rect::new(0.0, 0.0, 100.0, 50.0);
        let centered = cover_crop_uv(frame, 1.0);
        let top_left = positioned_crop_uv(frame, 1.0, CropCenter::new(0.0, 0.0));
        let bottom_right = positioned_crop_uv(frame, 1.0, CropCenter::new(1.0, 1.0));

        assert!((centered.w - top_left.w).abs() < 1e-9);
        assert!((centered.h - top_left.h).abs() < 1e-9);
        assert!((top_left.x).abs() < 1e-9 && (top_left.y).abs() < 1e-9);
        assert!(
            (bottom_right.x).abs() < 1e-9,
            "volle Breite ⇒ kein horizontaler Spielraum"
        );
        assert!((bottom_right.y - 0.5).abs() < 1e-9);
        assert!(((bottom_right.w / bottom_right.h) - frame.aspect()).abs() < 1e-9);
    }

    #[test]
    fn invalid_crop_center_falls_back_to_the_centered_viewport() {
        let frame = Rect::new(0.0, 0.0, 50.0, 100.0);
        let centered = cover_crop_uv(frame, 1.0);
        for center in [
            CropCenter::new(f64::NAN, f64::INFINITY),
            CropCenter::new(f64::NEG_INFINITY, f64::NAN),
        ] {
            let uv = positioned_crop_uv(frame, 1.0, center);
            assert!((uv.x - centered.x).abs() < 1e-9);
            assert!((uv.y - centered.y).abs() < 1e-9);
        }
    }

    #[test]
    fn spreads_start_with_a_single_right_page() {
        // SPEC-08: Seite 1 allein rechts, dann (2,3), (4,5), … .
        assert_eq!(spread_indices(0), Vec::new());
        assert_eq!(spread_indices(1), vec![(None, Some(0))]);
        assert_eq!(
            spread_indices(5),
            vec![(None, Some(0)), (Some(1), Some(2)), (Some(3), Some(4))]
        );
        assert_eq!(
            spread_indices(6),
            vec![
                (None, Some(0)),
                (Some(1), Some(2)),
                (Some(3), Some(4)),
                (Some(5), None),
            ]
        );
    }

    #[test]
    fn side_drag_changes_one_dimension_and_keeps_the_opposite_anchor() {
        let start = Rect::new(20.0, 30.0, 100.0, 50.0);
        let bounds = Rect::new(0.0, 0.0, 300.0, 200.0);
        let resized = resize_frame(
            start,
            ResizeHandle::Right,
            (150.0, 80.0),
            bounds,
            2.0,
            20.0,
            None,
        );
        assert!((resized.x - start.x).abs() < 1e-9);
        assert!((resized.y - start.y).abs() < 1e-9);
        assert!((resized.h - start.h).abs() < 1e-9);
        assert!((resized.w - 130.0).abs() < 1e-9);
    }

    #[test]
    fn side_drag_has_no_crop_cap_but_keeps_the_orientation() {
        let start = Rect::new(20.0, 30.0, 100.0, 50.0);
        let bounds = Rect::new(0.0, 0.0, 300.0, 200.0);
        let wide = resize_frame(
            start,
            ResizeHandle::Right,
            (1000.0, 30.0),
            bounds,
            2.0,
            20.0,
            None,
        );
        // Manuell darf ein Querformat beliebig flach werden (hier 280/50).
        assert!((wide.aspect() - 5.6).abs() < 1e-9);
        let tall = resize_frame(
            start,
            ResizeHandle::Bottom,
            (20.0, 1000.0),
            bounds,
            2.0,
            20.0,
            None,
        );
        // Aber niemals hochkant werden.
        assert!((tall.aspect() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn corner_drag_scales_proportionally_and_stays_inside_bounds() {
        let start = Rect::new(20.0, 30.0, 100.0, 50.0);
        let bounds = Rect::new(0.0, 0.0, 300.0, 200.0);
        let scaled = resize_frame(
            start,
            ResizeHandle::BottomRight,
            (180.0, 110.0),
            bounds,
            2.0,
            20.0,
            None,
        );
        assert!((scaled.w - 160.0).abs() < 1e-9);
        assert!((scaled.h - 80.0).abs() < 1e-9);
        let clamped = resize_frame(
            start,
            ResizeHandle::BottomRight,
            (1000.0, 1000.0),
            bounds,
            2.0,
            20.0,
            None,
        );
        assert!(clamped.right() <= bounds.right() + 1e-9);
        assert!(clamped.bottom() <= bounds.bottom() + 1e-9);
        assert!((clamped.aspect() - start.aspect()).abs() < 1e-9);
    }

    #[test]
    fn span_handle_never_drags_the_frame_across_the_fold() {
        let start = Rect::new(150.0, 20.0, 120.0, 60.0);
        let bounds = Rect::new(10.0, 10.0, 400.0, 180.0);
        let resized = resize_frame(
            start,
            ResizeHandle::Left,
            (500.0, 50.0),
            bounds,
            2.0,
            20.0,
            Some(210.0),
        );
        assert!(resized.x < 210.0 && resized.right() > 210.0);
    }

    #[test]
    fn fit_frame_clamps_oversized_portrait_without_leaving_the_page() {
        let bounds = Rect::new(10.0, 10.0, 100.0, 100.0);
        let fitted = fit_frame(
            Rect::new(-50.0, -50.0, 500.0, 500.0),
            bounds,
            0.5,
            20.0,
            None,
        )
        .expect("portrait frame bleibt auf der Seite");
        assert!(fitted.x >= bounds.x && fitted.y >= bounds.y);
        assert!(fitted.right() <= bounds.right() && fitted.bottom() <= bounds.bottom());
        // Ohne Crop-Kappe darf das manuelle Rahmen-Rechteck quadratisch
        // werden; die Orientierungsgrenze (≤ 1.0 bei Hochformat) gilt weiter.
        assert!(fitted.aspect() <= 1.0 + 1e-9);
    }
}
