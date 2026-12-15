//! L2-Abnahme: `.mcfx` aus Fixture-Buch erzeugen, zurücklesen und gegen
//! `docs/MCFX_SPEC.md` sowie das Template prüfen (12 Checks).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
};

use fotobuch::{
    kernel::{
        events::Event,
        model::{Book, CropCenter, Photo, PhotoId, PhotoSize, Section, SectionId, Settings},
        state::AppState,
    },
    slices::{
        export_cewe::{data_mcf, fixture, template, use_case, verify},
        layout::solver,
    },
};
use rusqlite::{Connection, OpenFlags};
use xmltree::{Element, XMLNode};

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
                size: match number {
                    1 => PhotoSize::Full,
                    2 => PhotoSize::ThreeQuarter,
                    3 => PhotoSize::Half,
                    _ => PhotoSize::Quarter,
                },
                span: false,
                crop_center: CropCenter::default(),
                manual_frame: None,
                immich: None,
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
fn dm_type_page_attribute_is_preserved() {
    // SPEC-20: die echte dm-8.1.3-Vorlage nutzt type="normalpage" statt
    // areatype="normalpage". Der Export muss den Prototyp unverändert übernehmen.
    let dir = std::env::temp_dir().join(format!("fotobuch-l2-type-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    let template_path = dir.join("template.mcfx");
    let output = dir.join("buch.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");

    let connection = Connection::open(&template_path).expect("Template ist SQLite");
    let data_mcf: Vec<u8> = connection
        .query_row(
            "SELECT Data FROM Files WHERE Filename='data.mcf'",
            [],
            |row| row.get(0),
        )
        .expect("data.mcf lesbar");
    let mut root = Element::parse(data_mcf.as_slice()).expect("Fixture-XML parsebar");
    for page in root
        .children
        .iter_mut()
        .filter_map(XMLNode::as_mut_element)
        .filter(|element| element.name == "page")
    {
        if let Some(kind) = page.attributes.remove("areatype") {
            page.attributes.insert("type".to_owned(), kind);
        }
    }
    let converted = data_mcf::serialize(&root).expect("XML serialisierbar");
    connection
        .execute(
            "UPDATE Files SET Data=?1 WHERE Filename='data.mcf'",
            [converted.as_slice()],
        )
        .expect("type-Attribut geschrieben");
    drop(connection);

    let book = fixture_book(&dir);
    let plan = solver::solve(&book);
    use_case::export(&book, &plan, &template_path, &output).expect("Export funktioniert");
    let report = verify::verify(&output, Some(&template_path)).expect("Verifikation ausführbar");
    assert!(
        report.is_ok(),
        "L2-Prüfungen mit type: {:?}",
        report.issues()
    );

    let connection = Connection::open_with_flags(&output, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("Export ist SQLite");
    let exported_xml: Vec<u8> = connection
        .query_row(
            "SELECT Data FROM Files WHERE Filename='data.mcf'",
            [],
            |row| row.get(0),
        )
        .expect("exportiertes data.mcf lesbar");
    drop(connection);
    let exported = Element::parse(exported_xml.as_slice()).expect("Export-XML parsebar");
    let normalpages: Vec<_> = exported
        .children
        .iter()
        .filter_map(XMLNode::as_element)
        .filter(|page| {
            page.name == "page"
                && page.attributes.get("type").map(String::as_str) == Some("normalpage")
        })
        .collect();
    assert_eq!(normalpages.len(), 26);
    assert!(normalpages
        .iter()
        .all(|page| !page.attributes.contains_key("areatype")));

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn normalpage_bundle_defines_layout_geometry() {
    // SPEC-21: Der Cover-Bundle darf durch Beschnitt größer sein als der innere
    // Spread. Beim Wählen der Vorlage müssen die 205×205-mm-Einzelblätter aus
    // dem normalpage-Bundle übernommen werden, nicht die 210-mm-Defaults.
    let dir = std::env::temp_dir().join(format!("fotobuch-l2-geometry-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    let template_path = dir.join("template.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");

    let connection = Connection::open(&template_path).expect("Template ist SQLite");
    let xml: Vec<u8> = connection
        .query_row(
            "SELECT Data FROM Files WHERE Filename='data.mcf'",
            [],
            |row| row.get(0),
        )
        .expect("data.mcf lesbar");
    let mut root = Element::parse(xml.as_slice()).expect("Fixture-XML parsebar");
    for page in root
        .children
        .iter_mut()
        .filter_map(XMLNode::as_mut_element)
        .filter(|element| element.name == "page")
    {
        if page.attributes.get("areatype").map(String::as_str) == Some("fullcover") {
            for child in page.children.iter_mut().filter_map(XMLNode::as_mut_element) {
                if child.name == "bundlesize" {
                    child
                        .attributes
                        .insert("width".to_owned(), "4275".to_owned());
                    child
                        .attributes
                        .insert("height".to_owned(), "2100".to_owned());
                }
            }
        }
    }
    let converted = data_mcf::serialize(&root).expect("XML serialisierbar");
    connection
        .execute(
            "UPDATE Files SET Data=?1 WHERE Filename='data.mcf'",
            [converted.as_slice()],
        )
        .expect("Cover-Bundle geschrieben");
    drop(connection);

    let mut state = AppState {
        book: fixture_book(&dir),
        ..AppState::default()
    };
    let mut events = VecDeque::new();
    assert!(use_case::handle(
        &Event::TemplateChanged(template_path),
        &mut state,
        &mut events,
    ));
    assert!(events.is_empty(), "Template-Fehler: {events:?}");
    assert!((state.book.settings.page_width_mm - 210.0).abs() < f64::EPSILON);
    assert!((state.book.settings.page_height_mm - 290.0).abs() < f64::EPSILON);

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn selecting_a_template_embeds_a_compact_standalone_profile() {
    // SPEC-24: Die Vorlage wird nicht nur als Pfad gemerkt, sondern ohne
    // CEWE-Padding und ohne die große Backup-Zeile ins Projekt übernommen.
    let dir = std::env::temp_dir().join(format!(
        "fotobuch-l2-embedded-select-{}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    let template_path = dir.join("template.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");

    let connection = Connection::open(&template_path).expect("Template ist SQLite");
    let data_mcf: Vec<u8> = connection
        .query_row(
            "SELECT Data FROM Files WHERE Filename='data.mcf'",
            [],
            |row| row.get(0),
        )
        .expect("data.mcf lesbar");
    let mut padded = data_mcf;
    padded.extend(std::iter::repeat_n(0_u8, 4 * 1024 * 1024));
    connection
        .execute(
            "UPDATE Files SET Data = ?1 WHERE Filename='data.mcf'",
            [padded],
        )
        .expect("Padding schreibbar");
    connection
        .execute(
            "INSERT INTO Files(Filename, Data, LastModified) VALUES ('data.mcf~', ?1, 0)",
            [vec![0_u8; 1_048_576]],
        )
        .expect("Backup-Zeile schreibbar");
    drop(connection);

    let mut state = AppState {
        book: fixture_book(&dir),
        ..AppState::default()
    };
    let mut events = VecDeque::new();
    assert!(use_case::handle(
        &Event::TemplateChanged(template_path.clone()),
        &mut state,
        &mut events,
    ));
    assert!(events.is_empty(), "Template-Fehler: {events:?}");
    let embedded = state
        .book
        .embedded_template
        .as_ref()
        .expect("Vorlage ist eingebettet");
    assert!(
        !embedded.files.iter().any(|file| file.name == "data.mcf~"),
        "Backup-Zeile wird nicht ins Projekt übernommen"
    );
    assert!(
        embedded.data_mcf.len() < 1_000_000,
        "XML ist ungepaddet: {} Bytes",
        embedded.data_mcf.len()
    );
    assert!((state.book.settings.page_width_mm - 210.0).abs() < f64::EPSILON);
    assert!((state.book.settings.page_height_mm - 290.0).abs() < f64::EPSILON);

    fs::remove_file(&template_path).expect("Originale Vorlage entfernbar");
    state.layout = Some(solver::solve(&state.book));
    let output = dir.join("standalone.mcfx");
    events.clear();
    assert!(use_case::handle(
        &Event::RequestExport(output.clone()),
        &mut state,
        &mut events,
    ));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::ExportFinished(_))),
        "Export ohne externe Vorlage: {events:?}"
    );
    let report = verify::verify(&output, None).expect("Verifikation ausführbar");
    assert!(
        report.is_ok(),
        "L2-Prüfungen ohne externe Vorlage grün: {:?}",
        report.issues()
    );

    assert!(use_case::handle(
        &Event::TemplateRemoved,
        &mut state,
        &mut events,
    ));
    assert!(state.book.embedded_template.is_none());
    assert!(state.book.template.is_none());
    assert!((state.book.settings.page_width_mm - 210.0).abs() < f64::EPSILON);
    assert!((state.book.settings.page_height_mm - 290.0).abs() < f64::EPSILON);

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn export_blocks_when_project_dimensions_do_not_match_the_embedded_template() {
    let dir = std::env::temp_dir().join(format!(
        "fotobuch-l2-embedded-mismatch-{}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    let template_path = dir.join("template.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");
    let template = template::Template::load(&template_path).expect("Template lesbar");

    let mut state = AppState {
        book: fixture_book(&dir),
        ..AppState::default()
    };
    state.book.embedded_template = Some(template.to_embedded().expect("Vorlage einbettbar"));
    // Maße bleiben bewusst bei 210×210, die Vorlage hat 210×290.
    state.layout = Some(solver::solve(&state.book));
    let output = dir.join("mismatch.mcfx");
    let mut events = VecDeque::new();
    assert!(use_case::handle(
        &Event::RequestExport(output.clone()),
        &mut state,
        &mut events,
    ));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Error(message) if message.contains("Seitenmaße"))),
        "Abweichung muss gemeldet werden: {events:?}"
    );
    assert!(!output.exists(), "Kein Export bei Maßabweichung");

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn areas_are_direct_children_of_content_pages() {
    // SPEC-22/23: cewe2pdf und dm lesen nur direkte <area>-Kinder von <page>;
    // die erste Buchseite steht im öffnenden emptypage.
    let dir = std::env::temp_dir().join(format!("fotobuch-l2-areas-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
    let template_path = dir.join("template.mcfx");
    let output = dir.join("buch.mcfx");
    fixture::create_template(&template_path, 6).expect("Template erzeugt");
    let book = fixture_book(&dir);
    let plan = solver::solve(&book);
    use_case::export(&book, &plan, &template_path, &output).expect("Export funktioniert");

    let connection = Connection::open_with_flags(&output, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("Export ist SQLite");
    let xml: Vec<u8> = connection
        .query_row(
            "SELECT Data FROM Files WHERE Filename='data.mcf'",
            [],
            |row| row.get(0),
        )
        .expect("data.mcf lesbar");
    drop(connection);
    let root = Element::parse(xml.as_slice()).expect("Export-XML parsebar");
    let direct_areas = root
        .children
        .iter()
        .filter_map(XMLNode::as_element)
        .filter(|page| {
            page.name == "page"
                && (page.attributes.get("areatype").map(String::as_str) == Some("normalpage")
                    || page.attributes.get("areatype").map(String::as_str) == Some("emptypage"))
        })
        .flat_map(|page| page.children.iter())
        .filter_map(XMLNode::as_element)
        .filter(|area| area.name == "area" && area.get_child("image").is_some())
        .count();
    assert_eq!(direct_areas, 4);
    assert!(root
        .children
        .iter()
        .filter_map(XMLNode::as_element)
        .all(|page| page.get_child("content").is_none()));

    let opening = root
        .children
        .iter()
        .filter_map(XMLNode::as_element)
        .find(|page| {
            page.name == "page"
                && page.attributes.get("areatype").map(String::as_str) == Some("emptypage")
        })
        .expect("öffnender emptypage");
    let first_normal = root
        .children
        .iter()
        .filter_map(XMLNode::as_element)
        .find(|page| {
            page.name == "page"
                && page.attributes.get("areatype").map(String::as_str) == Some("normalpage")
                && page.attributes.get("pagenr").map(String::as_str) == Some("1")
        })
        .expect("erster normalpage");
    let image_areas = |page: &Element| {
        page.children
            .iter()
            .filter_map(XMLNode::as_element)
            .filter(|area| area.name == "area" && area.get_child("image").is_some())
            .count()
    };
    assert_eq!(image_areas(opening), 1, "Seite 1 liegt im emptypage");
    assert_eq!(image_areas(first_normal), 0, "normalpage 1 bleibt leer");

    // SPEC-19: left/top sind signierte 0,1-mm-Offsets. Das erste Fixture-Foto
    // ist `Full` mit nativer Querachse (Beschluss 2026-12-14) ⇒ kein Crop,
    // also offsets 0. Die Vorzeichenlogik bleibt unverändert.
    let first_area = root
        .children
        .iter()
        .filter_map(XMLNode::as_element)
        .filter(|page| page.name == "page")
        .flat_map(|page| page.children.iter())
        .filter_map(XMLNode::as_element)
        .find(|area| area.name == "area" && area.get_child("image").is_some())
        .expect("erste Bildarea");
    let cutout = first_area
        .get_child("image")
        .and_then(|image| image.get_child("cutout"))
        .expect("cutout");
    assert!(!cutout.attributes.contains_key("width"));
    assert!(!cutout.attributes.contains_key("height"));
    let left: f64 = cutout
        .attributes
        .get("left")
        .expect("left")
        .parse()
        .expect("Zahl");
    let top: f64 = cutout
        .attributes
        .get("top")
        .expect("top")
        .parse()
        .expect("Zahl");
    let scale: f64 = cutout
        .attributes
        .get("scale")
        .expect("scale")
        .parse()
        .expect("Zahl");
    assert!(
        left.abs() < 1e-3 && top.abs() < 1e-6 && scale > 0.0,
        "native Full-AR ⇒ Identity-Crop: left={left}, top={top}, scale={scale}"
    );

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn padded_dm_templates_are_exported() {
    // SPEC-13: echte dm-Vorlagen padden data.mcf auf 4 MiB; die lokal
    // beobachtete Vorlage enthält sowohl 0x00- als auch 0xFB-Padding.
    for padding in [0x00_u8, 0xFB] {
        let dir = std::env::temp_dir().join(format!(
            "fotobuch-l2-padding-{padding:02x}-{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let template_path = dir.join("template.mcfx");
        let output = dir.join("buch.mcfx");
        fixture::create_template(&template_path, 6).expect("Template erzeugt");

        let connection = Connection::open(&template_path).expect("Template ist SQLite");
        let mut data_mcf: Vec<u8> = connection
            .query_row(
                "SELECT Data FROM Files WHERE Filename='data.mcf'",
                [],
                |row| row.get(0),
            )
            .expect("data.mcf lesbar");
        data_mcf.resize(4 * 1024 * 1024, padding);
        connection
            .execute(
                "UPDATE Files SET Data=?1 WHERE Filename='data.mcf'",
                [data_mcf.as_slice()],
            )
            .expect("data.mcf paddbar");
        drop(connection);

        let book = fixture_book(&dir);
        let plan = solver::solve(&book);
        use_case::export(&book, &plan, &template_path, &output).expect("Export funktioniert");

        // Auch der unabhängige L2-Leser muss mit einer gepaddeten Ausgabe
        // umgehen können; genau diese Bytes liest er aus echten dm-Projekten.
        let connection = Connection::open(&output).expect("Export ist SQLite");
        let mut exported_xml: Vec<u8> = connection
            .query_row(
                "SELECT Data FROM Files WHERE Filename='data.mcf'",
                [],
                |row| row.get(0),
            )
            .expect("exportiertes data.mcf lesbar");
        exported_xml.resize(4 * 1024 * 1024, padding);
        connection
            .execute(
                "UPDATE Files SET Data=?1 WHERE Filename='data.mcf'",
                [exported_xml.as_slice()],
            )
            .expect("exportiertes data.mcf paddbar");
        drop(connection);

        let report =
            verify::verify(&output, Some(&template_path)).expect("Verifikation ausführbar");
        assert!(
            report.is_ok(),
            "L2-Prüfungen mit Padding 0x{padding:02X}: {:?}",
            report.issues()
        );

        fs::remove_dir_all(&dir).ok();
    }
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
