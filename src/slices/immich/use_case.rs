//! Orchestrierung des `immich`-Slices.
//!
//! Ein `std::thread` + `mpsc`-Worker (analog zum Thumbcache, AGENTS.md §3.6)
//! lädt Albenlisten und **Vorschaubilder** für die Bilder-Ablage. Erst beim
//! Ablegen in eine Sektion lädt der `Materializer` das Original nach — die
//! Seitenleiste braucht dadurch keine großen Downloads. Reine Hilfsfunktionen
//! sind ohne Netzwerk testbar.
//!
//! Der Dateipfad in der Ablage bleibt beim Nachladen **identisch**: die
//! Vorschau wird atomar durch das Finalbild ersetzt. Damit bleiben
//! `Photo.path`, `*.foto.json`, EXIF-Maße und der `.mcfx`-BLOB unverändert
//! gültig (AGENTS.md §1/§2).

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
        Mutex,
    },
    thread,
};

use crate::kernel::model::ImmichRef;

use super::{
    client::{self, Album, Asset, PreviewSize},
    store::{self, ImmichConfig},
};

/// Parallel laufende Vorschaubild-Downloads pro Album.
const DOWNLOAD_WORKERS: usize = 4;

#[derive(Debug)]
enum Job {
    Albums { config: ImmichConfig },
    Album { config: ImmichConfig, album: Album },
}

/// Ein Download-Auftrag: Asset-ID und Zielpfad der Vorschau.
type PreviewItem = (String, PathBuf);

/// Ein Eintrag der Bilder-Ablage: Pfad plus alles, was das Nachladen des
/// Finalbilds braucht. Reihenfolge = Datumsreihenfolge des Albums.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
    /// Pfad in der Ablage (zunächst Vorschau, nach dem Drop Finalbild).
    pub path: PathBuf,
    /// Immich-Asset-ID.
    pub asset_id: String,
    /// true ⇒ `/original` nachladen. false ⇒ HEIC/RAW/AVIF: Immichs großes
    /// Preview-JPEG ist bereits das server-seitig konvertierte Finalbild.
    pub needs_original: bool,
    /// Endung der Cache-Datei (für die persistente Immich-Referenz).
    pub extension: String,
    /// Lokaler Aufnahmetag (`YYYY-MM-DD`) für den Auto-Modus.
    pub captured_on: Option<String>,
}

impl CatalogEntry {
    /// Persistente Referenz auf das Asset (ohne lokalen Pfad oder Zugangsdaten).
    #[must_use]
    pub fn immich_ref(&self) -> ImmichRef {
        ImmichRef {
            asset_id: self.asset_id.clone(),
            needs_original: self.needs_original,
            extension: self.extension.clone(),
        }
    }
}

/// Vorschaubilder eines Albums liegen bereit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumPreview {
    /// Verzeichnis für `photos::use_case::open_folder`.
    pub dir: PathBuf,
    /// Erfolgreich geladene Vorschaubilder.
    pub count: usize,
    /// Bild-Assets im Album (ohne Videos).
    pub total: usize,
    /// Fehlgeschlagene Vorschaubild-Downloads.
    pub failed: usize,
    /// Pfad → Nachlade-Information.
    pub catalog: Vec<CatalogEntry>,
}

/// Nachricht des Album-Workers an den UI-Thread.
#[derive(Debug)]
pub enum WorkResult {
    /// Albenliste ist da.
    Albums(Vec<Album>),
    /// Vorschaubilder sind da.
    Album {
        /// Anzeigename für die Statuszeile.
        name: String,
        /// Verzeichnis, Zähler und Katalog.
        preview: AlbumPreview,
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
        /// Verzeichnis mit den Vorschaubildern.
        dir: PathBuf,
        /// Anzeigename des Albums.
        album_name: String,
        /// Bild-Assets im Album (ohne Videos).
        total: usize,
        /// Fehlgeschlagene Vorschaubild-Downloads.
        failed: usize,
        /// Pfad → lokaler Aufnahmetag für die Auto-Gruppierung.
        capture_dates: HashMap<PathBuf, Option<String>>,
        /// Pfad → persistente Immich-Referenz für `Photo.immich`.
        immich_sources: HashMap<PathBuf, ImmichRef>,
    },
}

#[derive(Debug, Default)]
struct BatchOutcome {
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

    /// Vorschaubilder eines Albums anstoßen; false, wenn schon läuft.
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
        Job::Album { config, album } => match load_previews(&config, &album, progress) {
            Ok(preview) => WorkResult::Album {
                name: album.name,
                preview,
            },
            Err(error) => WorkResult::Failed(error),
        },
    }
}

/// Lädt für **alle** Bild-Assets eines Albums ein kleines Vorschaubild in ein
/// eigenes Snapshot-Verzeichnis. HEIC/RAW/AVIF werden dabei **nicht**
/// übersprungen: Immich erzeugt für jedes Asset eine Vorschau.
///
/// Der Verzeichnisname enthält einen Hash der Asset-IDs; `previews/` liegt
/// bewusst neben den alten `albums/`-Snapshots, damit bereits gespeicherte
/// `*.foto.json`-Pfade nicht angefasst werden. Vier Threads laden parallel
/// und melden nach jedem Bild Fortschritt.
fn load_previews(
    config: &ImmichConfig,
    album: &Album,
    progress: &Sender<WorkResult>,
) -> Result<AlbumPreview, String> {
    load_previews_into(config, album, &store::cache_root(), progress)
}

/// Wie `load_previews`, aber mit injizierbarem Cache-Root (für Unit-Tests).
pub(crate) fn load_previews_into(
    config: &ImmichConfig,
    album: &Album,
    root: &Path,
    progress: &Sender<WorkResult>,
) -> Result<AlbumPreview, String> {
    let assets = client::album_assets(config, &album.id).map_err(|error| error.user_message())?;
    let total = assets.len();
    if total == 0 {
        return Err("Das Album enthält keine Bilder".to_owned());
    }
    let dir = root
        .join("previews")
        .join(safe_dir_name(&album.id))
        .join(snapshot_key(&assets));
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;

    let mut jobs: VecDeque<PreviewItem> = VecDeque::with_capacity(total);
    let mut catalog = Vec::with_capacity(total);
    for (index, asset) in assets.iter().enumerate() {
        let path = dir.join(format!(
            "{:05}-{}.{}",
            index,
            safe_dir_name(&asset.id),
            client::cache_extension(asset)
        ));
        catalog.push(CatalogEntry {
            path: path.clone(),
            asset_id: asset.id.clone(),
            needs_original: client::needs_original(asset),
            extension: client::cache_extension(asset).to_owned(),
            captured_on: asset.captured_on.clone(),
        });
        jobs.push_back((asset.id.clone(), path));
    }

    let queue = Mutex::new(jobs);
    let done = AtomicUsize::new(0);
    let workers = DOWNLOAD_WORKERS.min(total);
    let outcomes: Vec<BatchOutcome> = thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            let config = config.clone();
            let progress = progress.clone();
            let queue = &queue;
            let done = &done;
            handles
                .push(scope.spawn(move || preview_worker(&config, queue, done, total, &progress)));
        }
        handles
            .into_iter()
            .map(|handle| {
                handle.join().unwrap_or_else(|_| BatchOutcome {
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
        return Err(
            first_error.unwrap_or_else(|| "Kein Vorschaubild konnte geladen werden".to_owned())
        );
    }
    Ok(AlbumPreview {
        dir,
        count,
        total,
        failed,
        catalog,
    })
}

fn preview_worker(
    config: &ImmichConfig,
    queue: &Mutex<VecDeque<PreviewItem>>,
    done: &AtomicUsize,
    total: usize,
    progress: &Sender<WorkResult>,
) -> BatchOutcome {
    let mut outcome = BatchOutcome::default();
    loop {
        let next = queue.lock().ok().and_then(|mut guard| guard.pop_front());
        let Some((asset_id, destination)) = next else {
            break;
        };
        // Bereits materialisierte Finalbilder dürfen beim erneuten Öffnen des
        // Albums **nicht** wieder durch eine Vorschau überschrieben werden:
        // gespeicherte `*.foto.json` zeigen auf genau diesen Pfad.
        let fetched = if destination.exists() {
            Ok(())
        } else {
            let temp = destination.with_extension("part");
            let _ = fs::remove_file(&temp);
            let result = client::download_preview(config, &asset_id, PreviewSize::Sidebar, &temp)
                .and_then(|()| fs::rename(&temp, &destination).map_err(client::ClientError::from));
            if result.is_err() {
                let _ = fs::remove_file(&temp);
            }
            result
        };
        match fetched {
            Ok(()) => outcome.count += 1,
            Err(error) => {
                if outcome.first_error.is_none() {
                    outcome.first_error = Some(error.user_message());
                }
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

/// Ergebnis eines Nachlade-Auftrags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaterializeResult {
    /// Finalbild liegt am selben Pfad bereit.
    Ready {
        /// Pfad in der Ablage.
        path: PathBuf,
    },
    /// Nachladen fehlgeschlagen; die Vorschau bleibt unverändert erhalten.
    Failed {
        /// Pfad in der Ablage.
        path: PathBuf,
        /// Fehlermeldung für die Statuszeile.
        message: String,
    },
}

#[derive(Debug)]
struct MaterializeJob {
    config: ImmichConfig,
    entry: CatalogEntry,
}

/// Lädt beim Drop in eine Sektion das Finalbild nach und ersetzt die
/// Vorschaubild-Datei **atomar am selben Pfad**.
///
/// `fs::rename` ersetzt auf Windows wie auf POSIX eine vorhandene Datei.
/// Für HEIC/RAW/AVIF wird stattdessen Immichs großes JPEG-Preview geladen —
/// die bereits auf dem Server durchgeführte „HEIC → JPG"-Konvertierung,
/// ohne neue C-Dependency und ohne Cropping/Scaling.
pub struct Materializer {
    jobs: Sender<MaterializeJob>,
    results: Receiver<MaterializeResult>,
    immediate: VecDeque<MaterializeResult>,
    inflight: HashSet<PathBuf>,
}

impl std::fmt::Debug for Materializer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Materializer")
            .field("inflight", &self.inflight.len())
            .finish_non_exhaustive()
    }
}

impl Default for Materializer {
    fn default() -> Self {
        Self::new()
    }
}

impl Materializer {
    /// Startet den Nachlade-Worker.
    #[must_use]
    pub fn new() -> Self {
        let (jobs_tx, jobs_rx) = mpsc::channel::<MaterializeJob>();
        let (results_tx, results_rx) = mpsc::channel::<MaterializeResult>();
        let _worker = thread::spawn(move || {
            while let Ok(job) = jobs_rx.recv() {
                let result = materialize_one(&job.config, &job.entry);
                if results_tx.send(result).is_err() {
                    break;
                }
            }
        });
        Self {
            jobs: jobs_tx,
            results: results_rx,
            immediate: VecDeque::new(),
            inflight: HashSet::new(),
        }
    }

    /// Stößt Nachladen an und liefert die Pfade, auf deren Ergebnis gewartet
    /// werden muss. Ein bereits laufender Pfad wird nicht doppelt geladen,
    /// taucht aber in der Rückgabe auf (mehrere Drops können warten).
    pub fn request(&mut self, config: &ImmichConfig, entries: Vec<CatalogEntry>) -> Vec<PathBuf> {
        let mut awaited = Vec::with_capacity(entries.len());
        for entry in entries {
            let path = entry.path.clone();
            if !self.inflight.insert(path.clone()) {
                awaited.push(path);
                continue;
            }
            if self
                .jobs
                .send(MaterializeJob {
                    config: config.clone(),
                    entry,
                })
                .is_err()
            {
                self.inflight.remove(&path);
                self.immediate.push_back(MaterializeResult::Failed {
                    path: path.clone(),
                    message: "Nachlade-Worker nicht erreichbar".to_owned(),
                });
            }
            awaited.push(path);
        }
        awaited
    }

    /// Nimmt ein Ergebnis ab (non-blocking).
    pub fn try_recv(&mut self) -> Option<MaterializeResult> {
        if let Some(result) = self.immediate.pop_front() {
            return Some(result);
        }
        match self.results.try_recv() {
            Ok(result) => {
                let path = match &result {
                    MaterializeResult::Ready { path } | MaterializeResult::Failed { path, .. } => {
                        path.clone()
                    }
                };
                self.inflight.remove(&path);
                Some(result)
            }
            Err(_) => None,
        }
    }

    /// true, solange Nachlade-Aufträge laufen.
    #[must_use]
    pub fn is_pending(&self) -> bool {
        !self.inflight.is_empty() || !self.immediate.is_empty()
    }
}

fn materialize_one(config: &ImmichConfig, entry: &CatalogEntry) -> MaterializeResult {
    // Erst in eine `.part`-Datei schreiben, dann atomar ersetzen: ein
    // fehlschlagender Download darf die Vorschau nie zerstören.
    let temp = entry.path.with_extension("part");
    let _ = fs::remove_file(&temp);
    let outcome = entry
        .path
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .map_err(client::ClientError::from)
        .and_then(|()| {
            if entry.needs_original {
                client::download_original(config, &entry.asset_id, &temp)
            } else {
                client::download_preview(config, &entry.asset_id, PreviewSize::Full, &temp)
            }
        })
        .and_then(|()| fs::rename(&temp, &entry.path).map_err(client::ClientError::from));
    match outcome {
        Ok(()) => MaterializeResult::Ready {
            path: entry.path.clone(),
        },
        Err(error) => {
            let _ = fs::remove_file(&temp);
            MaterializeResult::Failed {
                path: entry.path.clone(),
                message: error.user_message(),
            }
        }
    }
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

/// Zielpfad eines Projekt-Assets auf dem aktuellen Rechner.
///
/// Deterministisch aus Asset-ID und Endung, unabhängig vom Album-Snapshot
/// des ursprünglichen Rechners. Nur bekannte Bildendungen werden verwendet,
/// damit eine präparierte Projektdatei keinen Ausbruch aus dem Cache bauen kann.
#[must_use]
pub fn resolved_asset_path(immich: &ImmichRef) -> PathBuf {
    resolved_asset_path_in(&store::cache_root(), immich)
}

/// Wie `resolved_asset_path`, aber mit injizierbarem Cache-Root (Test).
#[must_use]
pub fn resolved_asset_path_in(root: &Path, immich: &ImmichRef) -> PathBuf {
    let extension = match immich.extension.trim().to_ascii_lowercase().as_str() {
        "png" => "png",
        "webp" => "webp",
        "gif" => "gif",
        "bmp" => "bmp",
        "tif" | "tiff" => "tiff",
        // jpg/jpeg und unbekannte Endungen fallen sicher auf jpg zurück.
        _ => "jpg",
    };
    root.join("assets")
        .join(format!("{}.{}", safe_dir_name(&immich.asset_id), extension))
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
