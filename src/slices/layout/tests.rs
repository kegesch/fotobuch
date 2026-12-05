//! L1-Invarianten (docs/VALIDATION.md): golden, keine Überlappung, Ränder,
//! Abstände, kein Strecken (Cutout-Viewport), weiche Reihenfolge, Flächen
//! proportional zum Gewicht, Seitenzahl.

use crate::{
    kernel::{
        layout::{cover_crop_uv, spread_indices, LayoutPlan, PageLayout, PlacedPhoto, Rect},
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
        span: false,
    }
}

fn span_photo(id: &str, w: u32, h: u32, weight: Weight) -> Photo {
    Photo {
        span: true,
        ..photo(id, w, h, weight)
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

        // Weiche Reihenfolge (Beschluss 2026-12-03): innerhalb einer Seite
        // ist das Gewicht fallend geordnet — die Größe hat Vorrang, die
        // Ursprungsreihenfolge wirkt nur als Tie-Break. Die grobe
        // Seitenzuordnung prüft `assert_soft_order` am Ende.
        let ratios: Vec<f64> = page
            .areas
            .iter()
            .map(|area| {
                book.sections
                    .iter()
                    .flat_map(|section| &section.photos)
                    .find(|photo| photo.id == area.photo_id)
                    .expect("Foto existiert im Buch")
                    .weight
                    .ratio(&book.settings)
            })
            .collect();
        assert!(
            ratios.windows(2).all(|pair| pair[0] >= pair[1] - EPS),
            "Gewicht priorisiert: Rahmenreihenfolge nach Größe sortiert: {ratios:?}"
        );
    }

    // Bündigkeit: Fotos einer Zeile teilen y, Höhe und Start-x. Zeilen selbst
    // sind durch die generische Abstandsprüfung oben mit mindestens gap_mm
    // getrennt. Die Flächenproportionalität nach Gewicht prüft L1.7 separat.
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

    assert_soft_order(book, plan);
}

/// Weiche Reihenfolge (Beschluss 2026-12-03): Stufe A liefert
/// zusammenhängende Blöcke ⇒ die **Seitenzuordnung** folgt weiterhin der
/// Reihenfolge in `Section.photos` (ein Bild weit nach hinten schieben ⇒
/// andere Seite der Sektion). Innerhalb einer Seite sortiert Stufe B nach
/// Gewicht; die Reihenfolge ist dort nur noch Tie-Break bei gleichen
/// Gewichten. Zusätzlich: jedes Foto genau einmal platziert.
fn assert_soft_order(book: &Book, plan: &LayoutPlan) {
    for section in &book.sections {
        let index_of = |id: &PhotoId| -> usize {
            section
                .photos
                .iter()
                .position(|photo| &photo.id == id)
                .expect("Foto gehört zur Sektion")
        };
        let mut seen: Vec<usize> = Vec::new();
        let mut next_start = 0_usize;
        for page in plan
            .pages
            .iter()
            .filter(|page| page.section_id == section.id)
        {
            if page.empty {
                continue;
            }
            let mut indices: Vec<usize> = page
                .areas
                .iter()
                .map(|area| index_of(&area.photo_id))
                .collect();
            indices.sort_unstable();
            let start = indices[0];
            let end = indices[indices.len() - 1];
            assert_eq!(
                indices,
                (start..=end).collect::<Vec<_>>(),
                "Seitenzuordnung ist ein zusammenhängender Block"
            );
            assert!(
                start >= next_start,
                "Blöcke steigen monoton: {start} < {next_start}"
            );
            next_start = end + 1;
            seen.extend(indices);
        }
        seen.sort_unstable();
        assert_eq!(
            seen,
            (0..section.photos.len()).collect::<Vec<_>>(),
            "jedes Foto genau einmal platziert"
        );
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

/// Gewichte sind der **primäre Flächenschlüssel**: andere `ratios` müssen
/// den Plan verändern und die Flächenanteile verschieben (Beschluss
/// 2026-12-03; L1.7).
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

/// Kern des Beschlusses 2026-12-03: die Rahmenfläche folgt dem **Gewicht**,
/// nicht dem nativen Seitenverhältnis und nicht der Reihenfolge. Ein 3:1
/// „Sehr klein" muss kleiner sein als ein 1:3 „Groß" — vorher war es genau
/// umgekehrt (Breite ∝ Seitenverhältnis, Gewicht nur weicher Kostenterm).
#[test]
fn frame_area_follows_weight_not_aspect_or_order() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Groesse".to_owned(),
        pages: 1,
        photos: vec![
            photo("tiny_wide", 3000, 1000, Weight::Tiny),
            photo("large_tall", 1000, 3000, Weight::Large),
            photo("medium", 2000, 2000, Weight::Medium),
            photo("small", 1000, 1000, Weight::Small),
        ],
    });
    let plan = solver::solve(&book);
    assert_invariants(&book, &plan);
    let area_of = |id: &str| -> f64 {
        plan.pages[0]
            .areas
            .iter()
            .find(|area| area.photo_id == PhotoId::from_literal(id))
            .expect("Foto platziert")
            .rect_mm
            .area()
    };
    let tiny = area_of("tiny_wide");
    let small = area_of("small");
    let medium = area_of("medium");
    let large = area_of("large_tall");
    eprintln!(
        "Flächen mm²: Groß {large:.0}, Mittel {medium:.0}, Klein {small:.0}, Sehr klein {tiny:.0}"
    );
    assert!(
        large > medium && medium > small && small > tiny,
        "Fläche streng nach Gewicht: {large:.0} / {medium:.0} / {small:.0} / {tiny:.0}"
    );
    let ratio_large_tiny = large / tiny;
    assert!(
        (ratio_large_tiny - 10.0).abs() < 0.5,
        "Groß ≈ 10× Sehr klein (ratios 5.0/0.5): {ratio_large_tiny:.2}"
    );
    let ratio_medium_small = medium / small;
    assert!(
        (ratio_medium_small - 3.0).abs() < 0.2,
        "Mittel ≈ 3× Klein (ratios 3.0/1.0): {ratio_medium_small:.2}"
    );
}

/// Ein einzelnes Foto füllt den **ganzen** Slot: der Crop-Viewport passt das
/// Bild ohne Strecken an das Rahmenverhältnis an (kein `FILL`-Deckel, L1.10).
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
    assert_invariants(&book, &plan);
    let rect = plan.pages[0].areas[0].rect_mm;
    let usable = solver::usable_rect(&book.settings, 1);
    assert!(
        (rect.w - usable.w).abs() < EPS,
        "einzelnes Foto nutzt die volle Breite: {rect:?}"
    );
    assert!(
        (rect.h - usable.h).abs() < EPS,
        "einzelnes Foto nutzt die volle Höhe: {rect:?}"
    );
}

/// L1-Zusatz: die Zeilen-Slots sollen die Nutzfläche weitgehend ausfüllen
/// (früher: 39 % auf der Vier-Foto-Seite des Goldens). Dank des
/// nicht-destruktiven `<cutout>`-Viewports füllt jede Zeile ihre Breite
/// exakt, auch wenn das Rahmenverhältnis vom Bild abweicht.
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

/// Stufe A balanciert die **Gewichtssumme** pro Seite (Beschluss
/// 2026-12-03), nicht die Fotoanzahl: ein „Groß"-Foto bekommt mehr
/// Flächenbudget als ein „Klein", die Reihenfolge bleibt grobe Zuordnung.
#[test]
fn pagination_balances_weight_sums_instead_of_photo_counts() {
    let book = fixture(Settings::default());
    let blocks = solver::paginate(&book.sections[0], &book.settings);
    let weights: Vec<f64> = book.sections[0]
        .photos
        .iter()
        .map(|photo| photo.weight.ratio(&book.settings))
        .collect();
    let sums: Vec<f64> = blocks
        .iter()
        .map(|block| block.iter().map(|&index| weights[index]).sum())
        .collect();
    let total: f64 = weights.iter().sum();
    let target = total / blocks.len() as f64;
    eprintln!("Gewichtssummen pro Seite: {sums:?}, Ziel {target:.2}");
    assert_eq!(sums.len(), 3);
    assert!(
        (sums.iter().sum::<f64>() - total).abs() < EPS,
        "alle Gewichte verteilt"
    );
    assert!(
        sums.iter().all(|&sum| (sum - target).abs() <= target * 0.5),
        "Gewichtssummen balanciert: {sums:?}"
    );
}

/// Weiche Reihenfolge, grobe Seitenzuordnung (Beschluss 2026-12-03): ein
/// Bild **weit nach hinten** schieben soll es auf eine **andere Seite** der
/// Sektion bringen. Feines Verschieben innerhalb einer Seite ändert dagegen
/// nur die Nachbarschaft, nicht die Größe (siehe L1.5 / L1.7).
#[test]
fn reordering_to_the_far_end_moves_a_photo_to_another_page() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Reihenfolge".to_owned(),
        pages: 2,
        photos: (0..4)
            .map(|index| photo(&format!("p{index}"), 1200, 800, Weight::Medium))
            .collect(),
    });
    let page_of = |plan: &LayoutPlan, id: &str| -> u16 {
        plan.pages
            .iter()
            .find(|page| {
                page.areas
                    .iter()
                    .any(|area| area.photo_id == PhotoId::from_literal(id))
            })
            .map_or(0, |page| page.page_index)
    };

    let before = solver::solve(&book);
    assert_invariants(&book, &before);
    assert_eq!(page_of(&before, "p0"), 1, "p0 startet auf Seite 1");

    let moved = book.sections[0].photos.remove(0);
    book.sections[0].photos.push(moved);
    let after = solver::solve(&book);
    assert_invariants(&book, &after);
    assert_eq!(
        page_of(&after, "p0"),
        2,
        "weit nach hinten geschoben ⇒ andere Seite der Sektion"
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

// ---------------------------------------------------------------------------
// M4: Doppelseiten + Streifen über die Falz
// ---------------------------------------------------------------------------

fn book_with_span(pages: u16, normal_count: usize) -> Book {
    let mut photos: Vec<Photo> = (0..normal_count)
        .map(|index| photo(&format!("p{index}"), 1000, 800, Weight::Medium))
        .collect();
    photos.push(span_photo("big", 3000, 1000, Weight::Large));
    let mut book = Book::new();
    book.settings = Settings::default();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Panorama".to_owned(),
        pages,
        photos,
    });
    book
}

#[test]
fn no_span_flag_keeps_plan_free_of_spans() {
    let book = fixture(Settings::default());
    let plan = solver::solve(&book);
    assert!(plan.spans.is_empty());
}

#[test]
fn spanning_photo_becomes_a_band_across_the_fold() {
    let book = book_with_span(4, 6);
    let plan = solver::solve(&book);
    assert_eq!(plan.spans.len(), 1, "genau ein Streifen");
    let span = &plan.spans[0];
    assert_eq!(span.photo_id, PhotoId::from_literal("big"));
    let width = book.settings.page_width_mm;
    assert!(
        span.rect_mm.x < width && span.rect_mm.right() > width,
        "Streifen geht über die Falz bei x=W: {:?}",
        span.rect_mm
    );
    assert!(span.rect_mm.x >= 0.0 && span.rect_mm.right() <= 2.0 * width + EPS);
    assert!(span.rect_mm.y >= 0.0 && span.rect_mm.bottom() <= book.settings.page_height_mm + EPS);
    // Nur volle Spreads tragen einen Streifen (Seite 1 ist allein rechts).
    let spreads = spread_indices(plan.pages.len());
    let (left, right) = spreads[span.spread_index];
    assert!(left.is_some() && right.is_some());
}

/// Nutzerbeschluss 2026-12-03: ein markiertes Bild muss **nicht** von ganz
/// links bis ganz rechts spannen. Ein normales 4:3-Foto bleibt 4:3 und liegt
/// mittig über der Falz; nur ein echtes Panorama wird entsprechend breiter.
#[test]
fn spanning_photo_keeps_a_normal_aspect_ratio_and_sits_centred() {
    let mut book = Book::new();
    book.settings = Settings::default();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Normales Foto".to_owned(),
        pages: 3,
        photos: vec![
            photo("p1", 1200, 900, Weight::Medium),
            span_photo("span", 1200, 900, Weight::Large),
            photo("p2", 1000, 1000, Weight::Medium),
            photo("p3", 1000, 1000, Weight::Small),
        ],
    });
    let plan = solver::solve(&book);
    assert_eq!(plan.spans.len(), 1);
    let rect = plan.spans[0].rect_mm;
    let page_w = book.settings.page_width_mm;
    let margin = book.settings.margin_mm;

    assert!(
        rect.w < 2.0 * page_w - 2.0 * margin - 1.0,
        "nicht von ganz links bis ganz rechts: {rect:?}"
    );
    assert!(
        rect.x > margin + 1.0,
        "nicht linksbündig, sondern mittig: {rect:?}"
    );
    assert!(
        (f64::midpoint(rect.x, rect.right()) - page_w).abs() < EPS,
        "Falz liegt in der Bildmitte: {rect:?}"
    );
    assert!(
        (rect.aspect() - 4.0 / 3.0).abs() < 0.02,
        "Rahmen behält die native 4:3-Aspect-Ratio: {}",
        rect.aspect()
    );
    assert!(
        rect.x < page_w && rect.right() > page_w,
        "geht trotzdem über die Falz: {rect:?}"
    );
}

#[test]
fn panorama_is_wider_than_a_normal_photo() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Panorama".to_owned(),
        pages: 3,
        photos: vec![span_photo("wide", 3000, 1000, Weight::Large)],
    });
    let wide = solver::solve(&book).spans[0].rect_mm.w;
    book.sections[0].photos[0].px = (1200, 900);
    let normal = solver::solve(&book).spans[0].rect_mm.w;
    assert!(
        wide > normal * 1.5,
        "Panorama breiter als Normalfoto: {wide:.1} vs {normal:.1}"
    );
}

#[test]
fn every_photo_is_placed_exactly_once_with_spans() {
    let book = book_with_span(3, 4);
    let plan = solver::solve(&book);
    let mut placed: Vec<&str> = plan
        .pages
        .iter()
        .flat_map(|page| page.areas.iter())
        .map(|area| area.photo_id.as_str())
        .collect();
    placed.extend(plan.spans.iter().map(|span| span.photo_id.as_str()));
    placed.sort_unstable();
    let mut expected: Vec<&str> = book.sections[0]
        .photos
        .iter()
        .map(|photo| photo.id.as_str())
        .collect();
    expected.sort_unstable();
    assert_eq!(
        placed, expected,
        "jedes Foto genau einmal (Area oder Streifen)"
    );
}

/// Nutzerbeschluss 2026-12-04: das mittige Bild lässt links/rechts Platz —
/// der wird jetzt **gefüllt**. Geprüft in Spread-Koordinaten: keine Area
/// überlappt das Bild (2D), und es gibt Fotos oberhalb, unterhalb **und**
/// daneben. `page.areas` bleibt gewichtssortiert (L1.5).
#[test]
fn band_pages_wrap_the_image_with_photos() {
    let book = book_with_span(3, 12);
    let plan = solver::solve(&book);
    assert_eq!(plan.spans.len(), 1);
    let band = plan.spans[0].rect_mm;
    let width = book.settings.page_width_mm;
    let spreads = spread_indices(plan.pages.len());
    let (left, right) = spreads[plan.spans[0].spread_index];

    // Seitenkoordinaten → Spread-Koordinaten (linkes Blatt: x, rechtes: W+x).
    let to_spread = |page: &PageLayout, rect: Rect| -> Rect {
        if page.page_index % 2 == 0 {
            rect
        } else {
            Rect::new(rect.x + width, rect.y, rect.w, rect.h)
        }
    };

    let mut above = false;
    let mut below = false;
    let mut beside = false;
    for global in left.into_iter().chain(right) {
        let page = &plan.pages[global];
        assert!(!page.empty, "Band-Seite ist nicht leer markiert");
        assert!(page.areas.len() >= 3, "genug Fotos für alle Regionen");
        for area in &page.areas {
            let s = to_spread(page, area.rect_mm);
            assert!(
                !s.overlaps(band, EPS),
                "Area {s:?} überlappt das Bild {band:?} nicht"
            );
            above |= s.bottom() <= band.y + EPS;
            below |= s.y >= band.bottom() - EPS;
            beside |= s.y < band.bottom() - EPS
                && band.y < s.bottom() - EPS
                && (s.right() <= band.x + EPS || s.x >= band.right() - EPS);
        }
        let ratios: Vec<f64> = page
            .areas
            .iter()
            .map(|area| {
                book.sections
                    .iter()
                    .flat_map(|section| &section.photos)
                    .find(|photo| photo.id == area.photo_id)
                    .expect("Foto existiert im Buch")
                    .weight
                    .ratio(&book.settings)
            })
            .collect();
        assert!(
            ratios.windows(2).all(|pair| pair[0] >= pair[1] - EPS),
            "Gewicht fällt innerhalb der Seite: {ratios:?}"
        );
    }
    assert!(above, "Fotos oberhalb des Bildes");
    assert!(below, "Fotos unterhalb des Bildes");
    assert!(beside, "Fotos links/rechts neben dem Bild");
}

/// Auch bei nur zwei Fotos pro Blatt bleibt die Doppelseite ausgewogen: durch
/// die seitenabhängige Region-Reihenfolge stehen oben **und** unten Fotos,
/// statt dass beide Blätter dieselbe Zeile leer lassen.
#[test]
fn few_photos_still_fill_top_and_bottom_rows() {
    // Normales 4:3-Bild wie im Demo: die Seiten-Region ist die größte und
    // wird deshalb zuerst belegt.
    let mut book = Book::new();
    book.settings = Settings::default();
    let mut photos: Vec<Photo> = (0..6)
        .map(|index| photo(&format!("p{index}"), 1200, 900, Weight::Medium))
        .collect();
    photos.push(span_photo("span", 1200, 900, Weight::Large));
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Wenige Fotos".to_owned(),
        pages: 3,
        photos,
    });
    let plan = solver::solve(&book);
    assert_eq!(plan.spans.len(), 1);
    let band = plan.spans[0].rect_mm;
    let width = book.settings.page_width_mm;
    let spreads = spread_indices(plan.pages.len());
    let (left, right) = spreads[plan.spans[0].spread_index];
    let mut above = false;
    let mut below = false;
    let mut beside = false;
    for global in left.into_iter().chain(right) {
        let page = &plan.pages[global];
        assert!(page.areas.len() >= 2, "wenige Fotos je Band-Blatt");
        for area in &page.areas {
            let s = if page.page_index % 2 == 0 {
                area.rect_mm
            } else {
                Rect::new(
                    area.rect_mm.x + width,
                    area.rect_mm.y,
                    area.rect_mm.w,
                    area.rect_mm.h,
                )
            };
            assert!(!s.overlaps(band, EPS));
            let same_row = s.y < band.bottom() - EPS && band.y < s.bottom() - EPS;
            above |= s.bottom() <= band.y + EPS;
            below |= s.y >= band.bottom() - EPS;
            beside |= same_row;
        }
    }
    assert!(above, "oben liegt ein Foto");
    assert!(below, "unten liegt ein Foto");
    assert!(beside, "neben dem Bild liegt ein Foto");
}

/// Nutzerbeschluss 2026-12-04: bei einem normalen 4:3-Bild (wie im Demo)
/// stehen links **und** rechts des Bildes Fotos — kein weißer Streifen mehr.
#[test]
fn photos_fill_both_sides_of_a_normal_band() {
    let mut book = Book::new();
    book.settings = Settings::default();
    let mut photos: Vec<Photo> = (0..12)
        .map(|index| photo(&format!("p{index}"), 1200, 900, Weight::Medium))
        .collect();
    photos.push(span_photo("span", 1200, 900, Weight::Large));
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Mittiges 4:3-Bild".to_owned(),
        pages: 3,
        photos,
    });
    let plan = solver::solve(&book);
    assert_eq!(plan.spans.len(), 1);
    let band = plan.spans[0].rect_mm;
    let width = book.settings.page_width_mm;
    let spreads = spread_indices(plan.pages.len());
    let (left, right) = spreads[plan.spans[0].spread_index];

    let mut saw_left = false;
    let mut saw_right = false;
    for global in left.into_iter().chain(right) {
        let page = &plan.pages[global];
        for area in &page.areas {
            let s = if page.page_index % 2 == 0 {
                area.rect_mm
            } else {
                Rect::new(
                    area.rect_mm.x + width,
                    area.rect_mm.y,
                    area.rect_mm.w,
                    area.rect_mm.h,
                )
            };
            assert!(!s.overlaps(band, EPS));
            let same_row = s.y < band.bottom() - EPS && band.y < s.bottom() - EPS;
            saw_left |= same_row && s.right() <= band.x + EPS;
            saw_right |= same_row && s.x >= band.right() - EPS;
        }
    }
    assert!(saw_left, "links des Bildes liegt ein Foto");
    assert!(saw_right, "rechts des Bildes liegt ein Foto");
}

#[test]
fn span_flag_survives_layout_plan_serialization() {
    let book = book_with_span(4, 3);
    let plan = solver::solve(&book);
    let json = serde_json::to_string(&plan).expect("Plan serialisierbar");
    assert!(json.contains("\"spans\""));
    let restored: LayoutPlan = serde_json::from_str(&json).expect("Plan lesbar");
    assert_eq!(restored, plan);
    // Ein Plan ohne Streifen schreibt das Feld nicht (Golden bleibt bytegleich).
    let plain = solver::solve(&fixture(Settings::default()));
    let plain_json = serde_json::to_string(&plain).expect("Plan serialisierbar");
    assert!(!plain_json.contains("\"spans\""));
}
