//! L1-Golden-Test: feste Fixture, deterministischer Solver, diffbarer Snapshot.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss
)]

use std::{fs, path::Path};

use fotobuch::{
    kernel::{
        layout::{frame_aspect_bounds, LayoutPlan, FRAME_ASPECT_CAP},
        model::{Book, CropCenter, Photo, PhotoId, PhotoSize, Section, SectionId, Settings},
    },
    slices::layout::{metrics, solver},
};

fn photo(id: &str, w: u32, h: u32, size: PhotoSize, rot: u16) -> Photo {
    Photo {
        id: PhotoId::from_literal(id),
        path: format!("C:/Bilder/{id}.jpg").into(),
        px: (w, h),
        exif_rot: rot,
        size,
        span: false,
        crop_center: CropCenter::default(),
        manual_frame: None,
        immich: None,
    }
}

fn fixture() -> Book {
    let mut book = Book::new();
    book.settings = Settings::default();
    book.sections.push(Section {
        id: SectionId::from_literal("s-golden"),
        name: "Golden".to_owned(),
        pages: 3,
        photos: vec![
            photo("g1", 4000, 3000, PhotoSize::Full, 0),
            photo("g2", 1000, 2000, PhotoSize::ThreeQuarter, 90),
            photo("g3", 2000, 2000, PhotoSize::Half, 0),
            photo("g4", 3000, 1500, PhotoSize::Quarter, 0),
            photo("g5", 1200, 800, PhotoSize::ThreeQuarter, 270),
            photo("g6", 640, 480, PhotoSize::Full, 0),
        ],
    });
    book
}

/// Füllgrad des Goldens (Nutzfläche abzüglich Ränder/Falz). Ohne Cropping und
/// Strecken bleibt eine geometrische Obergrenze, deshalb 70 % pro Seite und
/// 85 % im Mittel statt 100 %.
fn page_fills(plan: &LayoutPlan, settings: &Settings) -> Vec<f64> {
    let usable = solver::usable_rect(settings, 1);
    plan.pages
        .iter()
        .filter(|page| !page.empty)
        .map(|page| {
            let covered: f64 = page.areas.iter().map(|area| area.rect_mm.area()).sum();
            covered / usable.area()
        })
        .collect()
}

#[test]
fn golden_pages_are_densely_filled() {
    let book = fixture();
    let plan = solver::solve(&book);
    let fills = page_fills(&plan, &book.settings);
    assert!(
        fills.iter().all(|&fill| fill >= 0.70),
        "jede Seite muss mind. 70 % der Nutzfläche belegen: {fills:?}"
    );
    let average = fills.iter().sum::<f64>() / fills.len() as f64;
    assert!(
        average >= 0.85,
        "Golden-Mittelwert {:.1} % unter 85 %: {fills:?}",
        average * 100.0
    );
}

/// Snapshot-Update 2026-12-13 (Beschluss: Spaltenvariante): Seite 2 wechselt
/// von zwei Zeilen zu zwei Spalten. Bewusst aktualisiert, weil die Metriken
/// **messbar besser** sind (L1.17): frei `0.0584 → 0.0565`, Crop
/// `0.3056 → 0.2737` (gewichtet `0.2857 → 0.2530`), max `0.3333 → 0.3333`,
/// Fitness `0.3666 → 0.3324`. Kein Strecken, alle AR-Grenzen und `gap_mm`
/// bleiben erhalten; die Verbesserung ist nicht nur kosmetisch.
#[test]
fn layout_plan_is_byte_identical_to_golden() {
    let plan = solver::solve(&fixture());
    let json = serde_json::to_string_pretty(&plan).expect("Plan serialisierbar");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("validation/fixtures/layout_golden.json");

    if !path.exists() {
        fs::create_dir_all(path.parent().expect("Fixtures-Ordner")).expect("Ordner anlegbar");
        fs::write(&path, &json).expect("Golden-Snapshot erzeugt");
        return;
    }
    let expected = fs::read_to_string(&path).expect("Golden-Snapshot lesbar");
    assert_eq!(json, expected, "Golden-Snapshot geändert — bewusst prüfen");
}

/// Regression für den Nutzerbefund vom 2026-12-03: früher bekam `g3`
/// (**Klein**) mit 178×178 mm die größte Fläche des Buchs, während `g6`
/// (**Groß**) kleiner blieb — weil die Breite dem Seitenverhältnis und die
/// Pagination der Fotoanzahl folgte. Das muss auch nach der Layout-Reform
/// 2026-12-06 gelten: **kein** kleineres Bild darf ein „Groß" übertreffen.
///
/// Die *strikte* Abstufung Mittel > Klein > Sehr klein über das ganze Buch
/// ist seit 2026-12-06 bewusst **nicht** mehr garantiert (L1.7 „Gewicht
/// weich, AR hart"): `g4` (Sehr klein, 2:1-Panorama) teilt eine Zeile mit
/// `g3` (Klein, quadratisch). Nach der Kernel-Korrektur belegen deren
/// AR-Untergrenzen `f >= a/1.5` zusammen exakt die Nettobreite der Zeile —
/// es bleibt kein Spielraum für die Gewichte, `g4` wird größer als `g3`/`g5`.
/// Das ist die dokumentierte, akzeptierte Folge der harten Kappe (kein
/// Strecken, Crop <= 1/3). Für **vergleichbare** Seitenverhältnisse prüft
/// `frame_area_follows_weight_for_comparable_aspects` die Dominanz weiterhin.
///
/// **Bekannte Folge der Kappen-Korrektur:** `sum(U_r) < Nutzhöhe` auf Seite 2,
/// daher liegen alle Zeilen auf ihrer AR-Obergrenze und die Breiten sind auf
/// `lo_i·h` festgenagelt — eine Änderung von `Settings.ratios` verändert
/// diesen **einen** Plan nicht mehr. L1.7 („Gewicht bleibt Kostenterm") wird
/// deshalb bewusst über `weight_ratios_change_the_layout` auf einem anderen
/// Fixture geprüft; hier gewinnt die harte AR-Regel. Soll das Gewicht auch
/// hier wieder greifen, braucht der Solver Slack (etwas mehr Weiß) — ein
/// eigener Task, nicht Teil dieser Kernel-Korrektur.
#[test]
fn no_small_photo_ever_outranks_a_large_one() {
    let book = fixture();
    let plan = solver::solve(&book);
    let areas: Vec<(&str, PhotoSize, f64)> = plan
        .pages
        .iter()
        .flat_map(|page| page.areas.iter())
        .map(|area| {
            let photo = book.sections[0]
                .photos
                .iter()
                .find(|photo| photo.id == area.photo_id)
                .expect("Foto im Golden-Fixture");
            (photo.id.as_str(), photo.size, area.rect_mm.area())
        })
        .collect();
    let largest = |size: PhotoSize| {
        areas
            .iter()
            .filter(|(_, w, _)| *w == size)
            .map(|(_, _, area)| *area)
            .fold(0.0, f64::max)
    };
    let smallest = |size: PhotoSize| {
        areas
            .iter()
            .filter(|(_, w, _)| *w == size)
            .map(|(_, _, area)| *area)
            .fold(f64::INFINITY, f64::min)
    };
    eprintln!(
        "Größte Flächen: Groß {:.0}, Mittel {:.0}, Klein {:.0}, Sehr klein {:.0} mm²",
        largest(PhotoSize::Full),
        largest(PhotoSize::ThreeQuarter),
        largest(PhotoSize::Half),
        largest(PhotoSize::Quarter)
    );
    let min_large = smallest(PhotoSize::Full);
    let max_other = largest(PhotoSize::ThreeQuarter)
        .max(largest(PhotoSize::Half))
        .max(largest(PhotoSize::Quarter));
    assert!(
        min_large > max_other,
        "jedes Groß > jedes kleinere Bild: {areas:?}"
    );
}

// ---------------------------------------------------------------------------
// L1.17 — Messbare Layout-Fitness (freie Fläche + weg gecroppte Bildfläche)
// ---------------------------------------------------------------------------

/// Regression mit **expliziten Zahlen** für beide Hauptziele. Bisher maßen die
/// L1-Tests nur den Füllgrad („≥ 70 %") und ob überhaupt gecroppt wird
/// („crop > 0"); die Größe des Crop-Verlusts war unsichtbar. Die Schranken
/// sind bewusst mit etwas Luft zum gemessenen Golden-Wert gesetzt, damit eine
/// echte Verschlechterung rot wird, kosmetische Rundung aber nicht.
#[test]
fn golden_metrics_stay_within_explicit_bounds() {
    let book = fixture();
    let plan = solver::solve(&book);
    let m = metrics::measure(&book, &plan);
    eprintln!(
        "Golden-Metriken: frei={:.4} crop={:.4} (gewichtet {:.4}, max {:.4}) \
         gewicht={:.4} reihenfolge={:.4} fitness={:.4} fotoanzahl={} leer={}",
        m.free_ratio,
        m.crop_loss_ratio,
        m.weighted_crop_loss_ratio,
        m.max_crop_loss,
        m.weight_deviation,
        m.order_deviation,
        m.default_fitness(),
        m.placed_photos,
        m.empty_pages
    );

    assert_eq!(m.placed_photos, 6, "alle Golden-Fotos bewertet");
    assert_eq!(m.empty_pages, 0, "Golden hat keine Padding-Leerseiten");
    for value in [
        m.free_ratio,
        m.crop_loss_ratio,
        m.weighted_crop_loss_ratio,
        m.max_crop_loss,
        m.weight_deviation,
        m.order_deviation,
    ] {
        assert!(
            (0.0..=1.0).contains(&value),
            "Metrik außerhalb 0..1: {value}"
        );
    }

    // Grenze aus `frame_aspect_bounds`: `sichtbar = min(f/a, a/f)` ist auf
    // `[lo, hi]` an einem der Endpunkte minimal. Nach der Kernel-Korrektur
    // 2026-12-06 ist diese Grenze für **jedes** `a` identisch mit der in
    // AGENTS.md §2 / L1.14 dokumentierten `1 - 1/CAP` (siehe
    // `aspect_cap_is_enforced_on_both_sides` unten).
    let worst_allowed = book.sections[0]
        .photos
        .iter()
        .map(|photo| {
            let a = photo.aspect_ratio();
            let (lo, hi) = frame_aspect_bounds(a);
            let visible = (lo / a).min(a / lo).min((hi / a).min(a / hi)).min(1.0);
            1.0 - visible
        })
        .fold(0.0_f64, f64::max);
    let documented = 1.0 - 1.0 / FRAME_ASPECT_CAP;
    eprintln!("Crop-Kappe: implementiert {worst_allowed:.4}, dokumentiert {documented:.4}");
    assert!(
        (worst_allowed - documented).abs() < 1e-6,
        "implementierte Kappe weicht von AGENTS.md §2 ab: {worst_allowed:.4} vs {documented:.4}"
    );
    assert!(
        m.max_crop_loss <= worst_allowed + 1e-6,
        "Crop-Verlust {:.4} übersteigt die AR-Kappe {:.4}",
        m.max_crop_loss,
        worst_allowed
    );

    // Gemessene Golden-Werte nach „Full mit nativer Querachse" (2026-12-14)
    // als Obergrenzen mit Luft: frei 0.1396, gewichteter Crop 0.1667,
    // max 0.3333, Fitness 0.3234. Die freie Fläche ist bewusst höher als
    // zuvor (0.0565): ein `Full`-Rahmen behält die native AR und lässt daher
    // Weißraum, dafür sinkt der Crop deutlich (0.2530 → 0.1667) und die
    // Fitness verbessert sich (0.3324 → 0.3234). Siehe docs/VALIDATION.md L1.17.
    assert!(
        m.free_ratio <= 0.16,
        "zu viel freie Fläche: {:.4}",
        m.free_ratio
    );
    assert!(
        m.weighted_crop_loss_ratio <= 0.31,
        "zu viel weg gecroppte Bildfläche: {:.4}",
        m.weighted_crop_loss_ratio
    );
    assert!(
        m.max_crop_loss <= 0.34,
        "einzelnes Foto zu stark beschnitten: {:.4}",
        m.max_crop_loss
    );
    assert!(
        m.default_fitness() <= 0.39,
        "Fitness verschlechtert: {:.4}",
        m.default_fitness()
    );
    assert!(
        m.order_deviation <= 0.01,
        "Seitenzuordnung folgt nicht der Reihenfolge: {:.4}",
        m.order_deviation
    );
}

/// Pareto-Sweep über die **vorhandenen** Stellschrauben (`gap_mm`, relative
/// Größe, Blattbreite, Belegungsdichte), ohne den Solver zu ändern: zeigt die
/// gegenläufige Kurve Weiß ↔ Crop und macht sichtbar, dass es kein gemeinsames
/// Minimum gibt. Jeder Punkt ist ein anderer `LayoutPlan`; die Front markiert
/// die nicht-dominierten Lösungen. (`gap_mm` allein verschiebt nur die freie
/// Fläche, die Größe allein nur den Crop — erst die Blattgeometrie erzeugt
/// echte Trade-offs.)
#[test]
fn pareto_sweep_shows_the_free_area_crop_tradeoff() {
    let mut points = Vec::new();
    for gap in [2.0, 4.0, 8.0, 14.0] {
        for size in [PhotoSize::Full, PhotoSize::ThreeQuarter, PhotoSize::Half] {
            let mut book = fixture();
            book.settings.gap_mm = gap;
            book.sections[0].photos[0].size = size;
            let plan = solver::solve(&book);
            let m = metrics::measure(&book, &plan);
            points.push((m.free_ratio, m.weighted_crop_loss_ratio));
            eprintln!(
                "gap={gap:>4.1} groß={size:?} ⇒ frei={:.4} crop={:.4}",
                m.free_ratio, m.weighted_crop_loss_ratio
            );
        }
    }
    // Zweiter, unabhängiger Hebel: Blattgeometrie und Belegungsdichte.
    for width in [170.0, 210.0, 260.0, 310.0] {
        for count in [2_usize, 4, 6, 8] {
            let mut book = Book::new();
            book.settings.page_width_mm = width;
            book.sections.push(Section {
                id: SectionId::from_literal("s-sweep"),
                name: "Sweep".to_owned(),
                pages: 1,
                photos: (0..count)
                    .map(|index| {
                        let px = if index % 2 == 0 {
                            (1500, 1000)
                        } else {
                            (1000, 1500)
                        };
                        photo(&format!("w{index}"), px.0, px.1, PhotoSize::ThreeQuarter, 0)
                    })
                    .collect(),
            });
            let plan = solver::solve(&book);
            let m = metrics::measure(&book, &plan);
            points.push((m.free_ratio, m.weighted_crop_loss_ratio));
            eprintln!(
                "breite={width:>5.1} n={count} ⇒ frei={:.4} crop={:.4}",
                m.free_ratio, m.weighted_crop_loss_ratio
            );
        }
    }
    assert_eq!(points.len(), 28);
    assert!(points
        .iter()
        .all(|&(free, crop)| (0.0..=1.0).contains(&free) && (0.0..=1.0).contains(&crop)));

    let front = metrics::pareto_front(&points);
    let on_front = front.iter().filter(|&&keep| keep).count();
    eprintln!(
        "Pareto-Front: {on_front} von {} Punkten nicht dominiert",
        points.len()
    );
    assert!(
        on_front >= 2,
        "kein sichtbarer Trade-off zwischen Weißfläche und Crop: {on_front}"
    );
}

/// Regressionssicherung für die **Kernel-Korrektur 2026-12-06**: die
/// 1,5×-Kappe gilt jetzt auch auf der zur `1.0`-Orientierungsgrenze
/// zeigenden Seite. Vorher erlaubte `frame_aspect_bounds(2.0)` den
/// quadratischen Rahmen `f = 1.0` ⇒ 50 % Crop; jetzt ist `f >= a/1.5`
/// und der Verlust überall auf `1/3` gedeckelt — exakt der Wert aus
/// AGENTS.md §2 / L1.14.
#[test]
fn aspect_cap_is_enforced_on_both_sides() {
    let documented = 1.0 - 1.0 / FRAME_ASPECT_CAP;
    let loss_at = |a: f64| {
        let (lo, hi) = frame_aspect_bounds(a);
        let visible = (lo / a).min(a / lo).min((hi / a).min(a / hi)).min(1.0);
        1.0 - visible
    };
    let landscape = loss_at(2.0);
    let portrait = loss_at(0.5);
    eprintln!(
        "Crop-Kappe: dokumentiert {documented:.4}, erlaubt bei a=2 {landscape:.4}, \
         bei a=0.5 {portrait:.4}"
    );
    assert!((documented - 1.0 / 3.0).abs() < 1e-9);
    assert!(
        (landscape - documented).abs() < 1e-9,
        "Kappe bei Querformat"
    );
    assert!((portrait - documented).abs() < 1e-9, "Kappe bei Hochformat");
    let (lo, hi) = frame_aspect_bounds(2.0);
    assert!((lo - 4.0 / 3.0).abs() < 1e-9 && (hi - 3.0).abs() < 1e-9);
    let (lo, hi) = frame_aspect_bounds(0.5);
    assert!((lo - 1.0 / 3.0).abs() < 1e-9 && (hi - 0.75).abs() < 1e-9);
}
