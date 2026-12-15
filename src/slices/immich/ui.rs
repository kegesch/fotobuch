//! UI des `immich`-Slices: Zugangsdaten, Albenliste, „Album öffnen".
//!
//! Der Slice kennt `AppState` nicht. `poll()` liefert `Outcome`s, die
//! `main.rs` als Composition Root in Events bzw. `open_folder` übersetzt
//! (AGENTS.md §3: keine direkten Imports zwischen Slices).

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use eframe::egui::{self, Ui};

use crate::kernel::model::ImmichRef;

use super::{
    client::Album,
    store::{self, ImmichConfig},
    use_case::{CatalogEntry, ImmichLoader, MaterializeResult, Materializer, Outcome, WorkResult},
};

/// UI-Zustand des Slices (gehört zum Slice, nicht zum Kernel).
#[derive(Debug)]
pub struct UiState {
    config: ImmichConfig,
    config_path: Option<PathBuf>,
    albums: Vec<Album>,
    selected: usize,
    status: String,
    status_is_error: bool,
    show_key: bool,
    loader: ImmichLoader,
    /// Ablagen-Pfad → Infos für das Nachladen des Finalbilds.
    catalog: HashMap<PathBuf, CatalogEntry>,
    /// Zugangsdaten, mit denen das aktuelle Album geladen wurde.
    active_config: Option<ImmichConfig>,
    /// Lädt Finalbilder erst beim Drop in eine Sektion nach.
    materializer: Materializer,
}

impl Default for UiState {
    fn default() -> Self {
        let config_path = store::default_config_path();
        let (config, status, status_is_error) = match config_path.as_deref().map(store::load) {
            Some(Ok(Some(loaded))) => (loaded, "Immich-Konfiguration geladen".to_owned(), false),
            Some(Ok(None)) => (
                ImmichConfig::default(),
                "Immich: noch keine Zugangsdaten".to_owned(),
                false,
            ),
            Some(Err(error)) => (
                ImmichConfig::default(),
                format!("Immich-Konfiguration: {error}"),
                true,
            ),
            None => (
                ImmichConfig::default(),
                "Immich: kein Konfigurationsverzeichnis".to_owned(),
                true,
            ),
        };
        Self {
            config,
            config_path,
            albums: Vec::new(),
            selected: 0,
            status,
            status_is_error,
            show_key: false,
            loader: ImmichLoader::new(),
            catalog: HashMap::new(),
            active_config: None,
            materializer: Materializer::new(),
        }
    }
}

impl UiState {
    /// true, solange ein Hintergrundauftrag läuft (die Composition Root
    /// fordert dann Repaints an, damit Ergebnisse ankommen).
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.loader.is_pending() || self.materializer.is_pending()
    }

    /// true, wenn dieser Ablagen-Pfad ein Immich-Vorschaubild ist.
    #[must_use]
    pub fn is_immich_path(&self, path: &Path) -> bool {
        self.catalog.contains_key(path)
    }

    /// Stößt das Nachladen der Finalbilder an und liefert die Pfade, auf
    /// deren Ergebnis die Composition Root warten muss.
    pub fn materialize(&mut self, paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
        let config = self
            .active_config
            .clone()
            .ok_or_else(|| "Immich-Zugangsdaten fehlen — Album erneut öffnen".to_owned())?;
        let entries: Vec<CatalogEntry> = paths
            .iter()
            .filter_map(|path| self.catalog.get(path).cloned())
            .collect();
        Ok(self.materializer.request(&config, entries))
    }

    /// Nach erfolgreichem Nachladen: der Pfad ist jetzt ein lokales Finalbild
    /// und wird nicht erneut interceptet (sonst würde ein erneut emittiertes
    /// `PhotosAdd` immer wieder einen Download anstoßen).
    pub fn mark_materialized(&mut self, path: &Path) {
        self.catalog.remove(path);
    }

    /// Stößt das Nachladen fehlender Projekt-Assets aus der aktuell
    /// konfigurierten Immich-Instanz an. Liefert die Zielpfade, auf deren
    /// Fertigstellung die Composition Root warten muss.
    pub fn resolve_assets(&mut self, assets: &[ImmichRef]) -> Result<Vec<PathBuf>, String> {
        if assets.is_empty() {
            return Ok(Vec::new());
        }
        let config = super::use_case::prepare_config(&self.config)?;
        let root = store::cache_root();
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        for immich in assets {
            let path = super::use_case::resolved_asset_path_in(&root, immich);
            if !seen.insert(path.clone()) {
                continue;
            }
            entries.push(CatalogEntry {
                path,
                asset_id: immich.asset_id.clone(),
                needs_original: immich.needs_original,
                extension: immich.extension.clone(),
                captured_on: None,
            });
        }
        Ok(self.materializer.request(&config, entries))
    }

    /// Gibt alle fertigen Nachlade-Ergebnisse zurück (non-blocking).
    pub fn poll_materialized(&mut self) -> Vec<MaterializeResult> {
        let mut results = Vec::new();
        while let Some(result) = self.materializer.try_recv() {
            results.push(result);
        }
        results
    }

    fn set_status(&mut self, message: impl Into<String>, is_error: bool) {
        self.status = message.into();
        self.status_is_error = is_error;
    }

    /// Schreibt URL + API-Key in die benutzerspezifische Config-Datei.
    pub fn save_config(&self) -> Result<(), String> {
        let path = self
            .config_path
            .as_ref()
            .ok_or_else(|| "Kein Konfigurationsverzeichnis gefunden".to_owned())?;
        store::save(path, &self.config).map_err(|error| error.to_string())
    }

    fn prepared(&mut self) -> Result<ImmichConfig, String> {
        let config = super::use_case::prepare_config(&self.config)?;
        // Normalisierte URL im Feld anzeigen, ohne sie automatisch zu speichern.
        self.config.base_url.clone_from(&config.base_url);
        Ok(config)
    }

    /// Verarbeitet alle fertigen Worker-Ergebnisse und liefert Aufträge an
    /// die Composition Root zurück.
    pub fn poll(&mut self) -> Vec<Outcome> {
        let mut outcomes = Vec::new();
        while let Some(result) = self.loader.try_recv() {
            match result {
                WorkResult::Albums(albums) => {
                    let count = albums.len();
                    self.albums = albums;
                    self.selected = 0;
                    self.set_status(format!("{count} Alben geladen"), false);
                    outcomes.push(Outcome::Info(format!("{count} Alben aus Immich geladen")));
                }
                WorkResult::Album { name, preview } => {
                    let capture_dates = preview
                        .catalog
                        .iter()
                        .map(|entry| (entry.path.clone(), entry.captured_on.clone()))
                        .collect();
                    let immich_sources = preview
                        .catalog
                        .iter()
                        .map(|entry| (entry.path.clone(), entry.immich_ref()))
                        .collect();
                    self.catalog = preview
                        .catalog
                        .iter()
                        .map(|entry| (entry.path.clone(), entry.clone()))
                        .collect();
                    self.set_status(
                        format!(
                            "{} von {} Vorschaubildern aus „{name}“ bereit",
                            preview.count, preview.total
                        ),
                        false,
                    );
                    outcomes.push(Outcome::AlbumReady {
                        dir: preview.dir,
                        album_name: name,
                        total: preview.total,
                        failed: preview.failed,
                        capture_dates,
                        immich_sources,
                    });
                }
                WorkResult::Progress { done, total } => {
                    self.set_status(format!("{done}/{total} Vorschaubilder geladen …"), false);
                }
                WorkResult::Failed(message) => {
                    self.set_status(message.clone(), true);
                    outcomes.push(Outcome::Failure(message));
                }
            }
        }
        outcomes
    }
}

/// Aufklappbarer Bereich in der linken Bilder-Ablage.
pub fn ui(ui: &mut Ui, ui_state: &mut UiState) {
    egui::CollapsingHeader::new("Immich-Album öffnen")
        .default_open(false)
        .show(ui, |ui| {
            ui.label("Basis-URL (Server-Root, ohne /api)");
            ui.add(
                egui::TextEdit::singleline(&mut ui_state.config.base_url)
                    .hint_text("http(s)://immich.example.com:2283"),
            );
            ui.label(
                egui::RichText::new("Ohne Schema wird http:// angenommen.")
                    .weak()
                    .small(),
            );
            ui.label("API-Key (album.read, asset.read, asset.download)");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut ui_state.config.api_key)
                        .password(!ui_state.show_key)
                        .hint_text("API-Key"),
                );
                ui.checkbox(&mut ui_state.show_key, "zeigen");
            });
            if ui.button("Zugangsdaten speichern").clicked() {
                match ui_state.save_config() {
                    Ok(()) => ui_state.set_status("Zugangsdaten gespeichert", false),
                    Err(error) => ui_state.set_status(error, true),
                }
            }
            ui.label(
                egui::RichText::new("Der API-Key liegt im Klartext in der Config-Datei.")
                    .weak()
                    .small(),
            );
            ui.label(
                egui::RichText::new(
                    "Bei selbstsigniertem Zertifikat http:// nutzen oder die CA im OS-Trust-Store installieren.",
                )
                .weak()
                .small(),
            );
            ui.separator();

            let busy = ui_state.loader.is_pending();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!busy, egui::Button::new("Alben laden"))
                    .clicked()
                {
                    match ui_state.prepared() {
                        Ok(config) => {
                            if ui_state.loader.request_albums(config) {
                                ui_state.set_status("Lade Alben …", false);
                            } else {
                                ui_state.set_status("Ein Auftrag läuft bereits", true);
                            }
                        }
                        Err(error) => ui_state.set_status(error, true),
                    }
                }
                if busy {
                    ui.spinner();
                }
            });

            ui.label(
                egui::RichText::new(
                    "Die Ablage zeigt nur Vorschaubilder. Das Original wird erst beim \
                     Ablegen in eine Sektion geladen (HEIC/RAW als JPEG-Preview).",
                )
                .weak()
                .small(),
            );
            if ui_state.albums.is_empty() {
                ui.label("„Alben laden“, Album wählen, dann „Album öffnen“.");
            } else {
                let albums = ui_state.albums.clone();
                let mut selected = ui_state.selected.min(albums.len().saturating_sub(1));
                egui::ComboBox::from_label("Album").show_index(
                    ui,
                    &mut selected,
                    albums.len(),
                    |index| {
                        albums
                            .get(index)
                            .map(|album| album.name.clone())
                            .unwrap_or_default()
                    },
                );
                ui_state.selected = selected;

                if ui
                    .add_enabled(!busy, egui::Button::new("Album öffnen"))
                    .clicked()
                {
                    match ui_state.prepared() {
                        Ok(config) => {
                            if let Some(album) = ui_state.albums.get(ui_state.selected).cloned() {
                                if ui_state.loader.request_album(config.clone(), album) {
                                    ui_state.active_config = Some(config);
                                    ui_state.set_status("Lade Vorschaubilder …", false);
                                } else {
                                    ui_state.set_status("Ein Auftrag läuft bereits", true);
                                }
                            }
                        }
                        Err(error) => ui_state.set_status(error, true),
                    }
                }
            }

            let color = if ui_state.status_is_error {
                egui::Color32::from_rgb(230, 90, 90)
            } else {
                egui::Color32::from_gray(190)
            };
            ui.colored_label(color, &ui_state.status);
        });
}
