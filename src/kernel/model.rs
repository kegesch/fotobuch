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

/// Relative Größe eines Fotos, gemessen an den **Seitenmaßen des Fotobuchs**
/// (Beschluss 2026-12-14, ausdrückliche Nutzer-Freigabe).
///
/// Die Größe ersetzt das frühere `PhotoSize`: Sie ist ein Anteil der längeren
/// Nutzachse des Blatts — bei einem Hochkantbild die Nutzhöhe, bei einem
/// Querformatbild die Nutzbreite. `Full` ist damit eine **fixe Constraint**:
/// das Bild geht über die gesamte Höhe (portrait) bzw. Breite (landscape).
/// Die jeweils andere Achse wird innerhalb der harten AR-Grenzen gefüllt
/// (Cover-Crop, Cap `Settings.max_aspect_factor`) — nicht-destruktiv, der
/// `<cutout>`-Viewport bleibt im Export verschiebbar (SPEC-11/19).
///
/// Die drei kleineren Stufen bleiben weiche Flächenschlüssel; ihr Anteil
/// bestimmt die Größenverteilung im Auto-Layout. Alte `*.foto.json` werden
/// über die Serde-Aliase gelesen (`Large` → `Full`, `Medium` →
/// `ThreeQuarter`, `Small` → `Half`, `Tiny` → `Quarter`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum PhotoSize {
    /// Ganzer Anteil (1,0): volle Nutzhöhe bzw. Nutzbreite.
    #[serde(alias = "Large")]
    Full,
    /// Drei Viertel der Nutzachse (altes „Medium").
    #[serde(alias = "Medium")]
    #[default]
    ThreeQuarter,
    /// Hälfte der Nutzachse (altes „Small").
    #[serde(alias = "Small")]
    Half,
    /// Viertel der Nutzachse (altes „Tiny").
    #[serde(alias = "Tiny")]
    Quarter,
}

impl PhotoSize {
    /// Alle Stufen in der Reihenfolge ihrer Größe.
    #[must_use]
    pub const fn all() -> [Self; 4] {
        [Self::Full, Self::ThreeQuarter, Self::Half, Self::Quarter]
    }

    /// Anteil der Nutzachse (0 < e ≤ 1). Bei `Full` hart, sonst weich.
    #[must_use]
    pub const fn extent(self) -> f64 {
        match self {
            Self::Full => 1.0,
            Self::ThreeQuarter => 0.75,
            Self::Half => 0.5,
            Self::Quarter => 0.25,
        }
    }

    /// Weicher Flächenschlüssel für das Auto-Layout. Bewusst **linear** zum
    /// Anteil (nicht quadratisch), damit kleine Bilder nicht ganz verschwinden.
    #[must_use]
    pub const fn ratio(self) -> f64 {
        self.extent()
    }

    /// Ist diese Stufe eine fixe Constraint über die volle Nutzachse?
    #[must_use]
    pub const fn is_full(self) -> bool {
        matches!(self, Self::Full)
    }

    /// Deutsche Anzeigebezeichnung.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Full => "Ganz",
            Self::ThreeQuarter => "Dreiviertel",
            Self::Half => "Halb",
            Self::Quarter => "Viertel",
        }
    }

    /// Erläuterung der relativen Maße in der Bildoption.
    #[must_use]
    pub const fn detail(self) -> &'static str {
        match self {
            Self::Full => "ganze Höhe (Hochkant) / Breite (Quer)",
            Self::ThreeQuarter => "3/4 der Seite",
            Self::Half => "1/2 der Seite",
            Self::Quarter => "1/4 der Seite",
        }
    }
}

impl Display for PhotoSize {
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

/// Passiver Layout-Vorschlag des `layout`-Slices: eine zusätzliche Seite in
/// dieser Sektion würde die Gesamt-Fitness verbessern (Beschluss 2026-12-14).
///
/// Liegt im geteilten `AppState` (kein Persistenzformat). Der Nutzer entscheidet
/// per Badge-Klick; bis dahin bleibt `Section.pages` unverändert.
#[derive(Clone, Debug, PartialEq)]
pub struct PageHint {
    pub section_id: SectionId,
    /// Relative Fitness-Verbesserung in Prozent der bisherigen Fitness.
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

/// Herkunft eines Bildes aus einer Immich-Instanz.
///
/// Gespeichert wird nur die stabile Asset-ID samt Downloadart und Endung;
/// Basis-URL und API-Key bleiben bewusst in der lokalen Konfiguration
/// (`immich/store.rs`) und gelangen nie ins `*.foto.json`. Auf einem anderen
/// Rechner lädt die App fehlende Dateien über diese Referenz aus der dort
/// konfigurierten Immich-Instanz nach.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ImmichRef {
    /// Immich-Asset-ID (UUID).
    pub asset_id: String,
    /// true ⇒ `/api/assets/{id}/original`; false ⇒ großes Preview-JPEG
    /// (HEIC/RAW/AVIF werden serverseitig nach JPEG konvertiert).
    pub needs_original: bool,
    /// Endung der lokalen Cache-Datei (`jpg`, `png`, …).
    pub extension: String,
}

/// Ein Foto: Pfad, native Pixelmaße, EXIF-Rotation, Größe und Crop-Mittelpunkt.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Photo {
    pub id: PhotoId,
    pub path: PathBuf,
    /// Optionaler Immich-Ursprung; alte Projekte laden mit `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub immich: Option<ImmichRef>,
    pub px: (u32, u32),
    pub exif_rot: u16,
    /// Relative Größe statt Gewicht (Beschluss 2026-12-14). Alte Projekte mit
    /// `"weight": "…"` oder `"PhotoSize": "…"` laden über die Serde-Aliase.
    #[serde(alias = "weight", alias = "PhotoSize", default = "default_photo_size")]
    pub size: PhotoSize,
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

/// Serde-Default für Fotos ohne Größenfeld (alte Projekte: „Mittel").
const fn default_photo_size() -> PhotoSize {
    PhotoSize::ThreeQuarter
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
    fn photo_sizes_are_relative_to_the_page_axis() {
        assert!((PhotoSize::Full.extent() - 1.0).abs() < f64::EPSILON);
        assert!((PhotoSize::Half.extent() - 0.5).abs() < f64::EPSILON);
        assert!(PhotoSize::Full.is_full());
        assert!(!PhotoSize::ThreeQuarter.is_full());
        assert_eq!(PhotoSize::all().len(), 4);
    }

    #[test]
    fn legacy_weight_names_load_as_photo_sizes() {
        for (old, new) in [
            ("Large", PhotoSize::Full),
            ("Medium", PhotoSize::ThreeQuarter),
            ("Small", PhotoSize::Half),
            ("Tiny", PhotoSize::Quarter),
        ] {
            let json = format!("\"{old}\"");
            let size: PhotoSize = serde_json::from_str(&json).expect("Alias lesbar");
            assert_eq!(size, new);
        }
    }

    #[test]
    fn legacy_weight_field_loads_as_photo_size() {
        let photo: Photo = serde_json::from_str(
            r#"{"id":"p1","path":"a.jpg","px":[400,200],"exif_rot":0,"weight":"Large"}"#,
        )
        .expect("Altes Gewichts-Feld ladbar");
        assert_eq!(photo.size, PhotoSize::Full);

        let medium: Photo = serde_json::from_str(
            r#"{"id":"p2","path":"b.jpg","px":[400,200],"exif_rot":0,"weight":"Medium"}"#,
        )
        .expect("Altes Gewichts-Feld ladbar");
        assert_eq!(medium.size, PhotoSize::ThreeQuarter);
    }

    #[test]
    fn photo_aspect_respects_exif_rotation() {
        let mut photo = Photo {
            id: PhotoId::from_literal("p1"),
            path: PathBuf::from("a.jpg"),
            px: (400, 200),
            exif_rot: 90,
            size: PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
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
