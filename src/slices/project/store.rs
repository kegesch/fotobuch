//! Persistenz des `*.foto.json`-Projekts. Bewusst leichtgewichtig: nur Pfade,
//! keine Bildkopien (PLAN.md Kapitel 2).

use std::{fs, path::Path};

use thiserror::Error;

use crate::kernel::model::{Book, PROJECT_FORMAT_VERSION};

/// Fehler beim Laden/Speichern eines Projekts.
#[derive(Debug, Error)]
pub enum ProjectError {
    /// Datei konnte nicht gelesen oder geschrieben werden.
    #[error("Datei-Zugriff fehlgeschlagen: {0}")]
    Io(#[from] std::io::Error),
    /// JSON ist ungültig.
    #[error("Ungültiges Projekt-JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// Projektversion wird nicht unterstützt.
    #[error("Nicht unterstützte Projektversion: {0}")]
    Version(u8),
}

/// Speichert ein Buch als formatiertes JSON.
pub fn save(book: &Book, path: &Path) -> Result<(), ProjectError> {
    let json = serde_json::to_string_pretty(book)?;
    fs::write(path, json)?;
    Ok(())
}

/// Liest ein Buch und prüft die Formatversion.
pub fn load(path: &Path) -> Result<Book, ProjectError> {
    let json = fs::read_to_string(path)?;
    let book: Book = serde_json::from_str(&json)?;
    if book.version != PROJECT_FORMAT_VERSION {
        return Err(ProjectError::Version(book.version));
    }
    Ok(book)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::model::{
        CropCenter, EmbeddedTemplate, EmbeddedTemplateFile, ImmichRef, Photo, PhotoId, PhotoSize,
        Section, SectionId,
    };

    fn sample_book() -> Book {
        let mut book = Book::new();
        book.settings.gap_mm = 4.5;
        book.sections.push(Section {
            id: SectionId::from_literal("s1"),
            name: "Italien 2026".to_owned(),
            pages: 6,
            photos: vec![Photo {
                id: PhotoId::from_literal("p1"),
                path: Path::new("C:/Bilder/IMG_001.jpg").to_path_buf(),
                px: (4000, 3000),
                exif_rot: 0,
                size: PhotoSize::Full,
                span: false,
                crop_center: CropCenter::default(),
                manual_frame: None,
                immich: None,
            }],
        });
        book
    }

    #[test]
    fn roundtrip_preserves_all_fields() {
        let dir = std::env::temp_dir().join(format!("fotobuch-project-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("buch.foto.json");
        let book = sample_book();
        save(&book, &path).expect("Speichern funktioniert");
        let loaded = load(&path).expect("Laden funktioniert");
        assert_eq!(loaded, book);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn roundtrip_preserves_immich_reference_without_credentials() {
        let dir = std::env::temp_dir().join(format!("fotobuch-immich-ref-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("immich.foto.json");
        let mut book = sample_book();
        book.sections[0].photos[0].immich = Some(ImmichRef {
            asset_id: "0b5f1e00-1111-2222-3333-444455556666".to_owned(),
            needs_original: true,
            extension: "jpg".to_owned(),
        });
        save(&book, &path).expect("Speichern funktioniert");
        let loaded = load(&path).expect("Laden funktioniert");
        assert_eq!(loaded, book);
        let json = fs::read_to_string(&path).expect("JSON lesbar");
        assert!(json.contains("0b5f1e00-1111-2222-3333-444455556666"));
        assert!(!json.contains("api_key"));
        assert!(!json.contains("base_url"));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn photos_without_immich_source_stay_compact() {
        let dir = std::env::temp_dir().join(format!("fotobuch-no-immich-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("lokal.foto.json");
        let book = sample_book();
        save(&book, &path).expect("Speichern funktioniert");
        let json = fs::read_to_string(&path).expect("JSON lesbar");
        assert!(
            !json.contains("immich"),
            "lokale Bilder bleiben unverändert"
        );
        let loaded = load(&path).expect("Laden funktioniert");
        assert!(loaded.sections[0].photos[0].immich.is_none());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn roundtrip_preserves_span_flag() {
        let dir = std::env::temp_dir().join(format!("fotobuch-span-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("span.foto.json");
        let mut book = sample_book();
        book.sections[0].photos[0].span = true;
        save(&book, &path).expect("Speichern funktioniert");
        let loaded = load(&path).expect("Laden funktioniert");
        assert!(loaded.sections[0].photos[0].span);
        assert_eq!(loaded, book);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn roundtrip_preserves_a_moved_crop_center() {
        let dir = std::env::temp_dir().join(format!("fotobuch-crop-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("crop.foto.json");
        let mut book = sample_book();
        book.sections[0].photos[0].crop_center = CropCenter::new(0.8, 0.2);
        save(&book, &path).expect("Speichern funktioniert");
        let loaded = load(&path).expect("Laden funktioniert");
        assert_eq!(loaded, book);
        let json = fs::read_to_string(&path).expect("JSON lesbar");
        assert!(
            json.contains("crop_center"),
            "verschobener Punkt wird gespeichert"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn roundtrip_preserves_a_manual_frame() {
        let dir =
            std::env::temp_dir().join(format!("fotobuch-project-frame-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("frame.foto.json");
        let mut book = sample_book();
        book.sections[0].photos[0].manual_frame = Some(crate::kernel::model::ManualFrame {
            space: crate::kernel::model::FrameSpace::Page,
            rect_mm: crate::kernel::layout::Rect::new(22.0, 22.0, 120.0, 60.0),
        });
        save(&book, &path).expect("Speichern funktioniert");
        let loaded = load(&path).expect("Laden funktioniert");
        assert_eq!(loaded, book);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn old_photo_without_manual_frame_loads_as_automatic() {
        let dir =
            std::env::temp_dir().join(format!("fotobuch-project-old-frame-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("alt.foto.json");
        let book = sample_book();
        let json = serde_json::to_string(&book).expect("JSON erzeugbar");
        fs::write(&path, json).expect("Fixtures schreibbar");
        let loaded = load(&path).expect("Alte Datei ladbar");
        assert!(loaded.sections[0].photos[0].manual_frame.is_none());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn old_photo_without_crop_center_loads_centered() {
        let dir = std::env::temp_dir().join(format!("fotobuch-old-crop-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("alt.foto.json");
        let book = sample_book();
        let json = serde_json::to_string(&book).expect("JSON erzeugbar");
        let without_crop = json.replace(",\"crop_center\":{\"x\":0.5,\"y\":0.5}", "");
        fs::write(&path, without_crop).expect("Fixtures schreibbar");
        let loaded = load(&path).expect("Alte Datei ladbar");
        assert!(loaded.sections[0].photos[0].crop_center.is_centered());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn roundtrip_preserves_an_embedded_export_template() {
        let dir = std::env::temp_dir().join(format!("fotobuch-embedded-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("standalone.foto.json");
        let mut book = sample_book();
        book.embedded_template = Some(EmbeddedTemplate {
            data_mcf: "<fotobook/>".to_owned(),
            files: vec![EmbeddedTemplateFile {
                name: "folderid.xml".to_owned(),
                modified: 7,
                data_hex: "3c666f6c6465722f3e".to_owned(),
            }],
        });
        save(&book, &path).expect("Speichern funktioniert");
        let loaded = load(&path).expect("Laden funktioniert");
        assert_eq!(loaded, book);
        let json = fs::read_to_string(&path).expect("JSON lesbar");
        assert!(
            json.contains("embedded_template"),
            "Vorlage steht direkt im Projekt"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn roundtrip_preserves_a_custom_crop_limit() {
        let dir = std::env::temp_dir().join(format!("fotobuch-crop-limit-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("limit.foto.json");
        let mut book = sample_book();
        book.settings.max_aspect_factor = 2.25;
        save(&book, &path).expect("Speichern funktioniert");
        let loaded = load(&path).expect("Laden funktioniert");
        assert_eq!(loaded, book);
        let json = fs::read_to_string(&path).expect("JSON lesbar");
        assert!(
            json.contains("max_aspect_factor"),
            "nicht-standard Crop-Limit wird gespeichert"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn default_crop_limit_stays_compact_and_old_projects_load_with_default() {
        let dir =
            std::env::temp_dir().join(format!("fotobuch-default-limit-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("default.foto.json");
        let book = sample_book();
        save(&book, &path).expect("Speichern funktioniert");
        let json = fs::read_to_string(&path).expect("JSON lesbar");
        assert!(
            !json.contains("max_aspect_factor"),
            "Standard 1,5 wird nicht serialisiert"
        );
        let loaded = load(&path).expect("Standard-Projekt ladbar");
        assert!(
            (loaded.settings.max_aspect_factor - crate::kernel::layout::FRAME_ASPECT_CAP).abs()
                < f64::EPSILON
        );

        // Alte Datei ohne das neue Feld ⇒ `#[serde(default)]` liefert 1,5.
        fs::write(
            &path,
            r#"{"version":1,"template":null,"settings":{"gap_mm":4.0,"margin_mm":10.0,"gutter_mm":12.0,"min_slot_mm":20.0,"page_width_mm":210.0,"page_height_mm":210.0,"ratios":[5.0,3.0,1.0,0.5]},"sections":[]}"#,
        )
        .expect("Fixtures schreibbar");
        let loaded = load(&path).expect("Alte Datei ladbar");
        assert!(
            (loaded.settings.max_aspect_factor - crate::kernel::layout::FRAME_ASPECT_CAP).abs()
                < f64::EPSILON
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn old_project_without_span_field_still_loads() {
        let dir = std::env::temp_dir().join(format!("fotobuch-old-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("alt.foto.json");
        // Alte Datei ohne `span`-Feld ⇒ `#[serde(default)]` greift.
        fs::write(
            &path,
            r#"{"version":1,"template":null,"settings":{"gap_mm":4.0,"margin_mm":10.0,"gutter_mm":12.0,"min_slot_mm":20.0,"page_width_mm":210.0,"page_height_mm":210.0,"ratios":[5.0,3.0,1.0,0.5]},"sections":[]}"#,
        )
        .expect("Fixtures schreibbar");
        let loaded = load(&path).expect("Alte Datei ladbar");
        assert!(
            loaded.sections.is_empty(),
            "Alte Datei mit leerer Sektionsliste bleibt leer"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_unknown_version() {
        let dir = std::env::temp_dir().join(format!("fotobuch-version-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("alt.foto.json");
        fs::write(
            &path,
            r#"{"version":99,"template":null,"settings":{"gap_mm":4.0,"margin_mm":10.0,"gutter_mm":12.0,"min_slot_mm":20.0,"page_width_mm":210.0,"page_height_mm":210.0,"ratios":[5.0,3.0,1.0,0.5]},"sections":[]}"#,
        )
        .expect("Fixtures schreibbar");
        assert!(matches!(load(&path), Err(ProjectError::Version(99))));
        fs::remove_dir_all(&dir).ok();
    }
}
