//! Messbare Layout-Fitness: **wie viel freie Fläche** und **wie viel weg
//! gecroppte Bildfläche** ein `LayoutPlan` tatsächlich hat.
//!
//! Der Solver optimiert bereits eine Kostenfunktion
//! (`solver::evaluate_partition`), aber deren Crop-Term ist `ln(f/a)^2` und
//! der Weiß-Term trägt nur `WHITE_LOSS_WEIGHT = 0.05`. Dieses Modul rechnet
//! stattdessen die **echten** Zielgrößen aus dem fertigen Plan, damit
//! Layout-Änderungen als Zahlen regressieren können statt per „sieht gut aus":
//!
//! * `free_ratio` = Anteil der Nutzfläche ohne Bildrahmen,
//! * `crop_loss_ratio` = `1 - uv.w * uv.h` pro Foto, also der Anteil des
//!   Quellbilds, den der zentrierte `<cutout>`-Viewport nicht zeigt
//!   (zusätzlich gewichtet mit `PhotoSize::ratio`, damit „Ganz" mehr zählt),
//! * `weight_deviation` / `order_deviation` für die übrigen Randbedingungen
//!   (der Name `weight_deviation` ist historisch: gemessen wird die Abweichung
//!   der Fläche von der **relativen Größe**).
//!
//! Für ein Bild mit nativem Verhältnis `a` im Rahmen `f = w/h` gilt exakt
//! `sichtbar = min(f/a, a/f)`, also `Verlust = 1 - min(f/a, a/f)`. Bei der
//! harten Kappe `FRAME_ASPECT_CAP = 1.5` sind damit maximal `1/3` des Bildes
//! weg — eine Grenze, die als Regressionstest prüfbar ist.
//!
//! Alle Verhältnisse liegen in `0..1`, **kleiner ist besser**. `fitness()`
//! fasst sie zu einem Skalar zusammen (Scalarization: die Ziele Weißfläche und
//! Crop sind gegenläufig, es gibt kein gemeinsames Minimum ohne Gewichtung).
//! Reine Funktion, keine IO, **kein zweites Layout-Modell** (AGENTS.md §3.5):
//! gelesen werden nur `LayoutPlan`, `Book` und `cover_crop_uv`.

use std::collections::HashMap;

use crate::kernel::{
    layout::{cover_crop_uv, spread_indices, LayoutPlan, Rect},
    model::{Book, Photo, PhotoId, Settings},
};

use super::solver::usable_rect;

const EPS: f64 = 1e-9;

/// Normierte, messbare Zielgrößen eines `LayoutPlan` (0..1, kleiner ist besser).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutMetrics {
    /// Anteil der Nutzfläche ohne Bildrahmen. Nur **nicht-leere** Seiten
    /// zählen (Padding-Seiten sind bewusst leer, L1.8); der auf ein Blatt
    /// fallende Anteil eines Falz-Streifens gilt als belegt. `margin_mm`,
    /// `gutter_mm` und `gap_mm` stecken über `usable_rect` in der Bezugsfläche.
    pub free_ratio: f64,
    /// Mittlerer Verlust an sichtbarer Bildfläche über alle platzierten
    /// Fotos: `1 - uv.w * uv.h` mit `uv = cover_crop_uv(rect, a)`.
    pub crop_loss_ratio: f64,
    /// Dasselbe, gewichtet mit `PhotoSize::ratio` — „Groß" zählt mehr als „Klein".
    pub weighted_crop_loss_ratio: f64,
    /// Größter Crop-Verlust eines einzelnen Fotos (Ausreißer sichtbar machen).
    pub max_crop_loss: f64,
    /// Total-Variation zwischen tatsächlichen Flächenanteilen und den
    /// `PhotoSize`-Ratios, gemittelt über die Seiten (0 = exakt proportional).
    pub weight_deviation: f64,
    /// Anteil invertierter Foto-Paare bei der **Seitenzuordnung** (weiche
    /// Reihenfolge, L1.5). Die Reihenfolge *innerhalb* einer Seite ist bewusst
    /// gewichtssortiert und zählt hier nicht.
    pub order_deviation: f64,
    /// Anzahl bewerteter Fotos (Areas + Streifen).
    pub placed_photos: usize,
    /// Anzahl explizit leerer Seiten (nicht in `free_ratio` enthalten).
    pub empty_pages: usize,
}

/// Gewichtung der Einzelziele für die skalare Fitness (kleiner ist besser).
///
/// `free` und `crop` sind die beiden vom Nutzer genannten Hauptziele. Da sie
/// gegenläufig sind, ist ihr Verhältnis eine bewusste Designentscheidung —
/// nicht eine versteckte Konstante im Solver.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FitnessWeights {
    pub free: f64,
    pub crop: f64,
    pub size: f64,
    pub order: f64,
}

/// Ausgewogene Startgewichtung für Reports und Regressionstests.
pub const DEFAULT_FITNESS_WEIGHTS: FitnessWeights = FitnessWeights {
    free: 1.0,
    crop: 1.0,
    size: 0.25,
    order: 0.10,
};

impl LayoutMetrics {
    /// Skalare Fitness: gewichtete Summe der vier Zielgrößen. Kleiner ist
    /// besser. `max_crop_loss` bleibt bewusst separat (Ausreißer), damit ein
    /// einzelnes stark beschnittenes Bild nicht im Mittel verschwindet.
    #[must_use]
    pub fn fitness(&self, weights: &FitnessWeights) -> f64 {
        weights.free * self.free_ratio
            + weights.crop * self.weighted_crop_loss_ratio
            + weights.size * self.weight_deviation
            + weights.order * self.order_deviation
    }

    /// Fitness mit `DEFAULT_FITNESS_WEIGHTS`.
    #[must_use]
    pub fn default_fitness(&self) -> f64 {
        self.fitness(&DEFAULT_FITNESS_WEIGHTS)
    }
}

/// `true` = nicht dominiert. Beide Achsen (freie Fläche, Crop-Verlust) werden
/// **minimiert**; die Pareto-Front macht den Trade-off sichtbar, statt eine
/// Konstante blind zu drehen.
#[must_use]
pub fn pareto_front(points: &[(f64, f64)]) -> Vec<bool> {
    points
        .iter()
        .map(|&(free, crop)| {
            !points.iter().any(|&(other_free, other_crop)| {
                let no_worse = other_free <= free + EPS && other_crop <= crop + EPS;
                let strictly_better = other_free < free - EPS || other_crop < crop - EPS;
                no_worse && strictly_better
            })
        })
        .collect()
}

/// Summe der Crop-Verluste, einmal ungewichtet und einmal nach `PhotoSize`.
#[derive(Default)]
struct CropTotals {
    loss_sum: f64,
    weighted_sum: f64,
    weight_total: f64,
    max_loss: f64,
    count: usize,
}

impl CropTotals {
    fn add(&mut self, rect: Rect, photo: &Photo) {
        let uv = cover_crop_uv(rect, photo.aspect_ratio());
        let visible = (uv.w * uv.h).clamp(0.0, 1.0);
        let loss = 1.0 - visible;
        let ratio = photo.size.ratio().max(0.01);
        self.loss_sum += loss;
        self.weighted_sum += ratio * loss;
        self.weight_total += ratio;
        self.max_loss = self.max_loss.max(loss);
        self.count += 1;
    }
}

/// Nutzfläche eines Blatts in **Spread-Koordinaten** (rechte Hälfte `+ W`).
fn spread_rect(settings: &Settings, page_index: u16, usable: Rect) -> Rect {
    if page_index % 2 == 0 {
        usable
    } else {
        Rect::new(
            usable.x + settings.page_width_mm,
            usable.y,
            usable.w,
            usable.h,
        )
    }
}

/// Schnittfläche zweier Rechtecke (Kante-an-Kante zählt als 0).
fn overlap_area(a: Rect, b: Rect) -> f64 {
    let w = (a.right().min(b.right()) - a.x.max(b.x)).max(0.0);
    let h = (a.bottom().min(b.bottom()) - a.y.max(b.y)).max(0.0);
    w * h
}

/// Verhältnis zweier Zähler; 0 bei leerem Nenner (kein `unwrap`/`panic`).
fn ratio(numerator: usize, denominator: usize) -> f64 {
    if denominator == 0 {
        return 0.0;
    }
    numerator as f64 / denominator as f64
}

/// Berechnet alle Metriken für einen bereits gelösten `LayoutPlan`.
///
/// Fehlende Foto-Verweise (z. B. ein Plan aus einem älteren Projektstand)
/// werden übersprungen statt zu scheitern — die Metrik ist Diagnose, kein
/// Vertrag, der den Export blockieren dürfte.
#[must_use]
pub fn measure(book: &Book, plan: &LayoutPlan) -> LayoutMetrics {
    let mut photos: HashMap<PhotoId, &Photo> = HashMap::new();
    for section in &book.sections {
        for photo in &section.photos {
            photos.insert(photo.id.clone(), photo);
        }
    }

    // --- freie Fläche -----------------------------------------------------
    let mut usable_total = 0.0;
    let mut covered_total = 0.0;
    let mut empty_pages = 0_usize;
    for page in &plan.pages {
        if page.empty {
            empty_pages += 1;
            continue;
        }
        usable_total += usable_rect(&book.settings, page.page_index).area();
        covered_total += page
            .areas
            .iter()
            .map(|area| area.rect_mm.area())
            .sum::<f64>();
    }
    let spreads = spread_indices(plan.pages.len());
    // Ein Falz-Streifen liegt in `spans`, nicht in `page.areas`: sein auf das
    // jeweilige Blatt fallender Anteil ist belegte Fläche, kein Weißraum.
    for span in &plan.spans {
        if let Some(&(left, right)) = spreads.get(span.spread_index) {
            for index in left.into_iter().chain(right) {
                if let Some(page) = plan.pages.get(index) {
                    if !page.empty {
                        let usable = usable_rect(&book.settings, page.page_index);
                        covered_total += overlap_area(
                            span.rect_mm,
                            spread_rect(&book.settings, page.page_index, usable),
                        );
                    }
                }
            }
        }
    }
    let free_ratio = if usable_total > EPS {
        (1.0 - covered_total / usable_total).clamp(0.0, 1.0)
    } else {
        0.0
    };

    // --- weg gecroppte Bildfläche ------------------------------------------
    let mut crop = CropTotals::default();
    for page in &plan.pages {
        for area in &page.areas {
            if let Some(photo) = photos.get(&area.photo_id).copied() {
                crop.add(area.rect_mm, photo);
            }
        }
    }
    for span in &plan.spans {
        if let Some(photo) = photos.get(&span.photo_id).copied() {
            crop.add(span.rect_mm, photo);
        }
    }
    let crop_loss_ratio = if crop.count == 0 {
        0.0
    } else {
        (crop.loss_sum / crop.count as f64).clamp(0.0, 1.0)
    };
    let weighted_crop_loss_ratio = if crop.weight_total <= EPS {
        0.0
    } else {
        (crop.weighted_sum / crop.weight_total).clamp(0.0, 1.0)
    };

    // --- Gewichte: Flächenanteile vs. Ratios -------------------------------
    let mut deviation_sum = 0.0;
    let mut deviation_pages = 0_usize;
    for page in &plan.pages {
        if page.empty || page.areas.is_empty() {
            continue;
        }
        let area_total: f64 = page.areas.iter().map(|area| area.rect_mm.area()).sum();
        if area_total <= EPS {
            continue;
        }
        let mut shares: Vec<(f64, f64)> = Vec::new();
        let mut weight_total = 0.0;
        for area in &page.areas {
            if let Some(photo) = photos.get(&area.photo_id).copied() {
                let ratio = photo.size.ratio().max(0.01);
                weight_total += ratio;
                shares.push((area.rect_mm.area() / area_total, ratio));
            }
        }
        if weight_total <= EPS {
            continue;
        }
        // Total-Variation: 0..1, 0 = Fläche exakt proportional zum Gewicht.
        let tv = shares
            .iter()
            .map(|(actual, ratio)| (actual - ratio / weight_total).abs())
            .sum::<f64>()
            * 0.5;
        deviation_sum += tv.clamp(0.0, 1.0);
        deviation_pages += 1;
    }
    let weight_deviation = if deviation_pages == 0 {
        0.0
    } else {
        (deviation_sum / deviation_pages as f64).clamp(0.0, 1.0)
    };

    // --- Reihenfolge: grobe Seitenzuordnung (L1.5) -------------------------
    let mut page_of: HashMap<PhotoId, u16> = HashMap::new();
    for page in &plan.pages {
        for area in &page.areas {
            page_of.insert(area.photo_id.clone(), page.page_index);
        }
    }
    for span in &plan.spans {
        if let Some(&(left, right)) = spreads.get(span.spread_index) {
            if let Some(index) = left.or(right) {
                if let Some(page) = plan.pages.get(index) {
                    page_of
                        .entry(span.photo_id.clone())
                        .or_insert(page.page_index);
                }
            }
        }
    }
    let mut inverted = 0_usize;
    let mut pairs = 0_usize;
    for section in &book.sections {
        let positions: Vec<Option<u16>> = section
            .photos
            .iter()
            .map(|photo| page_of.get(&photo.id).copied())
            .collect();
        for (index, earlier) in positions.iter().enumerate() {
            for later in positions.iter().skip(index + 1) {
                if let (Some(a), Some(b)) = (earlier, later) {
                    pairs += 1;
                    if b < a {
                        inverted += 1;
                    }
                }
            }
        }
    }

    LayoutMetrics {
        free_ratio,
        crop_loss_ratio,
        weighted_crop_loss_ratio,
        max_crop_loss: crop.max_loss.clamp(0.0, 1.0),
        weight_deviation,
        order_deviation: ratio(inverted, pairs).clamp(0.0, 1.0),
        placed_photos: crop.count,
        empty_pages,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::{
        layout::{PageLayout, PlacedPhoto},
        model::{CropCenter, PhotoSize, Section, SectionId},
    };

    fn square_book() -> Book {
        let mut book = Book::new();
        book.sections.push(Section {
            id: SectionId::from_literal("s1"),
            name: "Metrik".to_owned(),
            pages: 1,
            photos: vec![Photo {
                id: PhotoId::from_literal("p1"),
                path: "p1.jpg".into(),
                px: (1000, 1000),
                exif_rot: 0,
                size: PhotoSize::ThreeQuarter,
                span: false,
                crop_center: CropCenter::default(),
                manual_frame: None,
                immich: None,
            }],
        });
        book
    }

    fn plan_with_single_frame(w: f64, h: f64) -> LayoutPlan {
        let mut page = PageLayout::new(SectionId::from_literal("s1"), 1);
        page.areas.push(PlacedPhoto {
            photo_id: PhotoId::from_literal("p1"),
            rect_mm: Rect::new(10.0, 10.0, w, h),
        });
        LayoutPlan {
            pages: vec![page],
            spans: Vec::new(),
        }
    }

    #[test]
    fn crop_loss_is_the_invisible_part_of_the_source_image() {
        // Quadratisches Bild (a = 1) im 2:1-Rahmen ⇒ volle Breite, halbe
        // Höhe sichtbar ⇒ genau 50 % des Bildes weg (cover_crop_uv SPEC-11).
        let metrics = measure(&square_book(), &plan_with_single_frame(100.0, 50.0));
        assert!((metrics.crop_loss_ratio - 0.5).abs() < 1e-9);
        assert!((metrics.weighted_crop_loss_ratio - 0.5).abs() < 1e-9);
        assert!((metrics.max_crop_loss - 0.5).abs() < 1e-9);
        assert_eq!(metrics.placed_photos, 1);
    }

    #[test]
    fn matching_aspect_has_no_crop_loss() {
        let metrics = measure(&square_book(), &plan_with_single_frame(80.0, 80.0));
        assert!(metrics.crop_loss_ratio < 1e-9);
        assert!(metrics.weighted_crop_loss_ratio < 1e-9);
        assert!(metrics.max_crop_loss < 1e-9);
    }

    #[test]
    fn empty_book_has_zero_metrics() {
        let metrics = measure(&Book::new(), &LayoutPlan::default());
        assert!(metrics.free_ratio < 1e-9);
        assert!(metrics.crop_loss_ratio < 1e-9);
        assert!(metrics.weighted_crop_loss_ratio < 1e-9);
        assert!(metrics.weight_deviation < 1e-9);
        assert!(metrics.order_deviation < 1e-9);
        assert!(metrics.default_fitness() < 1e-9);
        assert_eq!(metrics.placed_photos, 0);
        assert_eq!(metrics.empty_pages, 0);
    }

    #[test]
    fn every_metric_stays_normalized() {
        let book = square_book();
        let metrics = measure(&book, &plan_with_single_frame(100.0, 50.0));
        for value in [
            metrics.free_ratio,
            metrics.crop_loss_ratio,
            metrics.weighted_crop_loss_ratio,
            metrics.max_crop_loss,
            metrics.weight_deviation,
            metrics.order_deviation,
        ] {
            assert!(
                (0.0..=1.0).contains(&value),
                "Metrik außerhalb 0..1: {value}"
            );
        }
    }

    #[test]
    fn fitness_is_monotone_in_each_term() {
        let base = measure(&square_book(), &plan_with_single_frame(80.0, 80.0));
        let mut worse = base;
        worse.free_ratio = 0.5;
        worse.weighted_crop_loss_ratio = 0.5;
        assert!(
            worse.default_fitness() > base.default_fitness(),
            "mehr Weiß und mehr Crop ⇒ schlechtere Fitness"
        );
    }

    #[test]
    fn pareto_front_marks_only_non_dominated_points() {
        let points = [(0.1, 0.4), (0.2, 0.2), (0.3, 0.1), (0.4, 0.5)];
        assert_eq!(
            pareto_front(&points),
            vec![true, true, true, false],
            "der letzte Punkt ist auf beiden Achsen schlechter"
        );
        // Identische Punkte dominieren sich nicht gegenseitig.
        assert_eq!(pareto_front(&[(0.2, 0.2), (0.2, 0.2)]), vec![true, true]);
        assert!(
            pareto_front(&[]).is_empty(),
            "leere Eingabe liefert leere Frontier"
        );
    }
}
