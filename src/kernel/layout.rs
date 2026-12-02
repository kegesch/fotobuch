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

/// Ein Einzelblatt.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PageLayout {
    pub section_id: SectionId,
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
}
