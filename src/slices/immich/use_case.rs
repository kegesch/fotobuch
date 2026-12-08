//! Orchestrierung des `immich`-Slices.
//!
//! Ein `std::thread` + `mpsc`-Worker (analog zum Thumbcache, AGENTS.md §3.6)
//! lädt Albenlisten und komplette Album-Snapshots. Reine Hilfsfunktionen
//! sind ohne Netzwerk testbar.

use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
        Mutex,
    },
    thread,
};

use super::{
    client::{self, Album, Asset},
    store::{self, ImmichConfig},
};

/// Parallel laufende Downloads pro Album (moderat, um die Instanz zu schonen).
const DOWNLOAD_WORKERS: usize = 4;

#[derive(Debug)]
enum Job {
    Albums { config: ImmichConfig },
    Album { config: ImmichConfig, album: Album },
}

/// Ein Download-Auftrag: ursprünglicher Index, Asset-ID, Zielpfad.
type DownloadItem = (usize, String, PathBuf);

/// Ergebnis eines Album-Downloads (Snapshot-Verzeichnis + Zähler).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumDownload {
    /// Verzeichnis, das `photos::use_case::open_folder` übergeben wird.
    pub dir: PathBuf,
    /// Erfolgreich heruntergeladene Bilder.
    pub count: usize,
    /// Bild-Assets, die Immich für das Album gemeldet hat (ohne Videos).
    pub total: usize,
    /// Übersprungen, weil das Format nicht unterstützt wird (HEIC/RAW).
    pub unsupported: usize,
    /// Übersprungen wegen eines Download-Fehlers.
    pub failed: usize,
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
    /// Fortschritt eines laufenden Downloads; beendet den Auftrag **nicht**.
    Progress {
        /// Bisher bearbeitete Bilder.
        done: usize,
        /// Gesamtzahl der Bilder.
        total: usize,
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
        /// Bild-Assets im Album (ohne Videos).
        total: usize,
        /// Übersprungen, weil das Format nicht unterstützt wird (HEIC/RAW).
        unsupported: usize,
        /// Übersprungen wegen eines Download-Fehlers.
        failed: usize,
    },
}

#[derive(Debug, Default)]
struct DownloadOutcome {
    count: usize,
    failed: usize,
    first_error: Option<String>,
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
                let result = run_job(job, &results_tx);
                if results_tx.send(result).is_err() {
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

    /// Nimmt ein Ergebnis ab (non-blocking, wie `ThumbLoader`).
    ///
    /// `Progress` lässt `pending` bewusst **true**, damit die Buttons während
    /// eines laufenden Downloads gesperrt bleiben.
    pub fn try_recv(&mut self) -> Option<WorkResult> {
        match self.results.try_recv() {
            Ok(result) => {
                if !matches!(result, WorkResult::Progress { .. }) {
                    self.pending = false;
                }
                Some(result)
            }
            Err(_) => None,
        }
    }
}

fn run_job(job: Job, progress: &Sender<WorkResult>) -> WorkResult {
    match job {
        Job::Albums { config } => match client::list_albums(&config) {
            Ok(albums) => WorkResult::Albums(albums),
            Err(error) => WorkResult::Failed(error.user_message()),
        },
        Job::Album { config, album } => match download_album(&config, &album, progress) {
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
/// bereits gespeichertes `*.foto.json` zeigt. Große Alben werden mit vier
/// Threads geladen und melden nach jedem Bild Fortschritt.
fn download_album(
    config: &ImmichConfig,
    album: &Album,
    progress: &Sender<WorkResult>,
) -> Result<AlbumDownload, String> {
    let assets = client::album_assets(config, &album.id).map_err(|error| error.user_message())?;
    let dir = store::cache_root()
        .join("albums")
        .join(safe_dir_name(&album.id))
        .join(snapshot_key(&assets));
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;

    let total_assets = assets.len();
    let mut jobs: VecDeque<DownloadItem> = VecDeque::new();
    let mut unsupported = 0_usize;
    for (index, asset) in assets.iter().enumerate() {
        let Some(extension) = client::asset_extension(asset) else {
            unsupported += 1;
            continue;
        };
        jobs.push_back((
            index,
            asset.id.clone(),
            dir.join(format!(
                "{:05}-{}.{}",
                index,
                safe_dir_name(&asset.id),
                extension
            )),
        ));
    }
    let total = jobs.len();
    if total == 0 {
        return Err(
            "Keine unterstützten Bilder im Album (leer oder nur Videos/HEIC/RAW)".to_owned(),
        );
    }

    let queue = Mutex::new(jobs);
    let done = AtomicUsize::new(0);
    let workers = DOWNLOAD_WORKERS.min(total);
    let outcomes: Vec<DownloadOutcome> = thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            let config = config.clone();
            let progress = progress.clone();
            let queue = &queue;
            let done = &done;
            handles
                .push(scope.spawn(move || download_worker(&config, queue, done, total, &progress)));
        }
        handles
            .into_iter()
            .map(|handle| {
                handle.join().unwrap_or_else(|_| DownloadOutcome {
                    count: 0,
                    failed: 0,
                    first_error: Some("Download-Thread abgebrochen".to_owned()),
                })
            })
            .collect()
    });

    let mut count = 0_usize;
    let mut failed = 0_usize;
    let mut first_error: Option<String> = None;
    for outcome in outcomes {
        count += outcome.count;
        failed += outcome.failed;
        if first_error.is_none() {
            first_error = outcome.first_error;
        }
    }
    if count == 0 {
        return Err(first_error.unwrap_or_else(|| "Kein Bild konnte geladen werden".to_owned()));
    }
    Ok(AlbumDownload {
        dir,
        count,
        total: total_assets,
        unsupported,
        failed,
    })
}

fn download_worker(
    config: &ImmichConfig,
    queue: &Mutex<VecDeque<DownloadItem>>,
    done: &AtomicUsize,
    total: usize,
    progress: &Sender<WorkResult>,
) -> DownloadOutcome {
    let mut outcome = DownloadOutcome::default();
    loop {
        let next = queue.lock().ok().and_then(|mut guard| guard.pop_front());
        let Some((_index, asset_id, destination)) = next else {
            break;
        };
        match client::download_original(config, &asset_id, &destination) {
            Ok(()) => outcome.count += 1,
            Err(error) => {
                if outcome.first_error.is_none() {
                    outcome.first_error = Some(error.user_message());
                }
                // Eine unvollständige Datei darf nicht in die Ablage geraten.
                let _ = fs::remove_file(&destination);
                outcome.failed += 1;
            }
        }
        let current = done.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = progress.send(WorkResult::Progress {
            done: current,
            total,
        });
    }
    outcome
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
