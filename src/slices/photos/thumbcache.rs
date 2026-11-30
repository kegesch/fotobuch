//! Thumbnail-Loader des `photos`-Slices: 256 px RGBA8 in einem Hintergrundthread
//! (`std::thread` + mpsc, kein Async-Framework — AGENTS.md §3).

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use crate::kernel::{events::ThumbData, model::PhotoId};

/// Anfrage an den Loader.
#[derive(Debug)]
pub struct ThumbRequest {
    pub id: PhotoId,
    pub path: PathBuf,
}

/// Fertiges Vorschaubild (oder Fehler) aus dem Loader.
#[derive(Debug)]
pub struct ThumbResult {
    pub id: PhotoId,
    pub data: Result<ThumbData, String>,
}

/// Hintergrund-Loader mit Request-/Result-Kanälen.
#[derive(Debug)]
pub struct ThumbLoader {
    request_tx: Sender<ThumbRequest>,
    result_rx: Receiver<ThumbResult>,
    requested: HashSet<PhotoId>,
}

impl Default for ThumbLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl ThumbLoader {
    /// Startet den Decode-Thread.
    #[must_use]
    pub fn new() -> Self {
        let (request_tx, request_rx) = mpsc::channel::<ThumbRequest>();
        let (result_tx, result_rx) = mpsc::channel::<ThumbResult>();
        thread::spawn(move || {
            for request in request_rx {
                let data = decode_thumbnail(&request.path);
                let _ = result_tx.send(ThumbResult {
                    id: request.id,
                    data,
                });
            }
        });
        Self {
            request_tx,
            result_rx,
            requested: HashSet::new(),
        }
    }

    /// Fordert ein Thumbnail an (idempotent pro Foto-ID).
    pub fn request(&mut self, id: PhotoId, path: PathBuf) {
        if self.requested.insert(id.clone()) {
            let _ = self.request_tx.send(ThumbRequest { id, path });
        }
    }

    /// Nimmt das nächste fertige Thumbnail entgegen, falls vorhanden.
    #[must_use]
    pub fn try_recv(&self) -> Option<ThumbResult> {
        self.result_rx.try_recv().ok()
    }
}

fn decode_thumbnail(path: &PathBuf) -> Result<ThumbData, String> {
    let image = image::open(path).map_err(|error| error.to_string())?;
    let small = image.thumbnail(256, 256);
    let rgba = small.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(ThumbData {
        width,
        height,
        rgba: std::sync::Arc::new(rgba.into_raw()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loader_reports_missing_file() {
        let mut loader = ThumbLoader::new();
        let id = PhotoId::from_literal("missing");
        loader.request(id.clone(), PathBuf::from("C:/gibt-es-nicht/xyz.jpg"));
        let mut result = None;
        for _ in 0..100_000 {
            if let Some(received) = loader.try_recv() {
                result = Some(received);
                break;
            }
            std::thread::yield_now();
        }
        let result = result.expect("Loader antwortet");
        assert_eq!(result.id, id);
        assert!(result.data.is_err());
    }
}
