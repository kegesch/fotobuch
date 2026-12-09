//! `LayoutPlan` ist der **einzige Vertrag** zwischen `layout`, `preview` und
//! `export_cewe` (AGENTS.md §3). Ein `PageLayout` ist genau ein Einzelblatt.

use serde::{Deserialize, Serialize};

use crate::kernel::model::{CropCenter, PhotoId, SectionId};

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
    let a = if source_aspect.is_finite() && source_aspect > f64::EPSILON {
        source_aspect
    } else {
        1.0
    };
    // `max`/`min` mit 1.0 = Orientierungsregel; der andere Operand = Kappe.
    // Die Kappe muss auf BEIDEN Seiten wirken, sonst kippt sie bei extremen
    // Aspekten zur 1.0-Grenze hin weg (siehe Dokumentation oben).
    let lower = if a > 1.0 {
        (a / FRAME_ASPECT_CAP).max(1.0)
    } else {
        a / FRAME_ASPECT_CAP
    };
    let upper = if a < 1.0 {
        (a * FRAME_ASPECT_CAP).min(1.0)
    } else {
        a * FRAME_ASPECT_CAP
    };
    (lower, upper)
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
}
