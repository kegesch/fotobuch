//! `LayoutPlan` ist der **einzige Vertrag** zwischen `layout`, `preview` und
//! `export_cewe` (AGENTS.md §3). Ein `PageLayout` ist genau ein Einzelblatt.

use serde::{Deserialize, Serialize};

use crate::kernel::model::{PhotoId, SectionId};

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
    let frame_aspect = rect.aspect();
    if !frame_aspect.is_finite()
        || !source_aspect.is_finite()
        || frame_aspect <= f64::EPSILON
        || source_aspect <= f64::EPSILON
    {
        return Rect::new(0.0, 0.0, 1.0, 1.0);
    }
    if frame_aspect >= source_aspect {
        // Rahmen breiter als das Bild ⇒ oben/unten mittig beschneiden.
        let h = (source_aspect / frame_aspect).min(1.0);
        Rect::new(0.0, (1.0 - h) / 2.0, 1.0, h)
    } else {
        // Rahmen schmaler ⇒ links/rechts mittig beschneiden.
        let w = (frame_aspect / source_aspect).min(1.0);
        Rect::new((1.0 - w) / 2.0, 0.0, w, 1.0)
    }
}

/// Ein platziertes Foto: Rahmen auf dem Blatt. `rect_mm` beschreibt den
/// **Rahmen**; der sichtbare Bildausschnitt ergibt sich über
/// `cover_crop_uv` (nicht-destruktiver `<cutout>`, SPEC-11).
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
