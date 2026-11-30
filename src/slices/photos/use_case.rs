//! Logik des `photos`-Slices: Import, Dedupe, EXIF, Reorder, Thumbnail-Events.

use std::{
    collections::VecDeque,
    sync::atomic::{AtomicU64, Ordering},
};

use crate::kernel::{
    events::{Event, ThumbData},
    model::{Photo, PhotoId},
    state::AppState,
};

use super::ui::UiState;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Erzeugt eine eindeutige Foto-ID.
#[must_use]
pub fn next_id() -> PhotoId {
    PhotoId::new(format!("p{}", NEXT_ID.fetch_add(1, Ordering::Relaxed)))
}

/// Verarbeitet alle `photos`-Events.
pub fn handle(
    event: &Event,
    state: &mut AppState,
    events: &mut VecDeque<Event>,
    ui: &mut UiState,
) -> bool {
    match event {
        Event::PhotosAdd(section_id, paths) => {
            let mut added = 0_usize;
            if let Some(section) = state.book.section_mut(section_id) {
                for path in paths {
                    if section.photos.iter().any(|photo| photo.path == *path) {
                        continue;
                    }
                    let dimensions = image_dimensions(path);
                    match dimensions {
                        Ok((width, height)) => {
                            let exif_rot = super::exif::orientation_from_path(path).unwrap_or(0);
                            section.photos.push(Photo {
                                id: next_id(),
                                path: path.clone(),
                                px: (width, height),
                                exif_rot,
                                weight: crate::kernel::model::Weight::Medium,
                            });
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
        Event::ThumbnailReady(id, data) => {
            ui.incoming.push((id.clone(), data.clone()));
            true
        }
        _ => false,
    }
}

/// Liest die nativen Bildmaße, ohne das Bild vollständig zu dekodieren.
fn image_dimensions(path: &std::path::Path) -> Result<(u32, u32), String> {
    let reader = image::ImageReader::open(path).map_err(|error| error.to_string())?;
    let reader = reader
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    reader.into_dimensions().map_err(|error| error.to_string())
}

/// Meldet alle noch nicht angefragten Fotos dem Loader.
pub fn request_thumbnails(state: &AppState, ui: &mut UiState) {
    for section in &state.book.sections {
        for photo in &section.photos {
            ui.loader.request(photo.id.clone(), photo.path.clone());
        }
    }
}

/// Wandelt fertige Loader-Ergebnisse in `ThumbData` um (für die UI).
#[must_use]
pub fn take_incoming(ui: &mut UiState) -> Vec<(PhotoId, ThumbData)> {
    std::mem::take(&mut ui.incoming)
}
