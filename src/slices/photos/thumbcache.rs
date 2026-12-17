//! Thumbnail-Loader des `photos`-Slices: 256 px RGBA8 in einem kleinen
//! Thread-Pool (`std::thread` + mpsc, kein Async-Framework — AGENTS.md §3).
//!
//! `image::open` dekodiert ein Foto zunächst **vollständig**, bevor verkleinert
//! wird; bei Kamera-JPEGs mit hoher Auflösung ist das pro Bild teuer. Deshalb:
//! * mehrere Worker-Threads statt eines (paralleler Durchsatz),
//! * **Dedupe pro Pfad**: ein Bild, das zugleich in der Ablage und in einer
//!   Sektion liegt, wird nur **einmal** dekodiert und an alle Foto-IDs verteilt,
//! * Ergebnis-Cache: erneute Anfragen (z. B. nach „Ordner öffnen") sind sofort
//!   fertig, ohne erneuten Decode;
//! * persistenter Cache im OS-Cache-Verzeichnis: auch nach einem Neustart
//!   werden bereits vorhandene Thumbnails nicht erneut dekodiert.

use std::{
    collections::{hash_map::DefaultHasher, HashMap, HashSet, VecDeque},
    env, fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    thread,
};

use crate::kernel::{events::ThumbData, model::PhotoId};

/// Ein Decode-Auftrag. Pfad und Cache-Verzeichnis — die Foto-IDs verwaltet der
/// Hauptthread, damit ein Pfad mehreren IDs zugeordnet werden kann.
#[derive(Debug)]
struct Job {
    path: PathBuf,
    cache_dir: Option<PathBuf>,
}

/// Rohes Ergebnis eines Workers (noch ohne Foto-ID).
#[derive(Debug)]
struct WorkerResult {
    path: PathBuf,
    data: Result<ThumbData, String>,
}

/// Fertiges Vorschaubild (oder Fehler) für eine Foto-ID samt Quellpfad.
///
/// Der Pfad gehört zum Ergebnis, damit die UI Texturen nach `(ID, Pfad)`
/// ablegen kann. Gleiche IDs aus Ablage und Buch (oder aus zwei Projektständen)
/// können so nie dieselbe Textur überschreiben.
#[derive(Debug)]
pub struct ThumbResult {
    pub id: PhotoId,
    pub path: PathBuf,
    pub data: Result<ThumbData, String>,
}

/// Hintergrund-Loader mit Thread-Pool, Pfad-Dedupe und Ergebnis-Cache.
#[derive(Debug)]
pub struct ThumbLoader {
    jobs_tx: Sender<Job>,
    results_rx: Receiver<WorkerResult>,
    /// Dauerhafter Cache für Thumbnails aus früheren Programmstarts.
    cache_dir: Option<PathBuf>,
    /// Bereits dekodierte Pfade → sofortige Antwort bei erneuter Anfrage.
    cache: HashMap<PathBuf, Result<ThumbData, String>>,
    /// In Arbeit: Pfad → alle Foto-IDs, die auf das Ergebnis warten.
    waiting: HashMap<PathBuf, Vec<PhotoId>>,
    /// Schon bearbeitete `(ID, Pfad)`-Paare: verhindert, dass der
    /// Frame-laufende Aufruf von `request_thumbnails` bei Cache-Treffern jeden
    /// Frame ein Ergebnis erzeugt. Gleiche IDs mit anderem Pfad dürfen erneut
    /// angefordert werden. Verschachtelt, damit Lookups ohne Klone von ID/Pfad
    /// funktionieren (der Aufruf läuft jeden Frame).
    seen: HashMap<PhotoId, HashSet<PathBuf>>,
    /// Abholbereite Ergebnisse für den Hauptthread.
    ready: VecDeque<ThumbResult>,
}

impl Default for ThumbLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl ThumbLoader {
    /// Startet den Decode-Thread-Pool.
    #[must_use]
    pub fn new() -> Self {
        Self::with_cache_dir(default_cache_dir())
    }

    /// Wie `new`, aber mit explizitem Cache-Verzeichnis für Tests.
    fn with_cache_dir(cache_dir: Option<PathBuf>) -> Self {
        let (jobs_tx, jobs_rx) = mpsc::channel::<Job>();
        let (results_tx, results_rx) = mpsc::channel::<WorkerResult>();
        let shared_rx = Arc::new(Mutex::new(jobs_rx));
        for _ in 0..worker_count() {
            let rx = Arc::clone(&shared_rx);
            let tx = results_tx.clone();
            thread::spawn(move || worker_loop(rx, tx));
        }
        drop(results_tx);
        Self {
            jobs_tx,
            results_rx,
            cache_dir,
            cache: HashMap::new(),
            waiting: HashMap::new(),
            seen: HashMap::new(),
            ready: VecDeque::new(),
        }
    }

    /// Fordert ein Thumbnail an. Pro `(id)` genau eine Auslieferung; pro Pfad
    /// genau **ein** Decode-Auftrag. Weitere IDs hängen am selben Ergebnis.
    /// Bequemlichkeits-Wrapper mit Besitzrechten (Tests); die UI nutzt
    /// `request_ref`, um pro Frame keine Schlüssel zu klonen.
    #[allow(clippy::needless_pass_by_value)]
    pub fn request(&mut self, id: PhotoId, path: PathBuf) {
        self.request_ref(&id, &path);
    }

    /// Wie `request`, aber mit geliehenen Schlüsseln: bereits gesehene Paare
    /// werden ohne jeden Klon erkannt. Wird vom frame-laufenden
    /// `request_thumbnails` genutzt.
    pub fn request_ref(&mut self, id: &PhotoId, path: &Path) {
        if self.seen.get(id).is_some_and(|paths| paths.contains(path)) {
            return;
        }
        self.seen
            .entry(id.clone())
            .or_default()
            .insert(path.to_path_buf());
        if let Some(data) = self.cache.get(path) {
            self.ready.push_back(ThumbResult {
                id: id.clone(),
                path: path.to_path_buf(),
                data: data.clone(),
            });
            return;
        }
        if let Some(ids) = self.waiting.get_mut(path) {
            ids.push(id.clone());
            return;
        }
        self.waiting.insert(path.to_path_buf(), vec![id.clone()]);
        let _ = self.jobs_tx.send(Job {
            path: path.to_path_buf(),
            cache_dir: self.cache_dir.clone(),
        });
    }

    /// Vergisst ausstehende und bereits ausgelieferte Zuordnungen, behält aber
    /// Decode-Cache, persistente Thumbnails und laufende Worker. Nach einem
    /// Projektwechsel/-Undo fragt die UI erneut an; alte Worker-Ergebnisse
    /// landen ohne wartende IDs nur noch im Pfad-Cache und können die neue
    /// Anzeige nicht mehr vergiftet.
    pub fn reset_deliveries(&mut self) {
        self.seen.clear();
        self.waiting.clear();
        self.ready.clear();
    }

    /// Nimmt das nächste fertige Thumbnail entgegen. Verdaut zunächst alle
    /// eingetroffenen Worker-Ergebnisse (Broadcast an die wartenden IDs) und
    /// liefert dann ein Ergebnis aus der Warteschlange.
    pub fn try_recv(&mut self) -> Option<ThumbResult> {
        while let Ok(result) = self.results_rx.try_recv() {
            let WorkerResult { path, data } = result;
            self.cache.insert(path.clone(), data.clone());
            if let Some(ids) = self.waiting.remove(&path) {
                for id in ids {
                    self.ready.push_back(ThumbResult {
                        id,
                        path: path.clone(),
                        data: data.clone(),
                    });
                }
            }
        }
        self.ready.pop_front()
    }
}

/// 2–4 Worker: genug für parallelen Durchsatz, ohne Dutzende Threads zu
/// starten. `available_parallelism` ist auf allen Zielplattformen verfügbar.
fn worker_count() -> usize {
    thread::available_parallelism().map_or(2, |count| count.get().clamp(2, 4))
}

/// `thread::spawn` verlangt `'static`-Captures, deshalb werden `Arc` und
/// `Sender` bewusst by-value übergeben (gezielte Ausnahme von
/// `needless_pass_by_value`).
#[allow(clippy::needless_pass_by_value)]
fn worker_loop(rx: Arc<Mutex<Receiver<Job>>>, tx: Sender<WorkerResult>) {
    loop {
        // Sperre nur für `recv` halten und danach sofort freigeben, damit die
        // anderen Worker parallel dekodieren können.
        let job = {
            let Ok(guard) = rx.lock() else {
                break;
            };
            let Ok(job) = guard.recv() else {
                break;
            };
            job
        };
        let data = decode_thumbnail(&job.path, job.cache_dir.as_deref());
        if tx
            .send(WorkerResult {
                path: job.path,
                data,
            })
            .is_err()
        {
            break;
        }
    }
}

fn decode_thumbnail(path: &Path, cache_dir: Option<&Path>) -> Result<ThumbData, String> {
    if let Some(dir) = cache_dir {
        if let Some(cached) = load_cached_thumbnail(path, dir) {
            return Ok(cached);
        }
    }

    // `image::open` wählt den Decoder allein nach der Dateiendung. Cache-Dateien
    // können vorübergehend andere Bytes enthalten (Immich-Vorschauen in .jpg),
    // daher das Format aus den Magic Bytes raten. Für normal benannte Dateien
    // ist das Ergebnis identisch, bei abweichender Endung robuster.
    let image = image::ImageReader::open(path)
        .map_err(|error| error.to_string())?
        .with_guessed_format()
        .map_err(|error| error.to_string())?
        .decode()
        .map_err(|error| error.to_string())?;
    let small = image.thumbnail(256, 256);
    let rgba = small.to_rgba8();
    let (width, height) = rgba.dimensions();
    let data = ThumbData {
        width,
        height,
        rgba: Arc::new(rgba.into_raw()),
    };
    if let Some(dir) = cache_dir {
        store_cached_thumbnail(path, dir, &data);
    }
    Ok(data)
}

/// Cache-Wurzel im nutzerbezogenen Datenverzeichnis. Bewusst ohne zusätzliche
/// `dirs`-Dependency; auf Windows ist `LOCALAPPDATA` immer gesetzt.
fn default_cache_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        env::var_os("LOCALAPPDATA")
            .map(|base| PathBuf::from(base).join("fotobuch").join("thumbnails"))
    }

    #[cfg(not(windows))]
    {
        let base = env::var_os("XDG_CACHE_HOME").map_or_else(
            || env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")),
            |xdg| Some(PathBuf::from(xdg)),
        );
        base.map(|path| path.join("fotobuch").join("thumbnails"))
    }
}

/// Cache-Schlüssel aus Pfad, Dateilänge und Änderungszeit. Dadurch wird ein
/// verändertes Original nicht versehentlich mit einem alten Thumbnail belegt.
fn thumbnail_cache_path(path: &Path, root: &Path) -> Option<PathBuf> {
    let metadata = fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?;
    let identity = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut hasher = DefaultHasher::new();
    identity.hash(&mut hasher);
    metadata.len().hash(&mut hasher);
    modified.hash(&mut hasher);
    Some(root.join(format!("{:016x}.thumb", hasher.finish())))
}

fn load_cached_thumbnail(path: &Path, root: &Path) -> Option<ThumbData> {
    let cache_path = thumbnail_cache_path(path, root)?;
    let bytes = fs::read(cache_path).ok()?;
    parse_cached_thumbnail(&bytes)
}

fn parse_cached_thumbnail(bytes: &[u8]) -> Option<ThumbData> {
    const MAGIC: &[u8; 4] = b"FTB1";
    const HEADER_BYTES: usize = 12;
    const MAX_EDGE: u32 = 256;

    if bytes.len() < HEADER_BYTES || &bytes[..4] != MAGIC {
        return None;
    }
    let width = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    let height = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    if width == 0 || height == 0 || width > MAX_EDGE || height > MAX_EDGE {
        return None;
    }
    let rgba_len = width.checked_mul(height)?.checked_mul(4)?;
    if usize::try_from(rgba_len).ok()? != bytes.len() - HEADER_BYTES {
        return None;
    }
    Some(ThumbData {
        width,
        height,
        rgba: Arc::new(bytes[HEADER_BYTES..].to_vec()),
    })
}

fn store_cached_thumbnail(path: &Path, root: &Path, data: &ThumbData) {
    let Some(cache_path) = thumbnail_cache_path(path, root) else {
        return;
    };
    if fs::create_dir_all(root).is_err() {
        return;
    }
    let mut bytes = Vec::with_capacity(12 + data.rgba.len());
    bytes.extend_from_slice(b"FTB1");
    bytes.extend_from_slice(&data.width.to_le_bytes());
    bytes.extend_from_slice(&data.height.to_le_bytes());
    bytes.extend_from_slice(&data.rgba);
    let _ = fs::write(cache_path, bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(loader: &mut ThumbLoader, wanted: usize) -> Vec<ThumbResult> {
        let mut got = Vec::new();
        for _ in 0..200_000 {
            if let Some(received) = loader.try_recv() {
                got.push(received);
            }
            if got.len() >= wanted {
                break;
            }
            std::thread::yield_now();
        }
        got
    }

    /// Immich-Vorschauen liegen zeitweise als WebP/PNG in einer `.jpg`-Datei
    /// (gleicher Pfad wie das spaetere Finalbild). Der Decoder muss deshalb
    /// die Magic Bytes statt der Endung auswerten.
    #[test]
    fn decode_thumbnail_guesses_format_from_bytes_not_extension() {
        let dir = std::env::temp_dir().join(format!("fotobuch-thumb-{}-guess", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("vorschau.jpg"); // enthaelt absichtlich PNG-Bytes
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::new(8, 6))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("PNG kodieren");
        std::fs::write(&path, &png).expect("Datei schreiben");

        let thumb = decode_thumbnail(&path, None).expect("Dekodieren trotz falscher Endung");
        // `thumbnail(256, 256)` skaliert kleine Bilder hoch; entscheidend ist,
        // dass überhaupt dekodiert wurde und das Seitenverhaeltnis stimmt.
        assert!(thumb.width > 0 && thumb.height > 0);
        assert_eq!(thumb.width * 6, thumb.height * 8);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn persistent_cache_is_reused_by_a_new_loader() {
        let dir = std::env::temp_dir().join(format!("fotobuch-thumb-{}-disk", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("quelle.png");
        let cache_dir = dir.join("cache");
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::new(8, 6))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("PNG kodieren");
        std::fs::write(&path, &png).expect("Testbild schreiben");
        let modified = std::fs::metadata(&path)
            .expect("Metadaten lesbar")
            .modified()
            .expect("Änderungszeit lesbar");

        let mut first = ThumbLoader::with_cache_dir(Some(cache_dir.clone()));
        first.request(PhotoId::from_literal("first"), path.clone());
        let got = collect(&mut first, 1);
        assert_eq!(got.len(), 1);
        assert!(got[0].data.is_ok());
        assert!(load_cached_thumbnail(&path, &cache_dir).is_some());

        // Die Quelle bleibt für den Cache-Schlüssel unverändert, ist aber
        // absichtlich nicht mehr dekodierbar. Ein zweiter Loader muss deshalb
        // zwingend aus dem persistenten Cache bedient werden.
        std::fs::write(&path, vec![0_u8; png.len()]).expect("Testbild überschreiben");
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("Testbild öffnen");
        file.set_times(std::fs::FileTimes::new().set_modified(modified))
            .expect("Änderungszeit zurücksetzen");
        drop(file);

        let mut second = ThumbLoader::with_cache_dir(Some(cache_dir));
        second.request(PhotoId::from_literal("second"), path);
        let got = collect(&mut second, 1);
        assert_eq!(got.len(), 1);
        assert!(
            got[0].data.is_ok(),
            "Cache-Treffer trotz defekter Originaldatei"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_persistent_cache_falls_back_to_decoding() {
        let dir =
            std::env::temp_dir().join(format!("fotobuch-thumb-{}-corrupt", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("Temp-Verzeichnis anlegbar");
        let path = dir.join("quelle.png");
        let cache_dir = dir.join("cache");
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::new(8, 6))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("PNG kodieren");
        std::fs::write(&path, &png).expect("Testbild schreiben");
        std::fs::create_dir_all(&cache_dir).expect("Cache-Verzeichnis anlegen");
        let cache_path = thumbnail_cache_path(&path, &cache_dir).expect("Cache-Pfad");
        std::fs::write(cache_path, b"defekt").expect("Defekten Cache schreiben");

        let thumb = decode_thumbnail(&path, Some(&cache_dir)).expect("Original bleibt dekodierbar");
        assert!(thumb.width > 0 && thumb.height > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loader_reports_missing_file() {
        let mut loader = ThumbLoader::new();
        let id = PhotoId::from_literal("missing");
        loader.request(id.clone(), PathBuf::from("C:/gibt-es-nicht/xyz.jpg"));
        let got = collect(&mut loader, 1);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, id);
        assert!(got[0].data.is_err());
    }

    #[test]
    fn one_path_feeds_all_waiting_ids() {
        let mut loader = ThumbLoader::new();
        let path = PathBuf::from("C:/gibt-es-nicht/dedupe.jpg");
        let a = PhotoId::from_literal("a");
        let b = PhotoId::from_literal("b");
        loader.request(a.clone(), path.clone());
        loader.request(b.clone(), path);
        let got = collect(&mut loader, 2);
        assert_eq!(got.len(), 2, "beide IDs erhalten dasselbe Ergebnis");
        let ids: HashSet<&PhotoId> = got.iter().map(|result| &result.id).collect();
        assert!(ids.contains(&a) && ids.contains(&b));
    }

    #[test]
    fn cached_path_is_delivered_without_new_decode() {
        let mut loader = ThumbLoader::new();
        let path = PathBuf::from("C:/gibt-es-nicht/cache.jpg");
        loader.request(PhotoId::from_literal("first"), path.clone());
        assert_eq!(collect(&mut loader, 1).len(), 1);

        // Neue ID, gleicher Pfad: sofort aus dem Cache, kein Worker nötig.
        loader.request(PhotoId::from_literal("second"), path);
        let got = collect(&mut loader, 1);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, PhotoId::from_literal("second"));
    }

    #[test]
    fn repeated_request_does_not_spam_results() {
        let mut loader = ThumbLoader::new();
        let path = PathBuf::from("C:/gibt-es-nicht/spam.jpg");
        let id = PhotoId::from_literal("once");
        for _ in 0..10 {
            loader.request(id.clone(), path.clone());
        }
        let got = collect(&mut loader, 1);
        assert_eq!(got.len(), 1, "eine ID wird genau einmal ausgeliefert");
    }

    #[test]
    fn same_id_with_different_path_is_delivered_twice_with_paths() {
        let mut loader = ThumbLoader::new();
        let id = PhotoId::from_literal("same");
        let first = PathBuf::from("C:/gibt-es-nicht/eins.jpg");
        let second = PathBuf::from("C:/gibt-es-nicht/zwei.jpg");
        loader.request(id.clone(), first.clone());
        loader.request(id, second.clone());
        let got = collect(&mut loader, 2);
        assert_eq!(got.len(), 2);
        let paths: HashSet<&PathBuf> = got.iter().map(|result| &result.path).collect();
        assert!(paths.contains(&first) && paths.contains(&second));
    }

    #[test]
    fn reset_deliveries_allows_request_again() {
        let mut loader = ThumbLoader::new();
        let id = PhotoId::from_literal("reset");
        let path = PathBuf::from("C:/gibt-es-nicht/reset.jpg");
        loader.request(id.clone(), path.clone());
        assert_eq!(collect(&mut loader, 1).len(), 1);

        loader.reset_deliveries();
        loader.request(id.clone(), path);
        let got = collect(&mut loader, 1);
        assert_eq!(got.len(), 1, "nach Reset wird erneut ausgeliefert");
        assert_eq!(got[0].id, id);
    }
}
