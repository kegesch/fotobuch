//! Event-Typen des gemeinsamen Busses. Slices kommunizieren **ausschließlich**
//! über diese Events und den geteilten `AppState` — nie durch direkte Imports.

use std::{path::PathBuf, sync::Arc};

use crate::kernel::{
    layout::LayoutPlan,
    model::{Book, CropCenter, PhotoId, SectionId, Settings, Weight},
};

/// Dekodiertes Vorschaubild (256 px, RGBA8) aus dem Hintergrundthread.
#[derive(Clone, Debug)]
pub struct ThumbData {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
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

    // photos
    /// Fotos von der Platte hinzufügen.
    PhotosAdd(SectionId, Vec<PathBuf>),
    /// Fotos sind dekodiert und ins Modell eingefügt.
    PhotosLoaded(SectionId),
    /// Foto entfernen.
    PhotoRemove(SectionId, PhotoId),
    /// Foto innerhalb einer Sektion verschieben.
    PhotoMove {
        section_id: SectionId,
        from: usize,
        to: usize,
    },
    /// Vorschaubild ist fertig (vom `photos`-Thumb-Loader).
    ThumbnailReady(PhotoId, ThumbData),

    // weights
    /// Gewicht eines einzelnen Fotos setzen.
    WeightSet(SectionId, PhotoId, Weight),
    /// Gewicht aller Fotos einer Sektion setzen.
    WeightBulkSet(SectionId, Weight),

    // crops
    /// Bildmittelpunkt im nicht-destruktiven Crop-Viewport setzen (SPEC-19).
    CropCenterSet(SectionId, PhotoId, CropCenter),
    /// Bildausschnitt wieder auf die Bildmitte zurücksetzen.
    CropCenterReset(SectionId, PhotoId),

    // spans
    /// Optionales „über die Seitenmitte spannen" eines Fotos setzen (M4).
    SpanSet(SectionId, PhotoId, bool),

    // settings
    /// Einstellungen ersetzen.
    SettingsChanged(Settings),
    /// dm-Template-Pfad setzen.
    TemplateChanged(PathBuf),

    // layout
    /// Layout neu berechnen (Debounce in `layout::use_case`).
    RequestLayout,
    /// Layout ist fertig.
    LayoutReady(LayoutPlan),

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
