//! Slice-eigene Tests: Carrier-Regel, Preserve-and-Replace, Padding.

use std::path::{Path, PathBuf};

use std::fs;

use crate::{
    kernel::{
        layout::LayoutPlan,
        model::{Book, CropCenter, Photo, PhotoId, PhotoSize, Section, SectionId, Settings},
    },
    slices::{
        export_cewe::{fixture, page_mapper, template, use_case, verify},
        layout::solver,
    },
};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fotobuch-export-{tag}-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    dir
}

fn book_with_pages(dir: &Path, pages: u16) -> Book {
    let mut book = Book::new();
    book.settings = Settings::default();
    let photos = (1..=pages)
        .map(|number| {
            let path = dir.join(format!("p{number}.png"));
            let image = image::RgbaImage::from_pixel(64, 64, image::Rgba([30, 60, 90, 255]));
            image::DynamicImage::ImageRgba8(image)
                .save(&path)
                .expect("Testbild schreibbar");
            Photo {
                id: PhotoId::from_literal(&format!("p{number}")),
                path,
                px: (64, 64),
                exif_rot: 0,
                size: PhotoSize::ThreeQuarter,
                span: false,
                crop_center: CropCenter::default(),
                manual_frame: None,
                immich: None,
            }
        })
        .collect();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Test".to_owned(),
        pages,
        photos,
    });
    book
}

#[test]
fn carrier_rule_matches_spec_08() {
    let dir = temp_dir("carrier");
    let template_path = dir.join("template.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");
    let template = template::Template::load(&template_path).expect("Template lesbar");
    let book = book_with_pages(&dir, 4);
    let plan: LayoutPlan = solver::solve(&book);
    let mapped = page_mapper::map(&book, &plan, &template).expect("Mapping funktioniert");

    assert_eq!(mapped.normalpages, 26);
    assert_eq!(mapped.totalpages, 31);
    let half = mapped.spread_width_units / 2.0;

    let carrier1 = &mapped.pages[0];
    assert_eq!(carrier1.areas.len(), 1, "Seite 1 auf Carrier 1");
    assert!(carrier1.areas[0].left >= half, "Seite 1 rechts (mit Rand)");

    let carrier2 = &mapped.pages[1];
    assert_eq!(carrier2.areas.len(), 2, "Seiten 2+3 teilen Carrier 2");
    assert!(carrier2.areas[0].left < half, "Seite 2 links");
    assert!(carrier2.areas[1].left >= half, "Seite 3 rechts");

    let carrier4 = &mapped.pages[3];
    assert_eq!(carrier4.areas.len(), 1, "letzte Seite allein");
    assert!(carrier4.areas[0].left < half, "letzte Seite links");

    fs::remove_dir_all(&dir).ok();
}

/// SPEC-19: Der `<cutout>` ist ein nicht-destruktives Teilrechteck des
/// Quellbilds — vollständig innerhalb der Pixelgrenzen, kein Strecken.
#[test]
fn cutout_is_a_non_destructive_viewport() {
    let dir = temp_dir("cutout");
    let template_path = dir.join("template.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");
    let template = template::Template::load(&template_path).expect("Template lesbar");
    let book = book_with_pages(&dir, 2);
    let plan = solver::solve(&book);
    let mapped = page_mapper::map(&book, &plan, &template).expect("Mapping funktioniert");
    for area in mapped.pages.iter().flat_map(|page| &page.areas) {
        assert!(
            area.cutout_left + area.cutout_width <= 64
                && area.cutout_top + area.cutout_height <= 64,
            "Crop liegt im 64×64-Quellbild: {area:?}"
        );
        assert!(area.cutout_width > 0 && area.cutout_height > 0 && area.scale > 0.0);
        assert!(
            (f64::from(area.cutout_width) * area.scale - area.width).abs() < 1e-6,
            "scale bildet den Ausschnitt verzerrungsfrei auf die Rahmenbreite ab"
        );
    }
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn manual_frame_geometry_and_crop_reach_the_export_unchanged() {
    let dir = temp_dir("manual-frame");
    let template_path = dir.join("template.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");
    let template = template::Template::load(&template_path).expect("Template lesbar");
    let mut book = book_with_pages(&dir, 1);
    let photo = &mut book.sections[0].photos[0];
    photo.px = (64, 32);
    photo.manual_frame = Some(crate::kernel::model::ManualFrame {
        space: crate::kernel::model::FrameSpace::Page,
        rect_mm: crate::kernel::layout::Rect::new(22.0, 22.0, 120.0, 60.0),
    });
    let plan = solver::solve(&book);
    let mapped = page_mapper::map(&book, &plan, &template).expect("Mapping funktioniert");
    let area = &mapped.pages[0].areas[0];
    assert!((area.left - (mapped.spread_width_units / 2.0 + 220.0)).abs() < 1e-6);
    assert!((area.top - 220.0).abs() < 1e-6);
    assert!((area.width - 1200.0).abs() < 1e-6);
    assert!((area.height - 600.0).abs() < 1e-6);
    assert_eq!(area.cutout_width, 64);
    assert_eq!(area.cutout_height, 32);
    let source = fs::read(&book.sections[0].photos[0].path).expect("Quellbild lesbar");
    let blob = mapped
        .images
        .iter()
        .find(|(name, _)| name == &area.name)
        .map(|(_, bytes)| bytes)
        .expect("BLOB vorhanden");
    assert_eq!(
        blob, &source,
        "manueller Rahmen verändert nie die Bilddaten"
    );
    fs::remove_dir_all(&dir).ok();
}

/// SPEC-19: Der gewählte Mittelpunkt verschiebt nur den Cutout-Offset; die
/// BLOB-Zeile und die Ausschnittsgröße bleiben unverändert.
#[test]
fn moved_crop_center_is_exported_without_touching_image_bytes() {
    let dir = temp_dir("moved-crop");
    let template_path = dir.join("template.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");
    let template = template::Template::load(&template_path).expect("Template lesbar");
    let mut book = book_with_pages(&dir, 1);
    let photo = &mut book.sections[0].photos[0];
    photo.px = (64, 32);
    photo.crop_center = CropCenter::new(0.9, 0.5);
    let plan = solver::solve(&book);
    let mapped = page_mapper::map(&book, &plan, &template).expect("Mapping funktioniert");
    let area = &mapped.pages[0].areas[0];

    assert_eq!(
        area.cutout_left, 21,
        "0.9 Mittelpunkt wird an den rechten Bildrand geklemmt"
    );
    assert_eq!(area.cutout_top, 0);
    assert_eq!(area.cutout_width, 43, "Ausschnittsgröße bleibt unverändert");
    assert_eq!(area.cutout_height, 32);
    let source = fs::read(&book.sections[0].photos[0].path).expect("Quellbild lesbar");
    let blob = mapped
        .images
        .iter()
        .find(|(name, _)| name == &area.name)
        .map(|(_, bytes)| bytes)
        .expect("BLOB vorhanden");
    assert_eq!(blob, &source, "vollständige Originaldaten bleiben erhalten");
    fs::remove_dir_all(&dir).ok();
}

/// M4: Ein markiertes Foto wird als Area über der Falz auf den Carrier des
/// Spreads gelegt (SPEC-08) — und alle L2-Prüfungen bleiben trotzdem grün.
#[test]
fn spanning_photo_is_exported_across_the_fold() {
    let dir = temp_dir("span");
    let template_path = dir.join("template.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");
    let template = template::Template::load(&template_path).expect("Template lesbar");

    let mut book = book_with_pages(&dir, 4);
    book.sections[0].photos[1].span = true;
    let plan = solver::solve(&book);
    assert_eq!(plan.spans.len(), 1, "ein Streifen im LayoutPlan");

    let mapped = page_mapper::map(&book, &plan, &template).expect("Mapping funktioniert");
    let half = mapped.spread_width_units / 2.0;
    let crossing: Vec<_> = mapped
        .pages
        .iter()
        .flat_map(|page| &page.areas)
        .filter(|area| area.left < half - 1e-6 && area.left + area.width > half + 1e-6)
        .collect();
    assert_eq!(
        crossing.len(),
        1,
        "genau ein Streifen geht über die Falz (normale Areas bleiben auf ihrer Hälfte)"
    );
    assert!(crossing[0].cutout_width > 0 && crossing[0].scale > 0.0);

    let output = dir.join("span.mcfx");
    use_case::export(&book, &plan, &template_path, &output).expect("Export funktioniert");
    let report = verify::verify(&output, Some(&template_path)).expect("Verifikation ausführbar");
    assert!(
        report.is_ok(),
        "L2-Prüfungen mit Streifen grün: {:?}",
        report.issues()
    );

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn only_millimetres_are_multiplied_by_ten() {
    let dir = temp_dir("units");
    let template_path = dir.join("template.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");
    let template = template::Template::load(&template_path).expect("Template lesbar");
    let book = book_with_pages(&dir, 2);
    let plan = solver::solve(&book);
    let mapped = page_mapper::map(&book, &plan, &template).expect("Mapping funktioniert");
    let area = &mapped.pages[0].areas[0];
    let original = &plan.pages[0].areas[0].rect_mm;
    assert!((area.width - original.w * 10.0).abs() < 1e-6);
    assert!((area.height - original.h * 10.0).abs() < 1e-6);
    fs::remove_dir_all(&dir).ok();
}
