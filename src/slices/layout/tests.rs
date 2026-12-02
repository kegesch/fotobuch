//! L1-Invarianten (docs/VALIDATION.md): golden, keine Überlappung, Ränder,
//! Abstände, kein Strecken (Cutout-Viewport), Reihenfolge, Flächen, Seitenzahl.

use crate::{
    kernel::{
        layout::{cover_crop_uv, LayoutPlan, PlacedPhoto, Rect},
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
            // Kein Strecken: der sichtbare `<cutout>`-Ausschnitt hat das
            // Seitenverhältnis des Rahmens; die Bilddaten bleiben vollständig
            // (UV in 0..1). Der Rahmen selbst darf vom nativen Bildverhältnis
            // abweichen — das ist der nicht-destruktive Crop-Viewport.
            let uv = cover_crop_uv(r, photo.aspect_ratio());
            assert!(
                uv.x >= -1e-9
                    && uv.y >= -1e-9
                    && uv.w > 0.0
                    && uv.h > 0.0
                    && uv.right() <= 1.0 + 1e-9
                    && uv.bottom() <= 1.0 + 1e-9,
                "Crop innerhalb des Bildes: {uv:?}"
            );
            let (px_w, px_h) = if matches!(photo.exif_rot, 90 | 270) {
                (photo.px.1, photo.px.0)
            } else {
                photo.px
            };
            let crop_aspect = (uv.w * f64::from(px_w)) / (uv.h * f64::from(px_h));
            assert!(
                (crop_aspect - r.aspect()).abs() < 1e-6,
                "kein Strecken: Ausschnitt {crop_aspect} vs Rahmen {}: {r:?}",
                r.aspect()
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

    // Bündigkeit (Ersatz für die frühere harte Flächen-Proportionalität):
    // Fotos einer Zeile teilen y, Höhe und Start-x. Zeilen selbst sind durch
    // die generische Abstandsprüfung oben mit mindestens gap_mm getrennt.
    for page in &plan.pages {
        if page.empty {
            continue;
        }
        let usable = solver::usable_rect(&book.settings, page.page_index);
        let mut rows: Vec<Vec<&PlacedPhoto>> = Vec::new();
        for area in &page.areas {
            let position = rows.iter().position(|row| {
                row.first()
                    .is_some_and(|first| (first.rect_mm.y - area.rect_mm.y).abs() < EPS)
            });
            match position {
                Some(position) => rows[position].push(area),
                None => rows.push(vec![area]),
            }
        }
        for row in &rows {
            let first = row[0].rect_mm;
            assert!(
                row.iter()
                    .all(|area| (area.rect_mm.h - first.h).abs() < EPS),
                "gemeinsame Zeilenhöhe auf Seite {}",
                page.page_index
            );
            assert!(
                (first.x - usable.x).abs() < EPS,
                "Zeilen beginnen bündig auf Seite {}",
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

/// Reales Nutzerbuch: 13 Screenshots (alle `Medium`, Seitenverhältnisse
/// 0,79–1,95) auf 2 Seiten + 3 Leerseiten. Regression für gemischte
/// Aspekte bei gleichen Gewichten.
#[test]
fn screenshot_book_keeps_all_invariants() {
    let px = [
        (506, 444),
        (935, 623),
        (506, 587),
        (1625, 834),
        (576, 533),
        (369, 201),
        (576, 630),
        (744, 736),
        (317, 180),
        (451, 574),
        (833, 707),
        (959, 1046),
        (1608, 930),
    ];
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Sektion 1".to_owned(),
        pages: 2,
        photos: px
            .iter()
            .enumerate()
            .map(|(index, &(w, h))| photo(&format!("p{}", index + 1), w, h, Weight::Medium))
            .collect(),
    });
    book.sections.push(Section {
        id: SectionId::from_literal("s2"),
        name: "Sektion 2".to_owned(),
        pages: 3,
        photos: Vec::new(),
    });
    let plan = solver::solve(&book);
    assert_invariants(&book, &plan);
    for page in &plan.pages {
        if page.empty {
            continue;
        }
        let usable = solver::usable_rect(&book.settings, page.page_index);
        let covered: f64 = page.areas.iter().map(|area| area.rect_mm.area()).sum();
        assert!(
            covered / usable.area() >= 0.80,
            "Seite {} des Screenshot-Buchs nur {:.1} % gefüllt",
            page.page_index,
            covered / usable.area() * 100.0
        );
    }
}

/// Gewichte sind eine **weiche Präferenz**: andere `ratios` müssen den Plan
/// verändern, aber nicht mehr eine harte Flächen-Proportionalität erzwingen.
#[test]
fn weight_ratios_change_the_layout() {
    let mut book = fixture(Settings::default());
    let default_plan = solver::solve(&book);
    book.settings.ratios = [20.0, 3.0, 1.0, 0.5];
    let changed_plan = solver::solve(&book);
    assert_ne!(
        default_plan, changed_plan,
        "Gewichte muessen als Kostenterm wirken"
    );
    assert_invariants(&book, &changed_plan);
}

/// Ein einzelnes Foto darf nicht mehr durch einen festen Füll-Deckel
/// (früher `FILL = 0.82`) künstlich verkleinert werden.
#[test]
fn single_photo_fills_its_slot() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "einzeln".to_owned(),
        pages: 1,
        photos: vec![photo("p1", 4000, 3000, Weight::Large)],
    });
    let plan = solver::solve(&book);
    let rect = plan.pages[0].areas[0].rect_mm;
    let usable = solver::usable_rect(&book.settings, 1);
    assert!(
        (rect.w - usable.w).abs() < EPS,
        "4:3-Foto nutzt die volle Breite: {rect:?}"
    );
    assert!(
        (rect.h - usable.w * 0.75).abs() < EPS,
        "Höhe folgt dem Seitenverhältnis: {rect:?}"
    );
}

/// L1-Zusatz: die Slicing-Tree-Slots sollen die Nutzfläche weitgehend
/// ausfüllen (früher: 39 % auf der Vier-Foto-Seite des Goldens). Die
/// Schranke liegt bewusst unter 100 %: bei gemischten Hoch-/Querformaten
/// und festen Gewichtsverhältnissen ist ohne Cropping/Strecken nicht mehr
/// geometrisch möglich.
#[test]
fn pages_are_densely_filled() {
    let book = fixture(Settings::default());
    let plan = solver::solve(&book);
    let mut fills = Vec::new();
    for page in &plan.pages {
        if page.empty {
            continue;
        }
        let usable = solver::usable_rect(&book.settings, page.page_index);
        let covered: f64 = page.areas.iter().map(|area| area.rect_mm.area()).sum();
        let fill = covered / usable.area();
        eprintln!(
            "Seite {}: {} Fotos, {:.1} % der Nutzfläche belegt",
            page.page_index,
            page.areas.len(),
            fill * 100.0
        );
        fills.push((page.page_index, fill));
    }
    for (page_index, fill) in fills {
        assert!(
            fill >= 0.70,
            "Seite {page_index} nur {:.1} % gefüllt",
            fill * 100.0
        );
    }
}

/// Bei gestauchten Seiten ist der Cutout ein **echter** Teilausschnitt: der
/// Rahmen ist breiter als das native Bild, also wird oben/unten mittig
/// beschnitten (nicht gestreckt). Die Bilddaten bleiben vollständig.
#[test]
fn compressed_pages_use_a_real_crop_viewport() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Hochformate".to_owned(),
        pages: 1,
        photos: (0..6)
            .map(|index| photo(&format!("p{index}"), 500, 1000, Weight::Medium))
            .collect(),
    });
    let plan = solver::solve(&book);
    assert_invariants(&book, &plan);
    let cropped = plan.pages[0]
        .areas
        .iter()
        .filter(|area| {
            let source = book.sections[0]
                .photos
                .iter()
                .find(|photo| photo.id == area.photo_id)
                .expect("Foto existiert");
            let uv = cover_crop_uv(area.rect_mm, source.aspect_ratio());
            uv.h < 1.0 - 1e-9 || uv.w < 1.0 - 1e-9
        })
        .count();
    assert!(
        cropped > 0,
        "gestauchte Seite muss einen echten Crop-Viewport nutzen"
    );
}

/// Jede Zeile endet bündig an `usable.right()` — kein einseitiger weißer
/// Streifen rechts und kein Mittelbalken; die Breite wird von den Rahmen
/// (mit `<cutout>`-Viewport) gefüllt.
#[test]
fn rows_fill_usable_width_instead_of_leaving_a_right_strip() {
    let book = fixture(Settings::default());
    let plan = solver::solve(&book);
    for page in &plan.pages {
        if page.empty {
            continue;
        }
        let usable = solver::usable_rect(&book.settings, page.page_index);
        let mut rows: Vec<Vec<&PlacedPhoto>> = Vec::new();
        for area in &page.areas {
            let position = rows.iter().position(|row| {
                row.first()
                    .is_some_and(|first| (first.rect_mm.y - area.rect_mm.y).abs() < EPS)
            });
            match position {
                Some(position) => rows[position].push(area),
                None => rows.push(vec![area]),
            }
        }
        for row in rows.iter().filter(|row| row.len() >= 2) {
            let right = row
                .iter()
                .map(|area| area.rect_mm.right())
                .fold(f64::NEG_INFINITY, f64::max);
            assert!(
                (right - usable.right()).abs() < EPS,
                "Zeile auf Seite {} endet bei {right:.2} statt {:.2}",
                page.page_index,
                usable.right()
            );
        }
    }
}

/// Stufe A balanciert die Fotoanzahl aus (früher 1 / 4 / 1 für dieses Buch).
#[test]
fn pagination_balances_photo_counts() {
    let book = fixture(Settings::default());
    let blocks = solver::paginate(&book.sections[0], &book.settings);
    let counts: Vec<usize> = blocks.iter().map(Vec::len).collect();
    eprintln!("Blockgroessen: {counts:?}");
    assert_eq!(counts.len(), 3);
    assert_eq!(counts.iter().sum::<usize>(), book.sections[0].photos.len());
    assert!(
        counts.iter().all(|&count| (1..=3).contains(&count)),
        "keine Seite darf mehr als 3 der 6 Fotos bekommen: {counts:?}"
    );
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
