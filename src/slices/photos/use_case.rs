//! Logik des `photos`-Slices: Bilder-Ablage (Ordner-Scan), Import, Dedupe,
//! EXIF, Reorder, Thumbnail-Events.
//!
//! Die **Ablage** (`UiState.library`) ist die Menge aller Bilder aus dem zuletzt
//! geöffneten Ordner plus alle im Buch bereits verwendeten Pfade. Sie ist reiner
//! Slice-UI-Zustand (kein Kernel-Typ, keine Änderung am `Book`-Persistenzformat):
//! `sync_used` wird jeden Frame aufgerufen und ergänzt bereits verwendete Pfade,
//! `open_folder` ersetzt die Ablage durch einen Ordner-Scan.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    hash::BuildHasher,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use crate::kernel::{
    events::{AutoSourcePhoto, Event, ThumbData},
    model::{Book, CropCenter, ImmichRef, Photo, PhotoId},
    state::AppState,
};

use super::ui::{LibraryEntry, UiState};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Erzeugt eine eindeutige Foto-ID (für Sektions-Fotos und Ablagen-Einträge).
#[must_use]
pub fn next_id() -> PhotoId {
    PhotoId::new(format!("p{}", NEXT_ID.fetch_add(1, Ordering::Relaxed)))
}

/// Hebt den ID-Zähler über alle bereits im Buch vergebenen `pN`-IDs, damit
/// neue Fotos nach dem Laden eines Projekts nie mit bestehenden kollidieren.
fn reserve_book_ids(book: &Book) {
    for section in &book.sections {
        for photo in &section.photos {
            let Some(number) = photo
                .id
                .as_str()
                .strip_prefix('p')
                .and_then(|rest| rest.parse::<u64>().ok())
            else {
                continue;
            };
            NEXT_ID.fetch_max(number.saturating_add(1), Ordering::Relaxed);
        }
    }
}

/// Gibt Ablagen-Einträgen, deren ID mit einem geladenen Buchfoto kollidiert,
/// frische IDs. Pfadbasierte Texturen bleiben davon unberührt.
fn rekey_colliding_library_ids(ui: &mut UiState, book: &Book) {
    let book_ids: HashSet<&PhotoId> = book
        .sections
        .iter()
        .flat_map(|section| &section.photos)
        .map(|photo| &photo.id)
        .collect();
    for entry in &mut ui.library {
        if book_ids.contains(&entry.id) {
            entry.id = next_id();
        }
    }
}

/// Verarbeitet alle `photos`-Events.
pub fn handle(
    event: &Event,
    state: &mut AppState,
    events: &mut VecDeque<Event>,
    ui: &mut UiState,
) -> bool {
    match event {
        Event::BookLoaded(_) => {
            reserve_book_ids(&state.book);
            rekey_colliding_library_ids(ui, &state.book);
            ui.reset_thumb_cache();
            true
        }
        Event::ProjectNew | Event::Undo | Event::Redo => {
            ui.reset_thumb_cache();
            true
        }
        Event::PhotosAdd(section_id, paths) => {
            let mut added = 0_usize;
            if let Some(section) = state.book.section_mut(section_id) {
                for path in paths {
                    if section.photos.iter().any(|photo| photo.path == *path) {
                        continue;
                    }
                    let immich = ui.immich_sources.get(path).cloned();
                    match photo_from_path_with_immich(path, immich) {
                        Ok(photo) => {
                            section.photos.push(photo);
                            added += 1;
                        }
                        Err(error) => {
                            events.push_back(Event::Error(format!(
                                "{}: {}",
                                path.display(),
                                error
                            )));
                        }
                    }
                }
            }
            if added > 0 {
                state.touch();
                events.push_back(Event::PhotosLoaded(section_id.clone()));
                events.push_back(Event::RequestLayout);
                events.push_back(Event::Notify(format!("{added} Foto(s) hinzugefügt")));
            }
            true
        }
        Event::PhotoPathUpdated { photo_id, path } => {
            let mut changed = false;
            for section in &mut state.book.sections {
                for photo in &mut section.photos {
                    if &photo.id == photo_id && photo.path.as_path() != path.as_path() {
                        let old = photo.path.clone();
                        photo.path.clone_from(path);
                        for entry in &mut ui.library {
                            if entry.path == old {
                                entry.path.clone_from(path);
                            }
                        }
                        changed = true;
                    }
                }
            }
            if changed {
                state.touch();
            }
            true
        }
        Event::PhotoRemove(section_id, photo_id) => {
            if let Some(section) = state.book.section_mut(section_id) {
                let before = section.photos.len();
                section.photos.retain(|photo| &photo.id != photo_id);
                if section.photos.len() != before {
                    state.touch();
                    events.push_back(Event::RequestLayout);
                }
            }
            true
        }
        Event::PhotoMove {
            section_id,
            from,
            to,
        } => {
            if let Some(section) = state.book.section_mut(section_id) {
                let count = section.photos.len();
                if *from < count && *to < count && from != to {
                    let photo = section.photos.remove(*from);
                    section.photos.insert(*to, photo);
                    state.touch();
                    events.push_back(Event::RequestLayout);
                }
            }
            true
        }
        Event::PhotosSwap {
            section_id,
            first,
            second,
        } => {
            if let Some(section) = state.book.section_mut(section_id) {
                let a = section.photos.iter().position(|photo| &photo.id == first);
                let b = section.photos.iter().position(|photo| &photo.id == second);
                if let (Some(a), Some(b)) = (a, b) {
                    if a != b {
                        // Ein einziger Undo-Schritt für den ganzen Tausch.
                        section.photos.swap(a, b);
                        state.touch();
                        events.push_back(Event::RequestLayout);
                        events.push_back(Event::Notify(
                            "Bilder getauscht — Layout verbessert".to_owned(),
                        ));
                    }
                }
            }
            true
        }
        Event::ThumbnailReady(id, path, data) => {
            ui.incoming.push((id.clone(), path.clone(), data.clone()));
            true
        }
        _ => false,
    }
}

/// Fügt ein einzelnes Bild aus der Ablage per Schnelleinfügen (`Shift + Klick`)
/// ganz hinten in die letzte Sektion ein.
///
/// Sendet `Event::PhotosAdd`, damit `main.rs` bei Immich-Bildern zuerst das
/// Finalbild nachlädt und Dedupe, Undo sowie Layout identisch zum Drag & Drop
/// ablaufen.
pub fn quick_insert_into_last_section(
    state: &AppState,
    events: &mut VecDeque<Event>,
    path: PathBuf,
) {
    let Some(last) = state.book.sections.last() else {
        events.push_back(Event::Error(
            "Keine Sektion vorhanden — zuerst eine Sektion anlegen".to_owned(),
        ));
        return;
    };
    if last.photos.iter().any(|photo| photo.path == path) {
        events.push_back(Event::Notify(format!(
            "Bild ist bereits in „{}“",
            last.name
        )));
        return;
    }
    events.push_back(Event::PhotosAdd(last.id.clone(), vec![path]));
}

/// Erzeugt ein vollständiges `Photo` aus einer Datei.
///
/// Wird vom normalen Import und vom Auto-Modus benutzt, damit Maße, EXIF und
/// Standardwerte identisch bleiben. Bei Immich muss die Datei vorher
/// materialisiert worden sein.
pub fn photo_from_path(path: &Path) -> Result<Photo, String> {
    photo_from_path_with_immich(path, None)
}

/// Wie `photo_from_path`, übernimmt aber optional die Immich-Herkunft.
pub fn photo_from_path_with_immich(
    path: &Path,
    immich: Option<ImmichRef>,
) -> Result<Photo, String> {
    let (width, height) = image_dimensions(path)?;
    let exif_rot = super::exif::orientation_from_path(path).unwrap_or(0);
    Ok(Photo {
        id: next_id(),
        path: path.to_path_buf(),
        immich,
        px: (width, height),
        exif_rot,
        size: crate::kernel::model::PhotoSize::ThreeQuarter,
        span: false,
        crop_center: CropCenter::default(),
        manual_frame: None,
    })
}

/// Merkt sich die Immich-Referenzen der zuletzt geöffneten Album-Quelle.
pub fn register_immich_sources<S: BuildHasher>(
    ui: &mut UiState,
    sources: HashMap<PathBuf, ImmichRef, S>,
) {
    ui.immich_sources.extend(sources);
}

/// Immich-Referenzen der zuletzt geöffnete(n) Quelle (für den Auto-Modus).
#[must_use]
pub const fn immich_sources(ui: &UiState) -> &HashMap<PathBuf, ImmichRef> {
    &ui.immich_sources
}

/// Ergänzt die Ablage um alle Pfade, die im Buch bereits einer Sektion
/// zugeordnet sind. Idempotent (Pfad-Dedupe), wird jeden Frame aufgerufen.
///
/// Prüft gegen einen Pfad-Index statt die gesamte Ablage pro Buchfoto linear
/// zu durchsuchen (das war bei vielen Bildern O(Buch × Ablage) pro Frame).
pub fn sync_used(ui: &mut UiState, state: &AppState) {
    let missing: Vec<PathBuf> = {
        let existing: HashSet<&Path> = ui
            .library
            .iter()
            .map(|entry| entry.path.as_path())
            .collect();
        let mut seen: HashSet<&Path> = HashSet::new();
        let mut missing = Vec::new();
        for section in &state.book.sections {
            for photo in &section.photos {
                // Noch nicht nachgeladene Immich-Bilder erscheinen erst in der
                // Ablage, wenn ihre lokale Datei bereitsteht (kein Fehler-Thumb).
                if photo.immich.is_some() && !photo.path.is_file() {
                    continue;
                }
                let path = photo.path.as_path();
                if existing.contains(path) || !seen.insert(path) {
                    continue;
                }
                missing.push(path.to_path_buf());
            }
        }
        missing
    };
    for path in missing {
        ui.library.push(LibraryEntry {
            id: next_id(),
            path,
            captured_on: None,
            capture_date_loaded: false,
            in_source: false,
        });
    }
}

/// Öffnet einen Ordner: die Ablage wird durch alle Bilddateien dieses Ordners
/// ersetzt; bereits im Buch verwendete Bilder bleiben zusätzlich sichtbar.
pub fn open_folder(ui: &mut UiState, state: &AppState, folder: &Path) -> Result<usize, String> {
    let entries = fs::read_dir(folder).map_err(|error| error.to_string())?;
    let mut found: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if path.is_file() && is_image(&path) {
            found.push(path);
        }
    }
    found.sort();
    let count = found.len();
    ui.library.clear();
    // Neue Einträge erhalten neue IDs; alte Texturen werden nicht mehr
    // referenziert und würden sich bei jedem Ordner-Wechsel ansammeln.
    ui.textures.clear();
    add_paths(ui, &found, true);
    sync_used(ui, state);
    Ok(count)
}

/// Überschreibt die Aufnahmetage der Ablage mit Source-Metadaten (z. B. aus
/// Immich). EXIF-Daten aus heruntergeladenen Vorschaubildern bleiben erhalten,
/// wenn die Quelle kein Datum liefert.
pub fn set_capture_dates<S: BuildHasher>(
    ui: &mut UiState,
    dates: &HashMap<PathBuf, Option<String>, S>,
) {
    for entry in &mut ui.library {
        if let Some(date) = dates.get(&entry.path) {
            entry.capture_date_loaded = true;
            if let Some(date) = date {
                entry.captured_on = Some(date.clone());
            }
        }
    }
}

/// Liefert nur die Bilder der zuletzt geöffneten Quelle, nicht die zusätzlich
/// eingeblendeten, bereits benutzten Projektbilder.
///
/// EXIF-Daten werden erst beim ersten Auto-Modus-Aufruf gelesen und danach im
/// Ablage-Eintrag gemerkt.
pub fn source_photos(ui: &mut UiState) -> Vec<AutoSourcePhoto> {
    for entry in &mut ui.library {
        if entry.in_source && !entry.capture_date_loaded {
            entry.captured_on = super::exif::capture_date_from_path(&entry.path);
            entry.capture_date_loaded = true;
        }
    }
    ui.library
        .iter()
        .filter(|entry| entry.in_source)
        .map(|entry| AutoSourcePhoto {
            path: entry.path.clone(),
            captured_on: entry.captured_on.clone(),
        })
        .collect()
}

/// Fügt Pfade mit einer stabilen Thumbnail-ID in die Ablage ein, ohne Duplikate.
/// Nutzt einen Pfad-Index, damit große Ordner nicht quadratisch laden.
fn add_paths(ui: &mut UiState, paths: &[PathBuf], in_source: bool) {
    let to_add: Vec<&Path> = {
        let existing: HashSet<&Path> = ui
            .library
            .iter()
            .map(|entry| entry.path.as_path())
            .collect();
        let mut seen: HashSet<&Path> = HashSet::new();
        let mut to_add = Vec::new();
        for path in paths {
            let borrowed = path.as_path();
            if existing.contains(borrowed) || !seen.insert(borrowed) {
                continue;
            }
            to_add.push(borrowed);
        }
        to_add
    };
    for path in to_add {
        ui.library.push(LibraryEntry {
            id: next_id(),
            path: path.to_path_buf(),
            captured_on: None,
            capture_date_loaded: false,
            in_source,
        });
    }
}

/// Unterstützte Bild-Endungen (groß-/kleingeschrieben).
fn is_image(path: &Path) -> bool {
    const EXTENSIONS: [&str; 8] = ["jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff"];
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            EXTENSIONS
                .iter()
                .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        })
}

/// Liest die nativen Bildmaße, ohne das Bild vollständig zu dekodieren.
fn image_dimensions(path: &std::path::Path) -> Result<(u32, u32), String> {
    let reader = image::ImageReader::open(path).map_err(|error| error.to_string())?;
    let reader = reader
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    reader.into_dimensions().map_err(|error| error.to_string())
}

/// Meldet alle noch nicht angefragten Fotos (Sektionen + Ablage) dem Loader.
/// Sektions-Fotos landen so u. a. im Texture-Cache der Buchvorschau, Ablagen-
/// Einträge im Raster der linken Seite.
pub fn request_thumbnails(state: &AppState, ui: &mut UiState) {
    for section in &state.book.sections {
        for photo in &section.photos {
            if photo.immich.is_some() && !photo.path.is_file() {
                continue;
            }
            ui.loader.request_ref(&photo.id, &photo.path);
        }
    }
    for entry in &ui.library {
        ui.loader.request_ref(&entry.id, &entry.path);
    }
}

/// Wandelt fertige Loader-Ergebnisse in `ThumbData` um (für die UI).
#[must_use]
pub fn take_incoming(ui: &mut UiState) -> Vec<(PhotoId, PathBuf, ThumbData)> {
    std::mem::take(&mut ui.incoming)
}
