//! Domain-Typen des Buchs. Domain rechnet ausschließlich in **mm (`f64`)**;
//! die Umrechnung in 0,1-mm-CEWE-Einheiten passiert nur in
//! `slices/export_cewe/page_mapper.rs` (AGENTS.md §4).

use std::{
    fmt::{Display, Formatter, Result as FmtResult},
    path::PathBuf,
};

use serde::{Deserialize, Serialize};

use crate::kernel::layout::{Rect, FRAME_ASPECT_CAP};

/// Aktuelle Version des `*.foto.json`-Projektdateiformats.
pub const PROJECT_FORMAT_VERSION: u8 = 1;

/// Kennung einer Sektion. Stabil über Umbenennungen hinweg.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SectionId(String);

impl SectionId {
    /// Erzeugt eine ID aus einem beliebigen String.
    #[must_use]
    pub const fn new(value: String) -> Self {
        Self(value)
    }

    /// Erzeugt eine ID aus einem Literal (für Fixtures und Tests).
    #[must_use]
    pub fn from_literal(value: &str) -> Self {
        Self(value.to_owned())
    }

    /// Rohwert der ID.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Display for SectionId {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str(&self.0)
    }
}

/// Kennung eines Fotos. Stabil über Verschieben zwischen Sektionen hinweg.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PhotoId(String);

impl PhotoId {
    /// Erzeugt eine ID aus einem beliebigen String.
    #[must_use]
    pub const fn new(value: String) -> Self {
        Self(value)
    }

    /// Erzeugt eine ID aus einem Literal (für Fixtures und Tests).
    #[must_use]
    pub fn from_literal(value: &str) -> Self {
        Self(value.to_owned())
    }

    /// Rohwert der ID.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Display for PhotoId {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str(&self.0)
    }
}

/// Gewicht eines Fotos. Ratio ist in `Settings.ratios` konfigurierbar.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Weight {
    Large,
    #[default]
    Medium,
    Small,
    Tiny,
}

impl Weight {
    /// Vier Gewichte in der Reihenfolge ihrer Ratio-Werte.
    #[must_use]
    pub const fn all() -> [Self; 4] {
        [Self::Large, Self::Medium, Self::Small, Self::Tiny]
    }

    /// Index in `Settings.ratios`.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Large => 0,
            Self::Medium => 1,
            Self::Small => 2,
            Self::Tiny => 3,
        }
    }

    /// Konfigurierte Flächen-Ratio (Default 5.0 / 3.0 / 1.0 / 0.5).
    #[must_use]
    pub const fn ratio(self, settings: &Settings) -> f64 {
        settings.ratios[self.index()]
    }

    /// Deutsche Anzeigebezeichnung.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Large => "Groß",
            Self::Medium => "Mittel",
            Self::Small => "Klein",
            Self::Tiny => "Sehr klein",
        }
    }
}

impl Display for Weight {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str(self.label())
    }
}

/// Normalisierter Mittelpunkt des sichtbaren Bildausschnitts (`0..1`).
///
/// Die Werte beziehen sich auf das **EXIF-korrigierte Quellbild**, nicht auf
/// den Rahmen: `x = 0` ist der linke, `y = 0` der obere Bildrand. Der Standard
/// `(0.5, 0.5)` ist der bisherige zentrierte Crop. Das Verschieben ändert nur
/// den nicht-destruktiven `<cutout>`-Viewport (SPEC-11/19), nie die Bilddaten.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct CropCenter {
    pub x: f64,
    pub y: f64,
}

impl Default for CropCenter {
    fn default() -> Self {
        Self::new(0.5, 0.5)
    }
}

impl CropCenter {
    /// Rohwert; für gespeicherte oder gezogene Werte `normalized` nutzen.
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// Klemmt auf das Quellbild und macht ungültige Werte wieder zentriert.
    #[must_use]
    pub const fn normalized(self) -> Self {
        Self::new(clamp_unit(self.x), clamp_unit(self.y))
    }

    /// Verschiebt den Mittelpunkt relativ zum Quellbild.
    #[must_use]
    pub fn shifted(self, dx: f64, dy: f64) -> Self {
        Self::new(self.x + dx, self.y + dy).normalized()
    }

    /// Ob der Ausschnitt wie bisher standardmäßig zentriert ist.
    #[must_use]
    pub fn is_centered(&self) -> bool {
        (self.x - 0.5).abs() <= f64::EPSILON && (self.y - 0.5).abs() <= f64::EPSILON
    }
}

const fn clamp_unit(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.5
    }
}

/// Passiver Layout-Vorschlag des `layout`-Slices: ein Tausch zweier Fotos
/// **innerhalb derselben Sektion** würde die Seitenfüllung verbessern.
///
/// Liegt im geteilten `AppState` (kein Persistenzformat, nicht im `*.foto.json`).
/// Der Nutzer entscheidet per Badge-Klick, ob er ihn anwendet; bis dahin bleibt
/// die Reihenfolge in `Section.photos` unverändert (L1.5).
#[derive(Clone, Debug, PartialEq)]
pub struct SwapHint {
    pub section_id: SectionId,
    /// Foto, dessen Badge den Hinweis trägt.
    pub photo_id: PhotoId,
    /// Tauschpartner (gleiche Sektion).
    pub partner_id: PhotoId,
    /// Füllgrad-Gewinn in Prozentpunkten der Nutzfläche.
    pub gain: f64,
}

/// Koordinatensystem eines manuell gesetzten Bildrahmens.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum FrameSpace {
    /// Blattkoordinaten: `x = 0` ist der linke Blattrand.
    Page,
    /// Spreadkoordinaten: `x = 0` ist der linke Spreadrand, die Falz liegt bei
    /// `Settings.page_width_mm`. Wird nur für ein Foto mit `span = true` benutzt.
    Spread,
}

/// Manuell veränderter Rahmen eines Fotos (Beschluss 2026-12-12).
///
/// Die Maße sind **Seiten-/Spread-lokal in Millimetern** und folgen dem Foto,
/// wenn der Auto-Modus es auf eine andere Seite legt. `None` bedeutet: Größe
/// und Position vollständig vom Auto-Layout bestimmen. Alte Projektdateien
/// laden ohne das Feld mit `None`; das Projektformat bleibt Version 1.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct ManualFrame {
    pub space: FrameSpace,
    pub rect_mm: Rect,
}

/// Ein Foto: Pfad, native Pixelmaße, EXIF-Rotation, Gewicht und Crop-Mittelpunkt.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Photo {
    pub id: PhotoId,
    pub path: PathBuf,
    pub px: (u32, u32),
    pub exif_rot: u16,
    pub weight: Weight,
    /// Optional: das Bild als **Streifen über die Falz** einer Doppelseite
    /// platzieren (M4). Das Frame geht über die Seitenmitte, die BLOB-Zeile
    /// behält aber weiterhin das vollständige Bild (kein destruktives
    /// Cropping, AGENTS.md §2). `LayoutPlan.spans` trägt die Geometrie.
    /// Per `#[serde(default)]` bleiben alte `*.foto.json` ladbar.
    #[serde(default, skip_serializing_if = "is_false")]
    pub span: bool,
    /// Bildmittelpunkt im Rahmen; alte Projekte ohne Feld bleiben zentriert.
    #[serde(default, skip_serializing_if = "CropCenter::is_centered")]
    pub crop_center: CropCenter,
    /// Optionaler manuell gezogener Rahmen; alte Projekte bleiben automatisch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_frame: Option<ManualFrame>,
}

/// Helfer für `serde(skip_serializing_if)` — `false` wird nicht geschrieben,
/// damit Projektdateien ohne das Feld bytegleich bleiben. Die Referenz ist
/// von serde vorgegeben (`fn(&T) -> bool`).
#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_false(value: &bool) -> bool {
    !*value
}

impl Photo {
    /// Seitenverhältnis (Breite / Höhe) unter Berücksichtigung der EXIF-Rotation.
    #[must_use]
    pub fn aspect_ratio(&self) -> f64 {
        let (w, h) = self.px;
        // EXIF-Orientierungen 5–8 tauschen die Bildachsen (90°/270° bzw.
        // transponiert). 90/270 bleiben als Altkompatibilität akzeptiert.
        let rotated = matches!(self.exif_rot, 5..=8 | 90 | 270);
        let (w, h) = if rotated { (h, w) } else { (w, h) };
        if h == 0 {
            return 1.0;
        }
        f64::from(w) / f64::from(h)
    }
}

/// Eine Sektion mit `pages` **Einzelblättern** und geordneten Fotos.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Section {
    pub id: SectionId,
    pub name: String,
    pub pages: u16,
    pub photos: Vec<Photo>,
}

impl Section {
    /// Neue, leere Sektion mit einer Seite.
    #[must_use]
    pub const fn new(id: SectionId, name: String) -> Self {
        Self {
            id,
            name,
            pages: 1,
            photos: Vec::new(),
        }
    }
}

/// Standardwert für `Settings.max_aspect_factor` (alte Projekte laden damit).
const fn default_max_aspect_factor() -> f64 {
    FRAME_ASPECT_CAP
}

/// Ist das Crop-Limit der Standard? Dann wird es nicht serialisiert, damit
/// neue Projekte genauso kompakt bleiben wie bisherige. Serde verlangt für
/// `skip_serializing_if` zwingend die Signatur `fn(&f64) -> bool`.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_default_max_aspect_factor(value: &f64) -> bool {
    (*value - FRAME_ASPECT_CAP).abs() < f64::EPSILON
}

/// Layout- und Ausgabe-Einstellungen. Alle Längen in mm.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Settings {
    pub gap_mm: f64,
    pub margin_mm: f64,
    pub gutter_mm: f64,
    pub min_slot_mm: f64,
    pub page_width_mm: f64,
    pub page_height_mm: f64,
    pub ratios: [f64; 4],
    /// Crop-Limit: maximal erlaubte Abweichung des Rahmen-Seitenverhältnisses
    /// vom nativen Bild (`a/cap ≤ f ≤ a·cap`, Orientierungsregel bleibt hart).
    /// `1,0` = kein Crop, Standard `1,5` ≈ max. 1/3 Crop. Das Feld ist
    /// rückwärtskompatibel: alte `*.foto.json` laden als `FRAME_ASPECT_CAP`.
    #[serde(
        default = "default_max_aspect_factor",
        skip_serializing_if = "is_default_max_aspect_factor"
    )]
    pub max_aspect_factor: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            gap_mm: 4.0,
            margin_mm: 10.0,
            // gutter_mm ist bewusst ein eigener Wert (AGENTS.md §4).
            gutter_mm: 12.0,
            min_slot_mm: 20.0,
            // Rechteckige Einzelblätter; bei geladenem Template aus dessen
            // bundlesize überschrieben (M3b).
            page_width_mm: 210.0,
            page_height_mm: 210.0,
            ratios: [5.0, 3.0, 1.0, 0.5],
            max_aspect_factor: FRAME_ASPECT_CAP,
        }
    }
}

/// Eine Datei aus der dm-Vorlage, kompakt im Projekt gespeichert.
///
/// Binärdaten werden als Hex abgelegt, damit das Projekt ohne zusätzliche
/// Dependency und ohne Base64-Padding lesbar bleibt. Die große Backup-Zeile
/// `data.mcf~` wird nicht übernommen (SPEC-13/24).
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EmbeddedTemplateFile {
    pub name: String,
    pub modified: i64,
    pub data_hex: String,
}

/// Kompakte, eigenständige Export-Vorlage im `*.foto.json`-Projekt.
///
/// `data_mcf` enthält nur das ungepaddete XML (SPEC-13/24). Cover, Spine,
/// Produktfelder und der `normalpage`-Prototyp bleiben so bytegetreu erhalten
/// wie die aus der Vorlage gelesene XML-Struktur.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct EmbeddedTemplate {
    pub data_mcf: String,
    #[serde(default)]
    pub files: Vec<EmbeddedTemplateFile>,
}

/// Das gesamte Projekt (Persistenzformat `*.foto.json`, Version 1).
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Book {
    pub version: u8,
    /// Optionaler Herkunftspfad der Vorlage; für Laden/Export nicht erforderlich,
    /// wenn `embedded_template` gespeichert ist.
    #[serde(default)]
    pub template: Option<PathBuf>,
    /// Kompakte Vorlage für einen standalone Export ohne externe `.mcfx`-Datei.
    #[serde(default)]
    pub embedded_template: Option<EmbeddedTemplate>,
    pub settings: Settings,
    pub sections: Vec<Section>,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            version: PROJECT_FORMAT_VERSION,
            template: None,
            embedded_template: None,
            settings: Settings::default(),
            sections: Vec::new(),
        }
    }
}

impl Book {
    /// Neues, leeres Buch.
    #[must_use]
    pub fn new() -> Self {
        Self {
            version: PROJECT_FORMAT_VERSION,
            template: None,
            embedded_template: None,
            settings: Settings::default(),
            sections: Vec::new(),
        }
    }

    /// Summe aller Einzelblätter über alle Sektionen.
    #[must_use]
    pub fn total_pages(&self) -> u32 {
        self.sections
            .iter()
            .fold(0_u32, |sum, section| sum + u32::from(section.pages))
    }

    /// Findet eine Sektion anhand ihrer ID.
    #[must_use]
    pub fn section(&self, id: &SectionId) -> Option<&Section> {
        self.sections.iter().find(|section| &section.id == id)
    }

    /// Findet eine Sektion anhand ihrer ID (mutabel).
    pub fn section_mut(&mut self, id: &SectionId) -> Option<&mut Section> {
        self.sections.iter_mut().find(|section| &section.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_center_is_normalized_and_can_be_shifted() {
        let center = CropCenter::new(0.9, 0.1).shifted(-0.2, 0.4);
        assert!((center.x - 0.7).abs() < f64::EPSILON);
        assert!((center.y - 0.5).abs() < f64::EPSILON);
        assert!(!center.is_centered());

        let edge = center.shifted(-10.0, 10.0);
        assert!((edge.x).abs() < f64::EPSILON);
        assert!((edge.y - 1.0).abs() < f64::EPSILON);
        assert!(CropCenter::default().is_centered());
    }

    #[test]
    fn weight_ratios_use_settings() {
        let mut settings = Settings::default();
        settings.ratios[0] = 7.0;
        assert!((Weight::Large.ratio(&settings) - 7.0).abs() < f64::EPSILON);
        assert!((Weight::Tiny.ratio(&settings) - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn photo_aspect_respects_exif_rotation() {
        let mut photo = Photo {
            id: PhotoId::from_literal("p1"),
            path: PathBuf::from("a.jpg"),
            px: (400, 200),
            exif_rot: 90,
            weight: Weight::Medium,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
        };
        assert!((photo.aspect_ratio() - 0.5).abs() < f64::EPSILON);

        photo.exif_rot = 6;
        assert!((photo.aspect_ratio() - 0.5).abs() < f64::EPSILON);
        photo.px = (200, 400);
        photo.exif_rot = 8;
        assert!((photo.aspect_ratio() - 2.0).abs() < f64::EPSILON);
    }

    #[test]
    fn book_total_pages() {
        let mut book = Book::new();
        book.sections.push(Section {
            id: SectionId::from_literal("s1"),
            name: "A".to_owned(),
            pages: 3,
            photos: Vec::new(),
        });
        book.sections.push(Section {
            id: SectionId::from_literal("s2"),
            name: "B".to_owned(),
            pages: 5,
            photos: Vec::new(),
        });
        assert_eq!(book.total_pages(), 8);
    }
}
