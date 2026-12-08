//! UI des `immich`-Slices: Zugangsdaten, Albenliste, „Album öffnen".
//!
//! Der Slice kennt `AppState` nicht. `poll()` liefert `Outcome`s, die
//! `main.rs` als Composition Root in Events bzw. `open_folder` übersetzt
//! (AGENTS.md §3: keine direkten Imports zwischen Slices).

use std::path::PathBuf;

use eframe::egui::{self, Ui};

use super::{
    client::Album,
    store::{self, ImmichConfig},
    use_case::{ImmichLoader, Outcome, WorkResult},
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
        }
    }
}

impl UiState {
    /// true, solange ein Hintergrundauftrag läuft (die Composition Root
    /// fordert dann Repaints an, damit Ergebnisse ankommen).
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        self.loader.is_pending()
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
                WorkResult::Album { name, summary } => {
                    self.set_status(
                        format!(
                            "{} von {} Bild-Assets aus „{name}“ bereit",
                            summary.count, summary.total
                        ),
                        false,
                    );
                    outcomes.push(Outcome::AlbumReady {
                        dir: summary.dir,
                        album_name: name,
                        total: summary.total,
                        unsupported: summary.unsupported,
                        failed: summary.failed,
                    });
                }
                WorkResult::Progress { done, total } => {
                    self.set_status(format!("{done}/{total} Bilder geladen …"), false);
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

            if ui_state.albums.is_empty() {
                ui.label("„Alben laden“ → Album wählen → „Album öffnen“.");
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
                                if ui_state.loader.request_album(config, album) {
                                    ui_state.set_status("Lade Album …", false);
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
