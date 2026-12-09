//! L2-Abnahme: `.mcfx` aus Fixture-Buch erzeugen, zurücklesen und gegen
//! `docs/MCFX_SPEC.md` sowie das Template prüfen (12 Checks).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    fs,
    path::{Path, PathBuf},
};

use fotobuch::{
    kernel::model::{Book, CropCenter, Photo, PhotoId, Section, SectionId, Settings, Weight},
    slices::{
        export_cewe::{fixture, use_case, verify},
        layout::solver,
    },
};
use rusqlite::{Connection, OpenFlags};

fn fixture_book(dir: &Path) -> Book {
    let mut book = Book::new();
    book.settings = Settings::default();
    let photos = (1..=4_u32)
        .map(|number| {
            let path = dir.join(format!("foto{number}.png"));
            let image = image::RgbaImage::from_pixel(320, 240, image::Rgba([40, 90, 140, 255]));
            image::DynamicImage::ImageRgba8(image)
                .save(&path)
                .expect("Testbild schreibbar");
            Photo {
                id: PhotoId::from_literal(&format!("foto{number}")),
                path,
                px: (320, 240),
                exif_rot: 0,
                weight: match number {
                    1 => Weight::Large,
                    2 => Weight::Medium,
                    3 => Weight::Small,
                    _ => Weight::Tiny,
                },
                span: false,
                crop_center: CropCenter::default(),
            }
        })
        .collect();
    book.sections.push(Section {
        id: SectionId::from_literal("s1"),
        name: "Roundtrip".to_owned(),
        pages: 2,
        photos,
    });
    book
}

#[test]
fn exported_mcfx_passes_all_l2_checks() {
    let dir = std::env::temp_dir().join(format!("fotobuch-l2-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    let template_path = dir.join("template.mcfx");
    let output = dir.join("buch.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");

    let book = fixture_book(&dir);
    let plan = solver::solve(&book);
    use_case::export(&book, &plan, &template_path, &output).expect("Export funktioniert");

    let report = verify::verify(&output, Some(&template_path)).expect("Verifikation ausführbar");
    for issue in report.issues() {
        eprintln!("L2-Fehler: {issue}");
    }
    assert!(report.is_ok(), "L2-Prüfungen müssen alle grün sein");
    assert!(output.exists());

    // SQLite direkt: Tabelle + application_id (unabhängig von der DOM-Prüfung).
    let connection = Connection::open_with_flags(&output, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("Export ist SQLite");
    let app_id: i64 = connection
        .query_row("PRAGMA application_id", [], |row| row.get(0))
        .expect("application_id lesbar");
    assert_eq!(app_id, 0x4345_5745);
    drop(connection);

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn data_mcf_matches_snapshot() {
    let dir = std::env::temp_dir().join(format!("fotobuch-snapshot-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    let template_path = dir.join("template.mcfx");
    let output = dir.join("buch.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");
    let book = fixture_book(&dir);
    let plan = solver::solve(&book);
    use_case::export(&book, &plan, &template_path, &output).expect("Export funktioniert");

    let connection = Connection::open_with_flags(&output, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("Export ist SQLite");
    let xml: String = connection
        .query_row(
            "SELECT CAST(Data AS TEXT) FROM Files WHERE Filename='data.mcf'",
            [],
            |row| row.get(0),
        )
        .expect("data.mcf lesbar");
    drop(connection);

    let snapshot =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("validation/fixtures/minimal.data.mcf.xml");
    if snapshot.exists() {
        let expected = fs::read_to_string(&snapshot).expect("Snapshot lesbar");
        assert_eq!(xml, expected, "data.mcf-Snapshot geändert");
    } else {
        fs::create_dir_all(snapshot.parent().expect("Fixtures-Ordner")).expect("Ordner anlegbar");
        fs::write(&snapshot, &xml).expect("Snapshot erzeugt");
    }
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn template_is_never_overwritten() {
    let dir = std::env::temp_dir().join(format!("fotobuch-preserve-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    let template_path: PathBuf = dir.join("template.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");
    let before = fs::read(&template_path).expect("Template lesbar");
    let book = fixture_book(&dir);
    let plan = solver::solve(&book);
    assert!(use_case::export(&book, &plan, &template_path, &template_path).is_err());
    assert_eq!(fs::read(&template_path).expect("Template lesbar"), before);
    fs::remove_dir_all(&dir).ok();
}
