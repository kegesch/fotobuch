//! L1-Invarianten (docs/VALIDATION.md): golden, keine Überlappung, Ränder,
//! Abstände, kein Strecken (Cutout-Viewport), **harte AR-Grenzen**
//! (Beschluss 2026-12-06), weiche Reihenfolge, Gewicht als Flächenschlüssel,
//! Seitenzahl, adaptives Falzbild.

use crate::{
    kernel::{
        layout::{
            cover_crop_uv, frame_aspect_bounds_with_cap, spread_indices, LayoutPlan, PageLayout,
            PlacedPhoto, Rect,
        },
        model::{
            Book, CropCenter, FrameSpace, ManualFrame, Photo, PhotoId, PhotoSize, Section,
            SectionId, Settings,
        },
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
            photo("p1", 4000, 3000, PhotoSize::Full),
            photo("p2", 1000, 2000, PhotoSize::ThreeQuarter),
            photo("p3", 2000, 2000, PhotoSize::Half),
            photo("p4", 3000, 1500, PhotoSize::Quarter),
            photo("p5", 1200, 800, PhotoSize::ThreeQuarter),
            photo("p6", 640, 480, PhotoSize::Full),
            photo("p7", 2000, 1000, PhotoSize::Half),
        ],
    });
    book
}

fn photo(id: &str, w: u32, h: u32, size: PhotoSize) -> Photo {
    Photo {
        id: PhotoId::from_literal(id),
        path: format!("{id}.jpg").into(),
        px: (w, h),
        exif_rot: 0,
        size,
        span: false,
        crop_center: CropCenter::default(),
        manual_frame: None,
        immich: None,
    }
}

fn span_photo(id: &str, w: u32, h: u32, size: PhotoSize) -> Photo {
    Photo {
        span: true,
        ..photo(id, w, h, size)
    }
}

/// Gruppiert Areas nach gemeinsamer Startkante: Zeilen an `y`, Spalten an `x`.
fn tight_groups(areas: &[PlacedPhoto], rows: bool) -> Vec<Vec<&PlacedPhoto>> {
    let start_of = |area: &PlacedPhoto| {
        if rows {
            area.rect_mm.y
        } else {
            area.rect_mm.x
        }
    };
    let mut groups: Vec<Vec<&PlacedPhoto>> = Vec::new();
    for area in areas {
        let start = start_of(area);
        match groups.iter().position(|group| {
            group
                .first()
                .is_some_and(|first| (start_of(first) - start).abs() < EPS)
        }) {
            Some(index) => groups[index].push(area),
            None => groups.push(vec![area]),
        }
    }
    groups
}

/// Harte AR-Regel (Beschluss 2026-12-06): kein Orientierungswechsel, Crop
/// höchstens 1,5× über das native Maß. Gilt für **alle** Rahmen inkl. Streifen.
fn photo_of<'a>(book: &'a Book, id: &PhotoId) -> &'a Photo {
    book.sections
        .iter()
        .flat_map(|section| &section.photos)
        .find(|photo| &photo.id == id)
        .expect("Foto existiert im Buch")
}

fn assert_frame_aspects(book: &Book, plan: &LayoutPlan) {
    for page in &plan.pages {
        for area in &page.areas {
            let source = photo_of(book, &area.photo_id);
            let (lower, upper) = frame_aspect_bounds_with_cap(
                source.aspect_ratio(),
                book.settings.max_aspect_factor,
            );
            let frame = area.rect_mm.aspect();
            assert!(
                frame >= lower - EPS && frame <= upper + EPS,
                "AR-Grenze verletzt: {} (Bild {:.3}) ⇒ Rahmen {:.3}, erlaubt {lower:.3}..{upper:.3}",
                area.photo_id.as_str(),
                source.aspect_ratio(),
                frame
            );
        }
    }
    for span in &plan.spans {
        let source = photo_of(book, &span.photo_id);
        let (lower, upper) =
            frame_aspect_bounds_with_cap(source.aspect_ratio(), book.settings.max_aspect_factor);
        let frame = span.rect_mm.aspect();
        assert!(
            frame >= lower - EPS && frame <= upper + EPS,
            "Streifen-AR-Grenze verletzt: {frame:.3}, erlaubt {lower:.3}..{upper:.3}"
        );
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
                    .size
                    .ratio()
            })
            .collect();
        assert!(
            ratios.windows(2).all(|pair| pair[0] >= pair[1] - EPS),
            "Gewicht priorisiert: Rahmenreihenfolge nach Größe sortiert: {ratios:?}"
        );
    }

    // Bündigkeit (L1.6, Beschluss 2026-12-13): Fotos einer Zeile teilen y,
    // Höhe und Start-x **oder** Fotos einer Spalte teilen x, Breite und
    // Start-y. Der Solver wählt pro Seite eine der beiden Varianten; die
    // Bänder (M4) und manuelle Rahmen sind bewusst ausgenommen. Zeilen/
    // Spalten selbst sind durch die generische Abstandsprüfung oben mit
    // mindestens gap_mm getrennt. L1.7 prüft die Flächenproportionalität.
    for page in &plan.pages {
        if page.empty {
            continue;
        }
        // Feste Rahmen (manuell gezogen oder `Full` mit nativer Querachse)
        // brechen die durchgehenden Zeilen-/Spaltenlinien bewusst — die
        // übrigen Fotos fließen um sie herum (Beschluss 2026-12-14).
        let has_fixed = page.areas.iter().any(|area| {
            book.sections
                .iter()
                .flat_map(|section| &section.photos)
                .any(|photo| {
                    photo.id == area.photo_id
                        && (photo.manual_frame.is_some() || photo.size.is_full())
                })
        });
        if has_fixed {
            continue;
        }
        let usable = solver::usable_rect(&book.settings, page.page_index);
        let row_tight = tight_groups(&page.areas, true).into_iter().all(|group| {
            let first = group[0].rect_mm;
            group
                .iter()
                .all(|area| (area.rect_mm.h - first.h).abs() < EPS)
                && (first.x - usable.x).abs() < EPS
        });
        let column_tight = tight_groups(&page.areas, false).into_iter().all(|group| {
            let first = group[0].rect_mm;
            group
                .iter()
                .all(|area| (area.rect_mm.w - first.w).abs() < EPS)
                && (first.y - usable.y).abs() < EPS
        });
        assert!(
            row_tight || column_tight,
            "weder zeilen- noch spaltenbündig auf Seite {}",
            page.page_index
        );
    }

    assert_frame_aspects(book, plan);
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
            .map(|i| {
                photo(
                    &format!("p{i}"),
                    1000 + i * 10,
                    800,
                    PhotoSize::ThreeQuarter,
                )
            })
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
            .map(|(index, &(w, h))| {
                photo(&format!("p{}", index + 1), w, h, PhotoSize::ThreeQuarter)
            })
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

/// Relative Größen sind der **Flächenschlüssel**: eine andere Größe muss den
/// Plan verändern und die Flächenanteile verschieben (Beschluss 2026-12-14;
/// L1.7 — `Settings.ratios` gibt es nicht mehr).
#[test]
fn photo_sizes_change_the_layout() {
    let mut book = fixture(Settings::default());
    let default_plan = solver::solve(&book);
    // p2 liegt neben einem `Full`-Rahmen und wird von dessen Restregion
    // bestimmt; p3 liegt auf einer reinen Auto-Seite und ist der echte Hebel.
    book.sections[0].photos[2].size = PhotoSize::Quarter;
    let changed_plan = solver::solve(&book);
    assert_ne!(
        default_plan, changed_plan,
        "Groessen muessen als Kostenterm wirken"
    );
    assert_invariants(&book, &changed_plan);
}

/// Beschluss 2026-12-06: bei **extrem gemischten** Seitenverhältnissen
/// (1:3 „Groß" neben 3:1 „Sehr klein") darf das Gewicht die harte AR-Grenze
/// nicht brechen. Früher (2026-12-03) erzwang die strikte Flächenbindung hier
/// invertierte, flache Rahmen. Jetzt gilt: Orientierung + 1,5×-Kappe sind
/// hart, das Gewicht wirkt nur noch **weich** — bleibt aber ein Kostenterm.
#[test]
fn extreme_aspects_never_invert_orientation() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Extreme".to_owned(),
        pages: 1,
        photos: vec![
            photo("tiny_wide", 3000, 1000, PhotoSize::Quarter),
            photo("large_tall", 1000, 3000, PhotoSize::Full),
            photo("medium", 2000, 2000, PhotoSize::ThreeQuarter),
            photo("small", 1000, 1000, PhotoSize::Half),
        ],
    });
    let plan = solver::solve(&book);
    assert_invariants(&book, &plan);
    assert_eq!(plan.pages[0].areas.len(), 4, "alle Fotos platziert");

    // Kein Hochkantbild im Querformat-Rahmen und umgekehrt (harte Regel).
    for area in &plan.pages[0].areas {
        let source = photo_of(&book, &area.photo_id);
        let native = source.aspect_ratio();
        let frame = area.rect_mm.aspect();
        assert!(
            !(native < 1.0 && frame > 1.0 + EPS || native > 1.0 && frame < 1.0 - EPS),
            "Orientierung umgekehrt: {} (Bild {native:.3}, Rahmen {frame:.3})",
            area.photo_id.as_str()
        );
    }
    // Trotz der Grenzen bleibt die Seite dicht belegt (kein langer Weißraum).
    let usable = solver::usable_rect(&book.settings, 1);
    let covered: f64 = plan.pages[0]
        .areas
        .iter()
        .map(|area| area.rect_mm.area())
        .sum();
    assert!(
        covered / usable.area() >= 0.90,
        "extreme Seite nur {:.1} % gefüllt",
        covered / usable.area() * 100.0
    );
    // Größe bleibt ein Kostenterm, auch wenn die AR-Grenze die Fläche
    // deckelt: eine Größenänderung muss den Plan verändern.
    book.sections[0].photos[2].size = PhotoSize::Quarter;
    let changed = solver::solve(&book);
    assert_ne!(plan, changed, "Größe wirkt auch bei extremen Aspekten");
    assert_invariants(&book, &changed);
}

/// Bei **vergleichbaren** Seitenverhältnissen ist das Gewicht weiterhin der
/// primäre Flächenschlüssel: Groß > Mittel > Klein > Sehr klein (L1.7,
/// „Gewicht weich" nach Beschluss 2026-12-06 — ohne feste 10:1-Bindung).
#[test]
fn frame_area_follows_weight_for_comparable_aspects() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Groesse".to_owned(),
        // Das `Full`-Foto füllt die Hauptachse; die drei kleineren liegen
        // auf der zweiten Seite, damit ihre Flächen vergleichbar bleiben
        // (Beschluss 2026-12-14).
        pages: 2,
        photos: vec![
            photo("large", 1200, 900, PhotoSize::Full),
            photo("medium", 1200, 900, PhotoSize::ThreeQuarter),
            photo("small", 1200, 900, PhotoSize::Half),
            photo("tiny", 1200, 900, PhotoSize::Quarter),
        ],
    });
    let plan = solver::solve(&book);
    assert_invariants(&book, &plan);
    let area_of = |id: &str| -> f64 {
        plan.pages
            .iter()
            .flat_map(|page| &page.areas)
            .find(|area| area.photo_id == PhotoId::from_literal(id))
            .expect("Foto platziert")
            .rect_mm
            .area()
    };
    let large = area_of("large");
    let medium = area_of("medium");
    let small = area_of("small");
    let tiny = area_of("tiny");
    // Auf einem fast quadratischen Blatt kann die harte Untergrenze
    // `f ≥ 1` mehrere Querformatbilder derselben Zeile auf quadratische
    // Rahmen festnageln — die kleinen Gewichte sind dann nicht weiter
    // unterscheidbar. Deshalb hier nur die **Dominanz des Großen** prüfen
    // („Gewicht weich", Beschluss 2026-12-06); die strikte 10:1-Bindung
    // von 2026-12-03 ist bewusst abgelöst.
    assert!(
        large > medium && large > small && large > tiny,
        "Groß dominiert: {large:.0} / {medium:.0} / {small:.0} / {tiny:.0}"
    );
    assert!(
        large > tiny * 2.0,
        "Groß deutlich größer als Sehr klein: {large:.0} vs {tiny:.0}"
    );
    // Größe bleibt Kostenterm: eine Größenänderung verschiebt den Plan.
    book.sections[0].photos[1].size = PhotoSize::Quarter;
    let changed = solver::solve(&book);
    assert_ne!(plan, changed, "Größe verändert den Plan");
    assert_invariants(&book, &changed);
}

/// Ein einzelnes Foto nutzt die **volle Breite** und so viel Höhe, wie die
/// harte AR-Grenze zulässt (Beschluss 2026-12-06): ein 4:3-Bild auf einem
/// fast quadratischen Blatt wird quadratisch statt gestreckt; der kleine
/// Reststreifen unten ist geometrisch unvermeidbar (L1.10 angepasst).
#[test]
fn single_photo_fills_its_slot() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "einzeln".to_owned(),
        pages: 1,
        // Hier geht es um das *Auto*-Layout: ein weiches Foto nutzt die volle
        // Breite. `Full` behält bewusst die native AR und füllt nicht 90 %.
        photos: vec![photo("p1", 4000, 3000, PhotoSize::ThreeQuarter)],
    });
    let plan = solver::solve(&book);
    assert_invariants(&book, &plan);
    assert_frame_aspects(&book, &plan);
    let rect = plan.pages[0].areas[0].rect_mm;
    let usable = solver::usable_rect(&book.settings, 1);
    assert!(
        (rect.w - usable.w).abs() < EPS,
        "einzelnes Foto nutzt die volle Breite: {rect:?}"
    );
    assert!(
        rect.area() / usable.area() >= 0.90,
        "einzelnes Foto belegt mind. 90 % der Nutzfläche: {rect:?}"
    );
}

/// Beschluss 2026-12-13: ein höheres Crop-Limit erlaubt drei 3:4-Hochformate
/// in einer Zeile, die die **volle** Nutzhöhe füllen. Mit dem Standard 1,5
/// bleibt die harte AR-Untergrenze bei `a/1,5 = 0,5` und die Zeile endet
/// entsprechend früher; bei `cap = 2` reicht `a/2 = 0,375` aus.
#[test]
fn higher_crop_limit_allows_three_portraits_to_fill_the_height() {
    let mut book = Book::new();
    book.settings.page_width_mm = 270.0;
    book.settings.page_height_mm = 205.0;
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Hochformate".to_owned(),
        pages: 1,
        photos: (0..3)
            .map(|index| photo(&format!("p{index}"), 3000, 4000, PhotoSize::ThreeQuarter))
            .collect(),
    });
    let usable = solver::usable_rect(&book.settings, 1);

    let narrow = solver::solve(&book);
    assert_invariants(&book, &narrow);
    let narrow_height = narrow.pages[0]
        .areas
        .iter()
        .map(|area| area.rect_mm.h)
        .fold(0.0_f64, f64::max);

    book.settings.max_aspect_factor = 2.0;
    let wide = solver::solve(&book);
    assert_invariants(&book, &wide);
    let wide_height = wide.pages[0]
        .areas
        .iter()
        .map(|area| area.rect_mm.h)
        .fold(0.0_f64, f64::max);

    assert!(
        wide_height > narrow_height + 1.0,
        "höheres Limit füllt mehr Höhe: {narrow_height:.1} → {wide_height:.1}"
    );
    assert!(
        (wide_height - usable.h).abs() < EPS,
        "drei Hochformate füllen die volle Nutzhöhe: {wide_height:.1} statt {:.1}",
        usable.h
    );
    for area in &wide.pages[0].areas {
        let source = photo_of(&book, &area.photo_id);
        let (lo, hi) =
            frame_aspect_bounds_with_cap(source.aspect_ratio(), book.settings.max_aspect_factor);
        assert!(
            area.rect_mm.aspect() >= lo - EPS && area.rect_mm.aspect() <= hi + EPS,
            "AR-Grenze bei cap=2 verletzt: {}",
            area.rect_mm.aspect()
        );
    }
}

/// Beschluss 2026-12-13: auf gemischten Seiten (großes Hochformat neben
/// kleineren Querformaten) gewinnt die Spaltenvariante. Beide Varianten werden
/// mit derselben Kostenfunktion bewertet; die Spalte muss einen **streng**
/// besseren Score haben, und der daraus erzeugte Plan hält weiterhin alle
/// L1-Invarianten (kein Strecken, Ränder, `gap_mm`, AR, Gewicht).
#[test]
fn columns_beat_rows_on_mixed_pages() {
    let mut book = Book::new();
    book.settings.page_width_mm = 270.0;
    book.settings.page_height_mm = 205.0;
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Gemischt".to_owned(),
        pages: 1,
        photos: vec![
            // Reines Auto-Fixture für Zeilen-vs-Spalten: kein `Full`-Rahmen,
            // sonst bestimmt der feste Rahmen die Bündigkeit.
            photo("large_tall", 1000, 2000, PhotoSize::ThreeQuarter),
            photo("medium_tall", 1200, 1800, PhotoSize::ThreeQuarter),
            photo("small_square", 1400, 1400, PhotoSize::Half),
            photo("tiny_wide", 2000, 1000, PhotoSize::Quarter),
        ],
    });
    let usable = solver::usable_rect(&book.settings, 1);
    let (row_score, column_score) =
        solver::variant_scores(&book.sections[0].photos, &book.settings, usable);
    assert!(
        column_score < row_score - 1e-9,
        "Spalte muss besser sein: Zeilen {row_score:.4}, Spalten {column_score:.4}"
    );

    let plan = solver::solve(&book);
    assert_invariants(&book, &plan);
    let columns = tight_groups(&plan.pages[0].areas, false);
    assert!(
        columns.iter().any(|group| group.len() >= 2),
        "mindestens eine Spalte mit mehreren Fotos"
    );
    assert!(
        !tight_groups(&plan.pages[0].areas, true)
            .iter()
            .all(|group| {
                let first = group[0].rect_mm;
                group
                    .iter()
                    .all(|area| (area.rect_mm.h - first.h).abs() < EPS)
            }),
        "Plan ist nicht nur zeilenbündig"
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
            .map(|index| photo(&format!("p{index}"), 500, 1000, PhotoSize::ThreeQuarter))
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

/// Jede Zeile endet bündig an `usable.right()`, jede Spalte bündig an
/// `usable.bottom()` — kein einseitiger weißer Streifen, die Fläche wird von
/// den Rahmen (mit `<cutout>`-Viewport) gefüllt (L1.6, Beschluss 2026-12-13).
#[test]
fn bands_fill_the_usable_extent() {
    let book = fixture(Settings::default());
    let plan = solver::solve(&book);
    for page in &plan.pages {
        if page.empty {
            continue;
        }
        // `Full`-Fotos sind feste Rahmen; um sie herum gibt es keine
        // durchgehenden Zeilen-/Spaltenlinien (Beschluss 2026-12-14).
        if page.areas.iter().any(|area| {
            book.sections
                .iter()
                .flat_map(|section| &section.photos)
                .any(|photo| photo.id == area.photo_id && photo.size.is_full())
        }) {
            continue;
        }
        let usable = solver::usable_rect(&book.settings, page.page_index);
        let rows = tight_groups(&page.areas, true);
        let columns = tight_groups(&page.areas, false);
        let row_tight = rows.iter().all(|group| {
            let first = group[0].rect_mm;
            group
                .iter()
                .all(|area| (area.rect_mm.h - first.h).abs() < EPS)
                && (first.x - usable.x).abs() < EPS
        });
        let column_tight = columns.iter().all(|group| {
            let first = group[0].rect_mm;
            group
                .iter()
                .all(|area| (area.rect_mm.w - first.w).abs() < EPS)
                && (first.y - usable.y).abs() < EPS
        });
        assert!(
            row_tight || column_tight,
            "Seite {} ist weder zeilen- noch spaltenbündig",
            page.page_index
        );
        if row_tight {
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
        } else {
            for column in columns.iter().filter(|column| column.len() >= 2) {
                let bottom = column
                    .iter()
                    .map(|area| area.rect_mm.bottom())
                    .fold(f64::NEG_INFINITY, f64::max);
                assert!(
                    (bottom - usable.bottom()).abs() < EPS,
                    "Spalte auf Seite {} endet bei {bottom:.2} statt {:.2}",
                    page.page_index,
                    usable.bottom()
                );
            }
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
        .map(|photo| photo.size.ratio())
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
            .map(|index| photo(&format!("p{index}"), 1200, 800, PhotoSize::ThreeQuarter))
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
                let ratio = PhotoSize::all()[(rng.next() % 4) as usize];
                photo(
                    &format!("r{case}-{index}"),
                    400 + (rng.next() % 4000) as u32,
                    300 + (rng.next() % 3000) as u32,
                    ratio,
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

/// Property-Test für **Band-Bücher**: zufällige Aspekte, Gewichte, Seitenzahlen
/// und Span-Flags ⇒ AR-Grenzen, kein Foto-Verlust, keine Überlappung mit dem
/// Streifen. Läuft bewusst ohne `assert_invariants` (dessen Bündigkeits-Check
/// gilt nur für normale Seiten, L1.6-Ausnahme).
#[test]
fn property_band_books_keep_every_photo_and_frame_aspects() {
    let mut rng = Lcg(0x5A17_2026);
    for case in 0..30 {
        let pages = 2 + (rng.next() % 5) as u16;
        let max_photos = usize::from(pages) * MAX_PHOTOS_PER_PAGE;
        let photo_count =
            1 + usize::try_from(rng.next() % u64::try_from(max_photos).unwrap_or(1)).unwrap_or(0);
        let mut book = Book::new();
        book.settings.gap_mm = 2.0 + (rng.next() % 60) as f64 / 10.0;
        book.settings.margin_mm = 5.0 + (rng.next() % 60) as f64 / 10.0;
        book.settings.gutter_mm = (rng.next() % 200) as f64 / 10.0;
        let mut photos: Vec<Photo> = (0..photo_count)
            .map(|index| {
                let ratio = PhotoSize::all()[(rng.next() % 4) as usize];
                photo(
                    &format!("b{case}-{index}"),
                    300 + (rng.next() % 4000) as u32,
                    300 + (rng.next() % 4000) as u32,
                    ratio,
                )
            })
            .collect();
        // Genau ein zufällig gewähltes Foto spannt über die Falz.
        let span_index =
            usize::try_from(rng.next() % u64::try_from(photo_count).unwrap_or(1)).unwrap_or(0);
        photos[span_index].span = true;
        book.sections.push(Section {
            id: SectionId::from_literal(&format!("s{case}")),
            name: format!("Band {case}"),
            pages,
            photos,
        });

        let plan = solver::solve(&book);
        assert_frame_aspects(&book, &plan);

        // Jedes Foto genau einmal: Area oder Streifen.
        let mut placed: Vec<&str> = plan
            .pages
            .iter()
            .flat_map(|page| page.areas.iter())
            .map(|area| area.photo_id.as_str())
            .chain(plan.spans.iter().map(|span| span.photo_id.as_str()))
            .collect();
        placed.sort_unstable();
        let mut expected: Vec<&str> = book.sections[0]
            .photos
            .iter()
            .map(|photo| photo.id.as_str())
            .collect();
        expected.sort_unstable();
        assert_eq!(placed, expected, "jedes Foto genau einmal (Fall {case})");

        // Keine Area überlappt einen Streifen (2D, Spread-Koordinaten).
        // Nur die beiden Blätter **dieses** Spreads prüfen — andere Spreads
        // liegen im selben Koordinatenbereich, gehören aber nicht dazu.
        let width = book.settings.page_width_mm;
        let spreads = spread_indices(plan.pages.len());
        for span in &plan.spans {
            let (left, right) = spreads[span.spread_index];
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
                    assert!(
                        !s.overlaps(span.rect_mm, EPS),
                        "Fall {case}: Area {s:?} überlappt Streifen {:?}",
                        span.rect_mm
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Manuelle Rahmen-Korrektur (Beschluss 2026-12-12)
// ---------------------------------------------------------------------------

fn page_frame(rect: Rect) -> ManualFrame {
    ManualFrame {
        space: FrameSpace::Page,
        rect_mm: rect,
    }
}

#[test]
fn manual_frame_is_preserved_while_other_photos_reflow() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Manuell".to_owned(),
        pages: 1,
        photos: (0..5)
            .map(|index| {
                photo(
                    &format!("m{index}"),
                    1200 + u32::try_from(index * 100).unwrap_or(0),
                    900,
                    PhotoSize::all()[index % 4],
                )
            })
            .collect(),
    });
    let automatic = solver::solve(&book);
    let rect = Rect::new(22.0, 22.0, 120.0, 60.0);
    book.sections[0].photos[0].manual_frame = Some(page_frame(rect));
    let plan = solver::solve(&book);
    assert_ne!(plan, automatic, "die übrigen Fotos werden neu angeordnet");
    let placed = plan.pages[0]
        .areas
        .iter()
        .find(|area| area.photo_id == PhotoId::from_literal("m0"))
        .expect("manuelles Foto platziert");
    assert!((placed.rect_mm.x - rect.x).abs() < EPS);
    assert!((placed.rect_mm.y - rect.y).abs() < EPS);
    assert!((placed.rect_mm.w - rect.w).abs() < EPS);
    assert!((placed.rect_mm.h - rect.h).abs() < EPS);
    assert_invariants(&book, &plan);
}

#[test]
fn manual_resize_changes_the_crop_size_without_stretching() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Crop".to_owned(),
        pages: 1,
        photos: vec![photo("p", 1200, 900, PhotoSize::Full)],
    });
    book.sections[0].photos[0].manual_frame = Some(page_frame(Rect::new(22.0, 22.0, 166.0, 83.0)));
    let plan = solver::solve(&book);
    let rect = plan.pages[0].areas[0].rect_mm;
    let uv = cover_crop_uv(rect, 4.0 / 3.0);
    assert!((uv.w - 1.0).abs() < EPS);
    assert!((uv.h - 2.0 / 3.0).abs() < 1e-6);
    assert!(((uv.w / uv.h) * (4.0 / 3.0) - rect.aspect()).abs() < 1e-6);
    assert_invariants(&book, &plan);
}

/// Ein sehr großer Nutzer-Rahmen wird seit 2026-12-13 nie mehr verworfen:
/// die übrigen Fotos bekommen notfalls schmale Rest-Slots, statt den
/// manuellen Rahmen zugunsten des Auto-Layouts zu opfern. Alle harten
/// Invarianten (Abstand, AR, Ränder, kein Verlust) bleiben erhalten.
#[test]
fn oversized_manual_frame_is_kept_and_all_photos_are_still_placed() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Zu groß".to_owned(),
        pages: 1,
        photos: (0..4)
            .map(|index| photo(&format!("p{index}"), 1200, 900, PhotoSize::ThreeQuarter))
            .collect(),
    });
    let manual = Rect::new(10.0, 10.0, 190.0, 190.0);
    book.sections[0].photos[0].manual_frame = Some(page_frame(manual));
    let plan = solver::solve(&book);
    let placed = plan.pages[0]
        .areas
        .iter()
        .find(|area| area.photo_id == PhotoId::from_literal("p0"))
        .expect("manuelles Foto platziert");
    // Gegenüber der Nutzfläche minimal geklemmt, aber nicht aufgegeben.
    assert!((placed.rect_mm.w - 178.0).abs() < EPS);
    assert!((placed.rect_mm.h - 178.0).abs() < EPS);
    assert_eq!(plan.photo_count(), 4, "kein Foto geht verloren");
    assert_invariants(&book, &plan);
}

/// Regression 2026-12-13: Zieht man den Rahmen eines Fotos, dürfen die
/// manuellen Rahmen der übrigen Fotos nicht auf Auto-Größe zurückspringen.
/// Früher führte ein einziger schmaler Auto-Rahmen (< `min_slot_mm`) zum
/// Total-Fallback der ganzen Seite — alle Nutzer-Rahmen waren weg.
#[test]
fn resizing_one_manual_frame_keeps_all_other_manual_frames() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Manual".to_owned(),
        pages: 1,
        photos: (0..8)
            .map(|index| photo(&format!("p{index}"), 1200, 900, PhotoSize::ThreeQuarter))
            .collect(),
    });
    let first = Rect::new(25.0, 25.0, 60.0, 45.0);
    let second = Rect::new(100.0, 100.0, 60.0, 45.0);
    book.sections[0].photos[0].manual_frame = Some(page_frame(first));
    book.sections[0].photos[1].manual_frame = Some(page_frame(second));

    let frame_of = |plan: &LayoutPlan, id: &str| -> Option<Rect> {
        plan.pages[0]
            .areas
            .iter()
            .find(|area| area.photo_id == PhotoId::from_literal(id))
            .map(|area| area.rect_mm)
    };
    let initial = solver::solve(&book);
    assert_eq!(frame_of(&initial, "p0"), Some(first));
    assert_eq!(frame_of(&initial, "p1"), Some(second));

    // Ein Zug an p1 darf p0s Rahmen nicht verlieren.
    let enlarged = Rect::new(100.0, 100.0, 80.0, 60.0);
    book.sections[0].photos[1].manual_frame = Some(page_frame(enlarged));
    let changed = solver::solve(&book);
    assert_eq!(frame_of(&changed, "p0"), Some(first));
    assert_eq!(frame_of(&changed, "p1"), Some(enlarged));
    assert_invariants(&book, &changed);
}

/// Der Settings-Cap gilt ausschließlich für das Auto-Layout. Ein manuell
/// extrem flach gezogener Rahmen bleibt auch bei Standard-Settings (1,5)
/// exakt erhalten (Beschluss 2026-12-13, ausdrückliche Nutzer-Freigabe).
#[test]
fn manual_frame_is_not_capped_by_the_auto_layout_setting() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Manuell breit".to_owned(),
        pages: 1,
        photos: vec![
            photo("wide", 1200, 900, PhotoSize::Full),
            photo("other", 1200, 900, PhotoSize::Half),
        ],
    });
    let extreme = Rect::new(25.0, 25.0, 160.0, 30.0);
    book.sections[0].photos[0].manual_frame = Some(page_frame(extreme));
    let plan = solver::solve(&book);
    let placed = plan.pages[0]
        .areas
        .iter()
        .find(|area| area.photo_id == PhotoId::from_literal("wide"))
        .expect("manuelles Foto platziert");
    assert_eq!(placed.rect_mm, extreme);
}

#[test]
fn conflicting_manual_frames_never_overlap() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Konflikt".to_owned(),
        pages: 1,
        photos: vec![
            photo("a", 1200, 900, PhotoSize::Full),
            photo("b", 1200, 900, PhotoSize::ThreeQuarter),
            photo("c", 1200, 900, PhotoSize::Half),
        ],
    });
    let rect = Rect::new(30.0, 30.0, 100.0, 50.0);
    book.sections[0].photos[0].manual_frame = Some(page_frame(rect));
    book.sections[0].photos[1].manual_frame = Some(page_frame(rect));
    let plan = solver::solve(&book);
    assert_invariants(&book, &plan);
    let a = plan.pages[0]
        .areas
        .iter()
        .find(|area| area.photo_id == PhotoId::from_literal("a"))
        .expect("a platziert");
    let b = plan.pages[0]
        .areas
        .iter()
        .find(|area| area.photo_id == PhotoId::from_literal("b"))
        .expect("b platziert");
    assert!(!a.rect_mm.overlaps(b.rect_mm, EPS));
}

#[test]
fn several_manual_frames_keep_gaps_to_each_other_and_to_auto_frames() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Mehrere Rahmen".to_owned(),
        pages: 1,
        photos: (0..6)
            .map(|index| photo(&format!("p{index}"), 1200, 900, PhotoSize::ThreeQuarter))
            .collect(),
    });
    for (index, rect) in [
        Rect::new(22.0, 22.0, 80.0, 40.0),
        Rect::new(120.0, 22.0, 60.0, 60.0),
        Rect::new(22.0, 100.0, 100.0, 50.0),
    ]
    .into_iter()
    .enumerate()
    {
        book.sections[0].photos[index].manual_frame = Some(page_frame(rect));
    }
    let plan = solver::solve(&book);
    assert_invariants(&book, &plan);
    for index in 0..3 {
        let id = PhotoId::from_literal(&format!("p{index}"));
        assert!(plan.pages[0].areas.iter().any(|area| area.photo_id == id));
    }
}

#[test]
fn manual_frame_follows_its_photo_when_pagination_changes_the_page() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Seitenwechsel".to_owned(),
        pages: 2,
        photos: (0..4)
            .map(|index| photo(&format!("p{index}"), 1200, 900, PhotoSize::ThreeQuarter))
            .collect(),
    });
    let rect = Rect::new(22.0, 22.0, 120.0, 60.0);
    book.sections[0].photos[0].manual_frame = Some(page_frame(rect));
    let moved = book.sections[0].photos.remove(0);
    book.sections[0].photos.push(moved);
    let plan = solver::solve(&book);
    let page = plan
        .pages
        .iter()
        .find(|page| {
            page.areas
                .iter()
                .any(|area| area.photo_id == PhotoId::from_literal("p0"))
        })
        .expect("p0 platziert");
    assert_eq!(page.page_index, 2);
    let placed = page
        .areas
        .iter()
        .find(|area| area.photo_id == PhotoId::from_literal("p0"))
        .expect("p0 auf Seite 2");
    assert!((placed.rect_mm.w - rect.w).abs() < EPS);
    assert!((placed.rect_mm.h - rect.h).abs() < EPS);
    assert_invariants(&book, &plan);
}

#[test]
fn manual_page_frame_also_works_on_a_band_page() {
    let mut book = book_with_span(3, 6);
    let automatic = solver::solve(&book);
    let (left, right) = spread_indices(automatic.pages.len())[automatic.spans[0].spread_index];
    let band_page = left.or(right).expect("vollständiger Spread");
    let area = automatic.pages[band_page]
        .areas
        .iter()
        .find(|area| {
            automatic
                .spans
                .iter()
                .all(|span| span.photo_id != area.photo_id)
        })
        .expect("normales Foto auf einer Band-Seite");
    let photo_id = area.photo_id.clone();
    // 30×30 mm bleibt auch mit dem um `gap_mm` erweiterten Streifen-Hindernis
    // konfliktfrei (der Streifen kann je nach Variante tiefer sitzen).
    let rect = Rect::new(area.rect_mm.x, area.rect_mm.y, 30.0, 30.0);
    book.sections[0]
        .photos
        .iter_mut()
        .find(|photo| photo.id == photo_id)
        .expect("Foto")
        .manual_frame = Some(page_frame(rect));
    let plan = solver::solve(&book);
    let page = plan
        .pages
        .iter()
        .find(|page| page.areas.iter().any(|area| area.photo_id == photo_id))
        .expect("manuelles Foto platziert");
    let placed = page
        .areas
        .iter()
        .find(|area| area.photo_id == photo_id)
        .expect("manuelles Foto auf der Band-Seite");
    assert!((placed.rect_mm.w - rect.w).abs() < EPS);
    assert!((placed.rect_mm.h - rect.h).abs() < EPS);
    assert_frame_aspects(&book, &plan);
    let span = &plan.spans[0];
    let spread_rect = if page.page_index % 2 == 0 {
        placed.rect_mm
    } else {
        Rect::new(
            placed.rect_mm.x + book.settings.page_width_mm,
            placed.rect_mm.y,
            placed.rect_mm.w,
            placed.rect_mm.h,
        )
    };
    assert!(!spread_rect.overlaps(span.rect_mm, EPS));
}

#[test]
fn manual_span_frame_is_used_and_keeps_all_other_photos_around_it() {
    let mut book = book_with_span(3, 6);
    let rect = Rect::new(100.0, 40.0, 220.0, 110.0);
    book.sections[0]
        .photos
        .iter_mut()
        .find(|photo| photo.id == PhotoId::from_literal("big"))
        .expect("Streifen-Foto")
        .manual_frame = Some(ManualFrame {
        space: FrameSpace::Spread,
        rect_mm: rect,
    });
    let plan = solver::solve(&book);
    assert_eq!(plan.spans.len(), 1);
    assert!((plan.spans[0].rect_mm.x - rect.x).abs() < EPS);
    assert!((plan.spans[0].rect_mm.y - rect.y).abs() < EPS);
    assert!((plan.spans[0].rect_mm.w - rect.w).abs() < EPS);
    assert!((plan.spans[0].rect_mm.h - rect.h).abs() < EPS);
    assert_frame_aspects(&book, &plan);
    let spreads = spread_indices(plan.pages.len());
    let (left, right) = spreads[plan.spans[0].spread_index];
    for global in left.into_iter().chain(right) {
        let page = &plan.pages[global];
        for area in &page.areas {
            let spread_rect = if page.page_index % 2 == 0 {
                area.rect_mm
            } else {
                Rect::new(
                    area.rect_mm.x + book.settings.page_width_mm,
                    area.rect_mm.y,
                    area.rect_mm.w,
                    area.rect_mm.h,
                )
            };
            assert!(!spread_rect.overlaps(rect, EPS));
        }
    }
    let mut placed: Vec<&str> = plan
        .pages
        .iter()
        .flat_map(|page| page.areas.iter())
        .map(|area| area.photo_id.as_str())
        .chain(plan.spans.iter().map(|span| span.photo_id.as_str()))
        .collect();
    placed.sort_unstable();
    let mut expected: Vec<&str> = book.sections[0]
        .photos
        .iter()
        .map(|photo| photo.id.as_str())
        .collect();
    expected.sort_unstable();
    assert_eq!(placed, expected);
}

// ---------------------------------------------------------------------------
// M4: Doppelseiten + Streifen über die Falz
// ---------------------------------------------------------------------------

fn book_with_span(pages: u16, normal_count: usize) -> Book {
    let mut photos: Vec<Photo> = (0..normal_count)
        .map(|index| photo(&format!("p{index}"), 1000, 800, PhotoSize::ThreeQuarter))
        .collect();
    photos.push(span_photo("big", 3000, 1000, PhotoSize::Full));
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
    assert!(plan.spans.is_empty(), "ohne span-Flag keine Spans im Plan");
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
            photo("p1", 1200, 900, PhotoSize::ThreeQuarter),
            span_photo("span", 1200, 900, PhotoSize::Full),
            photo("p2", 1000, 1000, PhotoSize::ThreeQuarter),
            photo("p3", 1000, 1000, PhotoSize::Half),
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
        photos: vec![span_photo("wide", 3000, 1000, PhotoSize::Full)],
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
                    .size
                    .ratio()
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
        .map(|index| photo(&format!("p{index}"), 1200, 900, PhotoSize::ThreeQuarter))
        .collect();
    photos.push(span_photo("span", 1200, 900, PhotoSize::Full));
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
        .map(|index| photo(&format!("p{index}"), 1200, 900, PhotoSize::ThreeQuarter))
        .collect();
    photos.push(span_photo("span", 1200, 900, PhotoSize::Full));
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

// ---------------------------------------------------------------------------
// Beschluss 2026-12-06: adaptives Falzbild + harte AR-Grenzen auf Band-Seiten
// ---------------------------------------------------------------------------

/// Ein Spread ohne Restbilder ⇒ das mittige Bild wächst auf die **volle**
/// Nutzhöhe; mit vielen Restbildern bleibt es bei 50 %. Dazwischen fällt die
/// Höhe monoton (Nutzerbefund 2026-12-06: keine langen weißen Streifen oben
/// und unten, wenn zu wenige Bilder da sind).
#[test]
fn band_grows_adaptively_with_the_number_of_surrounding_photos() {
    let usable_h = Settings::default().page_height_mm - 2.0 * Settings::default().margin_mm;
    let band_height = |normal: usize| -> f64 {
        let mut book = Book::new();
        book.settings = Settings::default();
        let mut photos: Vec<Photo> = (0..normal)
            .map(|index| photo(&format!("p{index}"), 1200, 900, PhotoSize::ThreeQuarter))
            .collect();
        photos.push(span_photo("span", 1200, 900, PhotoSize::Full));
        book.sections.push(Section {
            id: SectionId::from_literal("s1"),
            name: "Wachstum".to_owned(),
            pages: 3,
            photos,
        });
        let plan = solver::solve(&book);
        assert_eq!(plan.spans.len(), 1, "genau ein Streifen");
        plan.spans[0].rect_mm.h
    };
    let empty = band_height(0);
    let few = band_height(2);
    let many = band_height(12);
    assert!(
        (empty - usable_h).abs() < EPS,
        "ohne Restbilder volle Nutzhöhe: {empty:.1} vs {usable_h:.1}"
    );
    assert!(
        few >= usable_h * 0.80,
        "bei wenigen Restbildern fast voll: {few:.1} von {usable_h:.1}"
    );
    assert!(
        (many - usable_h * 0.50).abs() < 1.0,
        "bei vielen Restbildern 50 %: {many:.1}"
    );
    assert!(
        empty > few && few > many,
        "Höhe fällt monoton mit der Restbildzahl: {empty:.1} / {few:.1} / {many:.1}"
    );
}

/// Auch die Rahmen **rund um** das Falzbild und das Falzbild selbst halten
/// die harte AR-Regel ein (kein Orientierungswechsel, max. 1,5× Crop).
#[test]
fn band_pages_respect_frame_aspect_bounds() {
    let book = book_with_span(3, 12);
    let plan = solver::solve(&book);
    assert_frame_aspects(&book, &plan);
    // Zusätzlich: kein Bereich überlappt das Bild (2D, Spread-Koordinaten).
    // Nur die **beiden Blätter dieses Spreads** prüfen — Seite 1 ist eine
    // einzelne rechte Seite und gehört zu einem anderen Spread.
    let width = book.settings.page_width_mm;
    let band = plan.spans[0].rect_mm;
    let spreads = spread_indices(plan.pages.len());
    let (left, right) = spreads[plan.spans[0].spread_index];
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
            assert!(!s.overlaps(band, EPS), "Area {s:?} überlappt Bild {band:?}");
        }
    }
}

/// Regression für den Nutzerbefund: ein Hochkantbild darf **nie** in einen
/// breit-flachen Querformat-Rahmen gezwungen werden — auch nicht in den
/// Regionen rund ums Falzbild.
#[test]
fn portrait_photo_never_gets_a_flat_frame_around_the_band() {
    let mut book = Book::new();
    book.settings = Settings::default();
    let mut photos: Vec<Photo> = (0..8)
        .map(|index| photo(&format!("p{index}"), 1000, 2000, PhotoSize::ThreeQuarter))
        .collect();
    photos.push(span_photo("span", 1200, 900, PhotoSize::Full));
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Hochkant".to_owned(),
        pages: 3,
        photos,
    });
    let plan = solver::solve(&book);
    assert_frame_aspects(&book, &plan);
    for page in &plan.pages {
        for area in &page.areas {
            assert!(
                area.rect_mm.aspect() <= 1.0 + EPS,
                "Hochkantbild {} im Querformat-Rahmen {:.3}",
                area.photo_id.as_str(),
                area.rect_mm.aspect()
            );
        }
    }
}

// ---------------------------------------------------------------------------
// L1.24 — Relative Größen (Beschluss 2026-12-14)
// ---------------------------------------------------------------------------

/// `Full` spannt bei Hochkant die volle Nutzhöhe und bei Quer die volle
/// Nutzbreite. Die andere Achse bleibt innerhalb der harten AR-Grenzen.
#[test]
fn full_size_spans_the_entire_page_axis() {
    let usable = solver::usable_rect(&Settings::default(), 1);
    for (portrait, expected_axis) in [(true, usable.h), (false, usable.w)] {
        let mut book = Book::new();
        let px = if portrait { (900, 1200) } else { (1200, 900) };
        book.sections.push(Section {
            id: SectionId::from_literal("s1"),
            name: "Full".to_owned(),
            pages: 1,
            photos: vec![photo("full", px.0, px.1, PhotoSize::Full)],
        });
        let plan = solver::solve(&book);
        assert_invariants(&book, &plan);
        let rect = plan.pages[0].areas[0].rect_mm;
        let actual = if portrait { rect.h } else { rect.w };
        assert!(
            (actual - expected_axis).abs() < EPS,
            "volle Achse nicht erreicht: {actual:.1} vs {expected_axis:.1}"
        );
        let source = book.sections[0].photos[0].aspect_ratio();
        let (lo, hi) = frame_aspect_bounds_with_cap(source, book.settings.max_aspect_factor);
        assert!(rect.aspect() >= lo - EPS && rect.aspect() <= hi + EPS);
    }
}

/// Mehr `Full`-Constraints als Seiten: die überschüssigen werden zurückgenommen
/// (kein Foto-Verlust, keine Quetsch-Rahmen unter `min_slot_mm`).
#[test]
fn excess_full_constraints_are_relaxed_without_losing_photos() {
    let mut book = Book::new();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Zu viele".to_owned(),
        pages: 1,
        photos: (0..3)
            .map(|index| photo(&format!("p{index}"), 1200, 900, PhotoSize::Full))
            .collect(),
    });
    let plan = solver::solve(&book);
    assert_eq!(plan.photo_count(), 3, "alle Fotos platziert");
    assert_invariants(&book, &plan);
    for page in &plan.pages {
        for area in &page.areas {
            assert!(
                area.rect_mm.w >= book.settings.min_slot_mm - EPS
                    && area.rect_mm.h >= book.settings.min_slot_mm - EPS,
                "Foto in einen Reststreifen gequetscht: {:?}",
                area.rect_mm
            );
        }
    }
}
