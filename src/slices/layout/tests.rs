//! L1-Invarianten (docs/VALIDATION.md): golden, keine Überlappung, Ränder,
//! Abstände, Aspect Ratio, Reihenfolge, Flächenanteile, Seitenzahl.

use crate::{
    kernel::{
        layout::{LayoutPlan, Rect},
        model::{Book, Photo, PhotoId, Section, SectionId, Settings, Weight},
    },
    slices::layout::{solver, solver::MAX_PHOTOS_PER_PAGE},
};

const EPS: f64 = 1e-6;

fn fixture(settings: Settings) -> Book {
    let mut book = Book::new();
    book.settings = settings;
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Test".to_owned(),
        pages: 3,
        photos: vec![
            photo("p1", 4000, 3000, Weight::Large),
            photo("p2", 1000, 2000, Weight::Medium),
            photo("p3", 2000, 2000, Weight::Small),
            photo("p4", 3000, 1500, Weight::Tiny),
            photo("p5", 1200, 800, Weight::Medium),
            photo("p6", 640, 480, Weight::Large),
            photo("p7", 2000, 1000, Weight::Small),
        ],
    });
    book
}

fn photo(id: &str, w: u32, h: u32, weight: Weight) -> Photo {
    Photo {
        id: PhotoId::from_literal(id),
        path: format!("{id}.jpg").into(),
        px: (w, h),
        exif_rot: 0,
        weight,
    }
}

fn assert_invariants(book: &Book, plan: &LayoutPlan) {
    assert_eq!(
        plan.pages.len(),
        book.sections
            .iter()
            .map(|s| usize::from(s.pages))
            .sum::<usize>(),
        "sum(section.pages) == pages.len()"
    );
    for page in &plan.pages {
        if page.empty {
            assert!(page.areas.is_empty(), "Leerseite hat keine Areas");
            continue;
        }
        assert!(!page.areas.is_empty(), "jede Seite hat mindestens ein Area");
        assert!(page.areas.len() <= MAX_PHOTOS_PER_PAGE);

        for area in &page.areas {
            let r = area.rect_mm;
            assert!(r.w > 0.0 && r.h > 0.0, "positive Ausmaße");
            assert!(
                r.x >= book.settings.margin_mm - EPS
                    && r.y >= book.settings.margin_mm - EPS
                    && r.right() <= book.settings.page_width_mm - book.settings.margin_mm + EPS
                    && r.bottom() <= book.settings.page_height_mm - book.settings.margin_mm + EPS,
                "Rect innerhalb der Ränder: {r:?}"
            );
            let photo = book
                .sections
                .iter()
                .flat_map(|section| &section.photos)
                .find(|photo| photo.id == area.photo_id)
                .expect("Foto existiert im Buch");
            assert!(
                (r.aspect() - photo.aspect_ratio()).abs() < 1e-6,
                "Aspect Ratio unverändert: {:?} vs {}",
                r,
                photo.aspect_ratio()
            );
        }

        for (i, a) in page.areas.iter().enumerate() {
            for b in page.areas.iter().skip(i + 1) {
                let (r1, r2) = (a.rect_mm, b.rect_mm);
                assert!(!r1.overlaps(r2, EPS), "keine Überlappung: {r1:?} / {r2:?}");
                let overlap_y = r1.y < r2.bottom() - EPS && r2.y < r1.bottom() - EPS;
                let overlap_x = r1.x < r2.right() - EPS && r2.x < r1.right() - EPS;
                if overlap_y {
                    let gap_x = if r1.right() <= r2.x {
                        r2.x - r1.right()
                    } else {
                        r1.x - r2.right()
                    };
                    assert!(
                        gap_x >= book.settings.gap_mm - EPS,
                        "horizontaler Abstand {gap_x}"
                    );
                }
                if overlap_x {
                    let gap_y = if r1.bottom() <= r2.y {
                        r2.y - r1.bottom()
                    } else {
                        r1.y - r2.bottom()
                    };
                    assert!(
                        gap_y >= book.settings.gap_mm - EPS,
                        "vertikaler Abstand {gap_y}"
                    );
                }
            }
        }

        // Reihenfolge der photo_ids innerhalb der Seite entspricht der Section.
        let expected: Vec<&PhotoId> = book
            .sections
            .iter()
            .flat_map(|section| &section.photos)
            .filter(|photo| page.areas.iter().any(|area| area.photo_id == photo.id))
            .map(|photo| &photo.id)
            .collect();
        let actual: Vec<&PhotoId> = page.areas.iter().map(|area| &area.photo_id).collect();
        assert_eq!(actual, expected, "Lesereihenfolge erhalten");
    }

    // Flächenanteil ∝ Gewicht **pro Seite** (der Slicing-Tree garantiert die
    // Proportionalität innerhalb eines Einzelblatts; zwischen Seiten darf die
    // Gesamtfläche wegen unterschiedlicher Seiten-Gaps variieren).
    let photos_by_id: std::collections::HashMap<&PhotoId, &Photo> = book
        .sections
        .iter()
        .flat_map(|section| &section.photos)
        .map(|photo| (&photo.id, photo))
        .collect();
    for page in &plan.pages {
        if page.empty {
            continue;
        }
        let page_area: f64 = page.areas.iter().map(|area| area.rect_mm.area()).sum();
        let page_weight: f64 = page
            .areas
            .iter()
            .filter_map(|area| photos_by_id.get(&area.photo_id))
            .map(|photo| photo.weight.ratio(&book.settings))
            .sum();
        for area in &page.areas {
            let photo = photos_by_id
                .get(&area.photo_id)
                .expect("Foto existiert im Buch");
            let area_share = area.rect_mm.area() / page_area;
            let weight_share = photo.weight.ratio(&book.settings) / page_weight;
            assert!(
                (area_share - weight_share).abs() <= 0.20 * weight_share + EPS,
                "Flächenanteil {} vs Gewicht {} auf Seite {}",
                area_share,
                weight_share,
                page.page_index
            );
        }
    }
}

#[test]
fn invariants_hold_for_standard_settings() {
    let book = fixture(Settings::default());
    let plan = solver::solve(&book);
    assert_invariants(&book, &plan);
}

#[test]
fn invariants_hold_with_wide_gutter() {
    let settings = Settings {
        gap_mm: 8.0,
        gutter_mm: 25.0,
        margin_mm: 14.0,
        ..Settings::default()
    };
    let book = fixture(settings);
    let plan = solver::solve(&book);
    assert_invariants(&book, &plan);
}

#[test]
fn empty_sections_produce_empty_pages() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "leer".to_owned(),
        pages: 4,
        photos: Vec::new(),
    });
    let plan = solver::solve(&book);
    assert_eq!(plan.pages.len(), 4);
    assert!(plan.pages.iter().all(|page| page.empty));
}

#[test]
fn more_photos_than_pages_are_distributed() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "viele".to_owned(),
        pages: 2,
        photos: (0..8)
            .map(|i| photo(&format!("p{i}"), 1000 + i * 10, 800, Weight::Medium))
            .collect(),
    });
    let plan = solver::solve(&book);
    assert_eq!(plan.pages.len(), 2);
    assert_eq!(plan.photo_count(), 8);
    assert_invariants(&book, &plan);
}

#[test]
fn rect_helper_aspect() {
    let rect = Rect::new(0.0, 0.0, 20.0, 10.0);
    assert!((rect.aspect() - 2.0).abs() < EPS);
}

/// Deterministischer LCG — reproducibility ist Pflicht (fester Seed, L1).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        self.0 >> 32
    }
}

#[test]
fn property_invariants_hold_for_random_books() {
    let mut rng = Lcg(0x00C0_FFEE);
    for case in 0..40 {
        let pages = 1 + (rng.next() % 6) as u16;
        // Nur zulässige Eingaben: max. 8 Fotos pro Einzelblatt.
        let max_photos = usize::from(pages) * MAX_PHOTOS_PER_PAGE;
        let photo_count =
            usize::try_from(rng.next() % (u64::try_from(max_photos).unwrap_or(u64::MAX) + 1))
                .unwrap_or(0);
        let mut book = Book::new();
        book.settings.gap_mm = 2.0 + (rng.next() % 80) as f64 / 10.0;
        book.settings.margin_mm = 5.0 + (rng.next() % 100) as f64 / 10.0;
        book.settings.gutter_mm = (rng.next() % 250) as f64 / 10.0;
        let photos = (0..photo_count)
            .map(|index| {
                let weight = Weight::all()[(rng.next() % 4) as usize];
                photo(
                    &format!("r{case}-{index}"),
                    400 + (rng.next() % 4000) as u32,
                    300 + (rng.next() % 3000) as u32,
                    weight,
                )
            })
            .collect();
        book.sections.push(Section {
            id: SectionId::from_literal(&format!("s{case}")),
            name: format!("Case {case}"),
            pages,
            photos,
        });
        let plan = solver::solve(&book);
        assert_invariants(&book, &plan);
    }
}
