//! Event-Typen des gemeinsamen Busses. Slices kommunizieren **ausschließlich**
//! über diese Events und den geteilten `AppState` — nie durch direkte Imports.

use std::{path::PathBuf, sync::Arc};

use crate::kernel::{
    layout::LayoutPlan,
    model::{
        Book, CropCenter, ManualFrame, PageHint, PhotoId, PhotoSize, SectionId, Settings, SwapHint,
    },
};

/// Dekodiertes Vorschaubild (256 px, RGBA8) aus dem Hintergrundthread.
#[derive(Clone, Debug)]
pub struct ThumbData {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

/// Strategie, mit der der Auto-Modus die Bildquelle in Sektionen zerlegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoGrouping {
    /// Aufnahmedatum als Hauptkriterium; kleine benachbarte Tage werden
    /// zusammengeführt, große Tage bei `max_photos` geteilt.
    ByDay,
    /// Chronologische Blöcke mit genau `max_photos` Bildern (außer am Ende).
    ByCount,
}

/// Optionen eines Auto-Modus-Laufs. Die Werte werden vor der Verwendung
/// geklemmt; die UI bleibt damit auch bei manuell veränderten Feldern sicher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoOptions {
    pub grouping: AutoGrouping,
    pub min_photos: usize,
    pub max_photos: usize,
    pub photos_per_page: u16,
    /// Nur Bilder, die noch in keiner Sektion verwendet werden.
    pub only_unused: bool,
}

impl Default for AutoOptions {
    fn default() -> Self {
        Self {
            grouping: AutoGrouping::ByDay,
            min_photos: 8,
            max_photos: 30,
            photos_per_page: 6,
            only_unused: true,
        }
    }
}

/// Ein Bild der zuletzt geöffneten Quelle mit optionalem Aufnahmedatum
/// (`YYYY-MM-DD`). Der Pfad bleibt der Schlüssel zur Bilder-Ablage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoSourcePhoto {
    pub path: PathBuf,
    pub captured_on: Option<String>,
}

/// Ein Event im `VecDeque`-Bus aus `main.rs`.
#[derive(Clone, Debug)]
pub enum Event {
    // project
    /// Neues leeres Buch anlegen.
    ProjectNew,
    /// Projekt von Pfad laden (Dateidialog bereits aufgelöst).
    ProjectOpen(PathBuf),
    /// Projekt an Pfad speichern.
    ProjectSave(PathBuf),
    /// Projekt wurde geladen (vom `project`-Slice gesendet).
    BookLoaded(Book),
    /// Projekt wurde gespeichert.
    BookSaved(PathBuf),

    // sections
    /// Neue Sektion anlegen.
    SectionAdd(String),
    /// Sektion umbenennen.
    SectionRename(SectionId, String),
    /// Sektion entfernen.
    SectionRemove(SectionId),
    /// Sektion in der Reihenfolge verschieben (Index vor dem Entfernen/Ziel).
    SectionMove { from: usize, to: usize },
    /// Seitenanzahl einer Sektion ändern.
    SectionPagesChanged(SectionId, u16),

    // auto
    /// Sektionen aus der zuletzt geöffneten Bildquelle automatisch erstellen.
    AutoCreateRequested(AutoOptions),

    // photos
    /// Fotos von der Platte hinzufügen.
    PhotosAdd(SectionId, Vec<PathBuf>),
    /// Fotos sind dekodiert und ins Modell eingefügt.
    PhotosLoaded(SectionId),
    /// Foto entfernen.
    PhotoRemove(SectionId, PhotoId),
    /// Lokalen Dateipfad eines Fotos austauschen (z. B. nach dem Nachladen
    /// eines Immich-Bildes auf einem anderen Rechner).
    PhotoPathUpdated { photo_id: PhotoId, path: PathBuf },
    /// Foto innerhalb einer Sektion verschieben.
    PhotoMove {
        section_id: SectionId,
        from: usize,
        to: usize,
    },
    /// Zwei Fotos **derselben** Sektion tauschen (ein Undo-Schritt).
    PhotosSwap {
        section_id: SectionId,
        first: PhotoId,
        second: PhotoId,
    },
    /// Vorschaubild ist fertig (vom `photos`-Thumb-Loader).
    ThumbnailReady(PhotoId, PathBuf, ThumbData),

    // sizes
    /// Relative Größe eines einzelnen Fotos setzen (Beschluss 2026-12-14).
    SizeSet(SectionId, PhotoId, PhotoSize),
    /// Relative Größe aller Fotos einer Sektion setzen.
    SizeBulkSet(SectionId, PhotoSize),

    // crops
    /// Bildmittelpunkt im nicht-destruktiven Crop-Viewport setzen (SPEC-19).
    CropCenterSet(SectionId, PhotoId, CropCenter),
    /// Bildausschnitt wieder auf die Bildmitte zurücksetzen.
    CropCenterReset(SectionId, PhotoId),

    // frames
    /// Manuell gezogenen Bildrahmen setzen; die übrigen Fotos bleiben automatisch.
    FrameSet(SectionId, PhotoId, ManualFrame),
    /// Manuellen Rahmen entfernen und das Foto wieder automatisch anordnen.
    FrameReset(SectionId, PhotoId),

    // spans
    /// Optionales „über die Seitenmitte spannen" eines Fotos setzen (M4).
    SpanSet(SectionId, PhotoId, bool),

    // settings
    /// Einstellungen ersetzen.
    SettingsChanged(Settings),
    /// dm-Template laden, kompakt ins Projekt übernehmen und Seitenmaße setzen.
    TemplateChanged(PathBuf),
    /// Eingebettete Vorlage entfernen und Seitenmaße manuell weiterverwenden.
    TemplateRemoved,

    // layout
    /// Layout neu berechnen (Debounce in `layout::use_case`).
    RequestLayout,
    /// Layout ist fertig.
    LayoutReady(LayoutPlan),
    /// Ergebnis der Hintergrundsuche nach einem lohnenden Tausch (Same-Section).
    SwapHintReady(Option<SwapHint>),
    /// Ergebnis der Hintergrundsuche „Seite hinzufügen lohnt sich".
    PageHintReady(Option<PageHint>),

    // export_cewe
    /// Buch als `.mcfx` exportieren.
    RequestExport(PathBuf),
    /// Export abgeschlossen.
    ExportFinished(PathBuf),

    /// Letzte Buch-Änderung rückgängig machen.
    Undo,
    /// Rückgängig gemachte Änderung wiederherstellen.
    Redo,
    /// Benutzerhinweis (Statuszeile).
    Notify(String),
    /// Nicht behebbarer Fehler (Statuszeile, rot).
    Error(String),
}
