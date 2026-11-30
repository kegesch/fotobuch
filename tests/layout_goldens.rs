//! L1-Golden-Test: feste Fixture, deterministischer Solver, diffbarer Snapshot.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{fs, path::Path};

use fotobuch::{
    kernel::model::{Book, Photo, PhotoId, Section, SectionId, Settings, Weight},
    slices::layout::solver,
};

fn photo(id: &str, w: u32, h: u32, weight: Weight, rot: u16) -> Photo {
    Photo {
        id: PhotoId::from_literal(id),
        path: format!("C:/Bilder/{id}.jpg").into(),
        px: (w, h),
        exif_rot: rot,
        weight,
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
            photo("g1", 4000, 3000, Weight::Large, 0),
            photo("g2", 1000, 2000, Weight::Medium, 90),
            photo("g3", 2000, 2000, Weight::Small, 0),
            photo("g4", 3000, 1500, Weight::Tiny, 0),
            photo("g5", 1200, 800, Weight::Medium, 270),
            photo("g6", 640, 480, Weight::Large, 0),
        ],
    });
    book
}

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
