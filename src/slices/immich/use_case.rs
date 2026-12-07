//! Orchestrierung des `immich`-Slices.
//!
//! Ein `std::thread` + `mpsc`-Worker (analog zum Thumbcache, AGENTS.md §3.6)
//! lädt Albenlisten und komplette Album-Snapshots. Reine Hilfsfunktionen
//! sind ohne Netzwerk testbar.

use std::{
    fs,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use super::{
    client::{self, Album, Asset},
    store::{self, ImmichConfig},
};

#[derive(Debug)]
enum Job {
    Albums { config: ImmichConfig },
    Album { config: ImmichConfig, album: Album },
}

/// Ergebnis eines Album-Downloads (Snapshot-Verzeichnis + Zähler).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumDownload {
    /// Verzeichnis, das `photos::use_case::open_folder` übergeben wird.
    pub dir: PathBuf,
    /// Erfolgreich heruntergeladene Bilder.
    pub count: usize,
    /// Übersprungene Assets (Videos, fremde Formate, Teilfehler).
    pub skipped: usize,
}

/// Nachricht des Workers an den UI-Thread.
#[derive(Debug)]
pub enum WorkResult {
    /// Albenliste ist da.
    Albums(Vec<Album>),
    /// Album-Snapshot ist fertig.
    Album {
        /// Anzeigename für die Statuszeile.
        name: String,
        /// Verzeichnis und Zähler.
        summary: AlbumDownload,
    },
    /// Der Auftrag ist fehlgeschlagen.
    Failed(String),
}

/// Was die Composition Root aus einem `UiState::poll()` heraus tun soll.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Statuszeile (grün).
    Info(String),
    /// Statuszeile (rot).
    Failure(String),
    /// Album liegt im Cache bereit; `main.rs` ruft `open_folder` damit auf.
    AlbumReady {
        /// Snapshot-Verzeichnis.
        dir: PathBuf,
        /// Anzeigename des Albums.
        album_name: String,
        /// Anzahl übersprungener Assets.
        skipped: usize,
    },
}

/// Serialisiert HTTP-Aufträge in genau einem Hintergrundthread.
pub struct ImmichLoader {
    jobs: Sender<Job>,
    results: Receiver<WorkResult>,
    pending: bool,
}

impl std::fmt::Debug for ImmichLoader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImmichLoader")
            .field("pending", &self.pending)
            .finish_non_exhaustive()
    }
}

impl Default for ImmichLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl ImmichLoader {
    /// Startet den Worker. Der Thread endet, sobald der Loader gedropt wird.
    #[must_use]
    pub fn new() -> Self {
        let (jobs_tx, jobs_rx) = mpsc::channel::<Job>();
        let (results_tx, results_rx) = mpsc::channel::<WorkResult>();
        let _worker = thread::spawn(move || {
            while let Ok(job) = jobs_rx.recv() {
                if results_tx.send(run_job(job)).is_err() {
                    break;
                }
            }
        });
        Self {
            jobs: jobs_tx,
            results: results_rx,
            pending: false,
        }
    }

    /// true, solange ein Auftrag läuft (UI sperrt die Buttons).
    #[must_use]
    pub const fn is_pending(&self) -> bool {
        self.pending
    }

    /// `GET /api/albums` anstoßen; false, wenn schon ein Auftrag läuft.
    pub fn request_albums(&mut self, config: ImmichConfig) -> bool {
        self.enqueue(Job::Albums { config })
    }

    /// Album-Snapshot anstoßen; false, wenn schon ein Auftrag läuft.
    pub fn request_album(&mut self, config: ImmichConfig, album: Album) -> bool {
        self.enqueue(Job::Album { config, album })
    }

    fn enqueue(&mut self, job: Job) -> bool {
        if self.pending || self.jobs.send(job).is_err() {
            return false;
        }
        self.pending = true;
        true
    }

    /// Nimmt ein fertiges Ergebnis ab (non-blocking, wie `ThumbLoader`).
    pub fn try_recv(&mut self) -> Option<WorkResult> {
        match self.results.try_recv() {
            Ok(result) => {
                self.pending = false;
                Some(result)
            }
            Err(_) => None,
        }
    }
}

fn run_job(job: Job) -> WorkResult {
    match job {
        Job::Albums { config } => match client::list_albums(&config) {
            Ok(albums) => WorkResult::Albums(albums),
            Err(error) => WorkResult::Failed(error.to_string()),
        },
        Job::Album { config, album } => match download_album(&config, &album) {
            Ok(summary) => WorkResult::Album {
                name: album.name,
                summary,
            },
            Err(error) => WorkResult::Failed(error),
        },
    }
}

/// Lädt alle Bild-Assets eines Albums in ein eigenes Snapshot-Verzeichnis.
///
/// Der Verzeichnisname enthält einen Hash der Asset-IDs: ein erneutes Öffnen
/// erzeugt einen neuen Snapshot, **ohne** Pfade zu überschreiben, auf die ein
/// bereits gespeichertes `*.foto.json` zeigt.
fn download_album(config: &ImmichConfig, album: &Album) -> Result<AlbumDownload, String> {
    let assets = client::album_assets(config, &album.id).map_err(|error| error.to_string())?;
    let dir = store::cache_root()
        .join("albums")
        .join(safe_dir_name(&album.id))
        .join(snapshot_key(&assets));
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;

    let mut count = 0_usize;
    let mut skipped = 0_usize;
    let mut first_error: Option<String> = None;
    for (index, asset) in assets.iter().enumerate() {
        let Some(extension) = client::asset_extension(asset) else {
            skipped += 1;
            continue;
        };
        let destination = dir.join(format!(
            "{:05}-{}.{}",
            index,
            safe_dir_name(&asset.id),
            extension
        ));
        match client::download_original(config, &asset.id, &destination) {
            Ok(()) => count += 1,
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error.to_string());
                }
                // Eine unvollständige Datei darf nicht in die Ablage geraten.
                let _ = fs::remove_file(&destination);
                skipped += 1;
            }
        }
    }
    if count == 0 {
        return Err(first_error.unwrap_or_else(|| "Keine unterstützten Bilder im Album".to_owned()));
    }
    Ok(AlbumDownload {
        dir,
        count,
        skipped,
    })
}

/// Prüft und normalisiert die Zugangsdaten vor einem Request.
pub fn prepare_config(raw: &ImmichConfig) -> Result<ImmichConfig, String> {
    let base_url = client::validate_base_url(&raw.base_url).map_err(|error| error.to_string())?;
    let api_key = raw.api_key.trim().to_owned();
    if api_key.is_empty() {
        return Err("API-Key fehlt".to_owned());
    }
    Ok(ImmichConfig { base_url, api_key })
}

/// Pfadsegment ohne Separier- oder Steuerzeichen.
#[must_use]
pub fn safe_dir_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "album".to_owned()
    } else {
        cleaned
    }
}

/// Stabiler FNV-1a-Hash über die Asset-IDs (Snapshot-Schlüssel ohne Crate).
#[must_use]
pub fn snapshot_key(assets: &[Asset]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for asset in assets {
        for byte in asset.id.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}
