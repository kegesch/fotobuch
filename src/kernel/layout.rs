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

/// Ein platziertes Foto: natives Seitenverhältnis, weiße Letterbox-Ränder.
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
}
