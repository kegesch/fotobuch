//! Composition Root: eframe-App, Slice-Registry und Event-Bus (`VecDeque`).
//!
//! Layout der Oberfläche (Nutzervorgabe):
//! * **links** (`SidePanel`): die Bilder-Ablage (`photos`) und darüber die
//!   aufklappbare Immich-Quelle (`immich`) als zweite Bildquelle.
//! * **Mitte** (`CentralPanel`): ein Block pro Sektion mit Namen, Drop-Ziel,
//!   zugehörigen Doppelseiten und Seiten-Buttons am Blockende; Klick auf ein
//!   Bild öffnet die Bildoptionen.
//! * **oben**: Projekt-Aktionen, Status, Tore zu Einstellungen/Export (als
//!   Fenster, damit links nichts anderes steht).
//!
//! Alle Fachlogik liegt in `fotobuch::slices`; dieses Modul verdrahtet nur.

use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
};

use eframe::egui;
use fotobuch::{
    kernel::{
        events::{AutoOptions, AutoSourcePhoto, Event},
        model::{PhotoId, SectionId},
        state::AppState,
    },
    slices::{
        auto, crops, export_cewe, frames, immich, layout, photos, preview, project, sections,
        settings, sizes, spans,
    },
};

/// Ein Drop, der erst nach dem Nachladen der Finalbilder in die Sektion
/// eingefügt wird. Der Pfad bleibt identisch — es wird nur gewartet, damit
/// `image_dimensions`/EXIF und der Export immer die vollen Bytes sehen.
struct PendingAdd {
    /// Zielsektion.
    section_id: SectionId,
    /// Pfade in der ursprünglichen Drop-Reihenfolge.
    paths: Vec<PathBuf>,
    /// `None` = noch offen, `Some(true)` = bereit, `Some(false)` = Fehler.
    remaining: HashMap<PathBuf, Option<bool>>,
}

/// Ein Auto-Modus-Lauf, der bei Immich noch auf die Finalbilder wartet.
struct PendingAuto {
    options: AutoOptions,
    source: Vec<AutoSourcePhoto>,
    /// `None` = noch offen, `Some(true)` = bereit, `Some(false)` = Fehler.
    remaining: HashMap<PathBuf, Option<bool>>,
}

/// Fehlende Immich-Bilder eines geladenen Projekts, die nachgeladen werden.
struct PendingResolve {
    /// Zielpfad → Fotos, deren `path` nach Erfolg umgezogen wird.
    targets: HashMap<PathBuf, Vec<PhotoId>>,
    /// `None` = noch offen, `Some(true)` = bereit, `Some(false)` = Fehler.
    remaining: HashMap<PathBuf, Option<bool>>,
}

/// Die App: gemeinsamer State, Event-Queue und UI-Zustände der Slices.
#[derive(Default)]
struct App {
    state: AppState,
    events: VecDeque<Event>,
    project_ui: project::ui::UiState,
    photos_ui: photos::ui::UiState,
    immich_ui: immich::ui::UiState,
    auto_ui: auto::ui::UiState,
    preview_ui: preview::ui::UiState,
    hint_state: layout::use_case::HintState,
    page_hint_state: layout::use_case::PageHintState,
    show_settings: bool,
    show_export: bool,
    show_auto: bool,
    /// Ausgewähltes Foto für die Bildoptionen (transienter UI-Zustand).
    selected: Option<(SectionId, PhotoId)>,
    /// Drops, die auf ihre nachgeladenen Finalbilder warten.
    pending_adds: Vec<PendingAdd>,
    /// Auto-Läufe, die auf ihre nachgeladenen Immich-Finalbilder warten.
    pending_autos: Vec<PendingAuto>,
    /// Beim Projekt-Öffnen fehlende Immich-Dateien, die nachgeladen werden.
    pending_resolves: Vec<PendingResolve>,
}

impl App {
    /// Zerlegt einen `PhotosAdd` in lokale Pfade (sofort) und Immich-Pfade
    /// (Nachladen anstoßen, Einfügen verzögern). So landet nie ein reines
    /// Vorschaubild in einer Sektion oder im `.mcfx`-BLOB.
    fn intercept_photos_add(
        &mut self,
        section_id: SectionId,
        paths: Vec<PathBuf>,
    ) -> Option<Event> {
        let immich_paths: Vec<PathBuf> = paths
            .iter()
            .filter(|path| self.immich_ui.is_immich_path(path))
            .cloned()
            .collect();
        if immich_paths.is_empty() {
            return Some(Event::PhotosAdd(section_id, paths));
        }
        let direct: Vec<PathBuf> = paths
            .iter()
            .filter(|path| !self.immich_ui.is_immich_path(path))
            .cloned()
            .collect();
        match self.immich_ui.materialize(&immich_paths) {
            Ok(awaited) => {
                if !awaited.is_empty() {
                    self.events.push_back(Event::Notify(format!(
                        "{} Original(e) werden nachgeladen …",
                        awaited.len()
                    )));
                    let remaining = awaited.iter().map(|path| (path.clone(), None)).collect();
                    self.pending_adds.push(PendingAdd {
                        section_id: section_id.clone(),
                        paths: awaited,
                        remaining,
                    });
                }
            }
            Err(message) => self.events.push_back(Event::Error(message)),
        }
        if direct.is_empty() {
            None
        } else {
            Some(Event::PhotosAdd(section_id, direct))
        }
    }

    /// Startet den Auto-Modus. Immich-Quellen werden zuerst materialisiert,
    /// damit keine kleinen Vorschaubilder in Sektionen oder Export gelangen.
    fn start_auto(&mut self, options: AutoOptions) {
        if !self.pending_autos.is_empty() {
            self.events.push_back(Event::Notify(
                "Ein Auto-Modus-Lauf läuft bereits".to_owned(),
            ));
            return;
        }
        let source = photos::use_case::source_photos(&mut self.photos_ui);
        let selected = auto::use_case::select_source(&options, &source, &self.state);
        if selected.is_empty() {
            self.events.push_back(Event::Error(
                "Keine passenden Bilder in der zuletzt geöffneten Quelle".to_owned(),
            ));
            return;
        }
        let immich_paths: Vec<PathBuf> = selected
            .iter()
            .filter(|item| self.immich_ui.is_immich_path(&item.path))
            .map(|item| item.path.clone())
            .collect();
        if immich_paths.is_empty() {
            self.run_auto(&options, &selected);
            return;
        }
        match self.immich_ui.materialize(&immich_paths) {
            Ok(awaited) => {
                if awaited.is_empty() {
                    self.run_auto(&options, &selected);
                    return;
                }
                self.events.push_back(Event::Notify(format!(
                    "{} Immich-Original(e) werden für den Auto-Modus nachgeladen …",
                    awaited.len()
                )));
                let remaining = awaited.iter().map(|path| (path.clone(), None)).collect();
                self.pending_autos.push(PendingAuto {
                    options,
                    source: selected,
                    remaining,
                });
            }
            Err(message) => self.events.push_back(Event::Error(message)),
        }
    }

    /// Führt die eigentliche Sektionsbildung nach abgeschlossenem Materializen aus.
    fn run_auto(&mut self, options: &AutoOptions, source: &[AutoSourcePhoto]) {
        let before = self.state.book.clone();
        let immich_sources = photos::use_case::immich_sources(&self.photos_ui).clone();
        auto::use_case::create(
            options,
            source,
            &mut self.state,
            &mut self.events,
            move |path| {
                photos::use_case::photo_from_path_with_immich(
                    path,
                    immich_sources.get(path).cloned(),
                )
            },
        );
        if self.state.book != before {
            self.project_ui.push_undo(&before);
        }
    }

    /// Lädt fehlende Dateien von Immich-Fotos eines geladenen Projekts über
    /// die lokale Immich-Konfiguration nach (z. B. Projekt von anderem PC).
    fn start_immich_resolution(&mut self) {
        let mut targets: HashMap<PathBuf, Vec<PhotoId>> = HashMap::new();
        let mut assets = Vec::new();
        for section in &self.state.book.sections {
            for photo in &section.photos {
                let Some(immich) = &photo.immich else {
                    continue;
                };
                if photo.path.is_file() {
                    continue;
                }
                let target = immich::use_case::resolved_asset_path(immich);
                if !targets.contains_key(&target) {
                    assets.push(immich.clone());
                }
                targets.entry(target).or_default().push(photo.id.clone());
            }
        }
        if targets.is_empty() {
            return;
        }
        match self.immich_ui.resolve_assets(&assets) {
            Ok(awaited) => {
                let remaining = awaited.iter().map(|path| (path.clone(), None)).collect();
                let count: usize = targets.values().map(Vec::len).sum();
                self.pending_resolves
                    .push(PendingResolve { targets, remaining });
                self.events.push_back(Event::Notify(format!(
                    "{count} Immich-Bild(er) aus dem Projekt werden nachgeladen …"
                )));
            }
            Err(message) => self.events.push_back(Event::Error(format!(
                "Immich-Projektbilder können nicht nachgeladen werden: {message}"
            ))),
        }
    }

    /// Verarbeitet alle anstehenden Events, bis die Queue leer ist.
    fn drain_events(&mut self) {
        while let Some(event) = self.events.pop_front() {
            let event = match event {
                Event::PhotosAdd(section_id, paths) => self.intercept_photos_add(section_id, paths),
                Event::AutoCreateRequested(options) => {
                    self.start_auto(options);
                    None
                }
                Event::BookLoaded(book) => {
                    self.start_immich_resolution();
                    Some(Event::BookLoaded(book))
                }
                other => Some(other),
            };
            let Some(event) = event else {
                continue;
            };
            let was_dirty = self.state.layout_dirty;
            let layout_ready = matches!(event, Event::LayoutReady(_));
            // Nur Events, die das Buch tatsächlich ändern können, brauchen eine
            // Undo-Kopie. Vorher wurde bei jedem `ThumbnailReady`/`Notify` das
            // gesamte Buch geklont und verglichen — bei vielen Bildern O(N²).
            let before = if book_may_change(&event) {
                Some(self.state.book.clone())
            } else {
                None
            };

            match &event {
                Event::Notify(message) => self.state.info(message.clone()),
                Event::Error(message) => self.state.error(message.clone()),
                _ => {}
            }

            project::use_case::handle(
                &event,
                &mut self.state,
                &mut self.events,
                &mut self.project_ui,
            );
            sections::use_case::handle(&event, &mut self.state, &mut self.events);
            photos::use_case::handle(
                &event,
                &mut self.state,
                &mut self.events,
                &mut self.photos_ui,
            );
            sizes::use_case::handle(&event, &mut self.state, &mut self.events);
            frames::use_case::handle(&event, &mut self.state, &mut self.events);
            spans::use_case::handle(&event, &mut self.state, &mut self.events);
            crops::use_case::handle(&event, &mut self.state, &mut self.events);
            settings::use_case::handle(&event, &mut self.state, &mut self.events);
            layout::use_case::handle(&event, &mut self.state, &mut self.events);
            preview::ui::handle(&event, &mut self.preview_ui);
            export_cewe::use_case::handle(&event, &mut self.state, &mut self.events);

            if let Some(before) = before {
                if self.state.book != before {
                    self.project_ui.push_undo(&before);
                }
            }

            if self.state.layout_dirty && !was_dirty {
                layout::use_case::note_change(&mut self.state);
            }
            // Tausch-Vorschlag erst nach dem fertigen Plan suchen; der Worker
            // rechnet unabhängig weiter und liefert `SwapHintReady` zurück.
            if layout_ready {
                self.hint_state.start(&self.state.book);
                self.page_hint_state.start(&self.state.book);
            }
        }
    }

    /// Verwirft eine Auswahl, deren Foto inzwischen entfernt wurde.
    fn prune_selection(&mut self) {
        let Some((section_id, photo_id)) = self.selected.clone() else {
            return;
        };
        let exists = self
            .state
            .book
            .section(&section_id)
            .is_some_and(|section| section.photos.iter().any(|photo| photo.id == photo_id));
        if !exists {
            self.selected = None;
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(hint) = self.hint_state.poll(&self.state.book) {
            self.events.push_back(Event::SwapHintReady(hint));
        }
        if let Some(hint) = self.page_hint_state.poll(&self.state.book) {
            self.events.push_back(Event::PageHintReady(hint));
        }
        while let Some(result) = self.photos_ui.loader.try_recv() {
            match result.data {
                Ok(data) => {
                    self.events
                        .push_back(Event::ThumbnailReady(result.id, result.path, data));
                }
                Err(message) => self
                    .events
                    .push_back(Event::Error(format!("Thumbnail: {message}"))),
            }
        }

        // Immich-Slice: der Slice liefert nur `Outcome`s, die Verdrahtung mit
        // der Bilder-Ablage bleibt bewusst hier in der Composition Root.
        for outcome in self.immich_ui.poll() {
            match outcome {
                immich::use_case::Outcome::Info(message) => {
                    self.events.push_back(Event::Notify(message));
                }
                immich::use_case::Outcome::Failure(message) => {
                    self.events.push_back(Event::Error(message));
                }
                immich::use_case::Outcome::AlbumReady {
                    dir,
                    album_name,
                    total,
                    failed,
                    capture_dates,
                    immich_sources,
                } => {
                    photos::use_case::register_immich_sources(&mut self.photos_ui, immich_sources);
                    match photos::use_case::open_folder(&mut self.photos_ui, &self.state, &dir) {
                        Ok(loaded) => {
                            photos::use_case::set_capture_dates(
                                &mut self.photos_ui,
                                &capture_dates,
                            );
                            let hint = if failed > 0 {
                                format!(" ({failed} Vorschaubilder fehlgeschlagen)")
                            } else {
                                String::new()
                            };
                            self.events.push_back(Event::Notify(format!(
                            "{loaded} von {total} Vorschaubildern aus Immich-Album „{album_name}“ geladen{hint} · Originale werden beim Ablegen nachgeladen"
                        )));
                        }
                        Err(error) => self.events.push_back(Event::Error(error)),
                    }
                }
            }
        }

        // Finalbilder sind da: wartende Drops jetzt erst in die Sektionen
        // einfügen (Pfade sind unverändert; `mark_materialized` verhindert,
        // dass das erneute PhotosAdd wieder einen Download anstößt).
        for result in self.immich_ui.poll_materialized() {
            let (path, success, message) = match result {
                immich::use_case::MaterializeResult::Ready { path } => {
                    self.immich_ui.mark_materialized(&path);
                    (path, true, None)
                }
                immich::use_case::MaterializeResult::Failed { path, message } => {
                    (path, false, Some(message))
                }
            };
            if let Some(message) = message {
                self.events.push_back(Event::Error(message));
            }
            for pending in &mut self.pending_adds {
                if let Some(slot) = pending.remaining.get_mut(&path) {
                    *slot = Some(success);
                }
            }
            for pending in &mut self.pending_autos {
                if let Some(slot) = pending.remaining.get_mut(&path) {
                    *slot = Some(success);
                }
            }
            if success {
                let mut resolved_ids = Vec::new();
                for pending in &self.pending_resolves {
                    if let Some(ids) = pending.targets.get(&path) {
                        resolved_ids.extend(ids.iter().cloned());
                    }
                }
                for photo_id in resolved_ids {
                    self.events.push_back(Event::PhotoPathUpdated {
                        photo_id,
                        path: path.clone(),
                    });
                }
            }
            for pending in &mut self.pending_resolves {
                if let Some(slot) = pending.remaining.get_mut(&path) {
                    *slot = Some(success);
                }
            }
        }
        let mut finished = Vec::new();
        for (index, pending) in self.pending_adds.iter().enumerate() {
            if pending.remaining.values().all(Option::is_some) {
                let ready: Vec<PathBuf> = pending
                    .paths
                    .iter()
                    .filter(|path| {
                        pending
                            .remaining
                            .get(*path)
                            .and_then(|slot| *slot)
                            .unwrap_or(false)
                    })
                    .cloned()
                    .collect();
                if !ready.is_empty() {
                    self.events
                        .push_back(Event::PhotosAdd(pending.section_id.clone(), ready));
                }
                finished.push(index);
            }
        }
        for index in finished.into_iter().rev() {
            self.pending_adds.remove(index);
        }

        let mut finished_autos = Vec::new();
        for (index, pending) in self.pending_autos.iter().enumerate() {
            if pending.remaining.values().all(Option::is_some) {
                let ready: Vec<AutoSourcePhoto> = pending
                    .source
                    .iter()
                    .filter(|item| {
                        pending
                            .remaining
                            .get(&item.path)
                            .and_then(|slot| *slot)
                            .unwrap_or(true)
                    })
                    .cloned()
                    .collect();
                finished_autos.push((index, pending.options.clone(), ready));
            }
        }
        for (index, options, source) in finished_autos.into_iter().rev() {
            self.pending_autos.remove(index);
            self.run_auto(&options, &source);
        }

        let mut finished_resolves = Vec::new();
        for (index, pending) in self.pending_resolves.iter().enumerate() {
            if pending.remaining.values().all(Option::is_some) {
                let resolved_photos: usize = pending
                    .targets
                    .iter()
                    .filter(|(path, _)| {
                        pending
                            .remaining
                            .get(*path)
                            .and_then(|slot| *slot)
                            .unwrap_or(false)
                    })
                    .map(|(_, ids)| ids.len())
                    .sum();
                finished_resolves.push((index, resolved_photos));
            }
        }
        for (index, resolved_photos) in finished_resolves.into_iter().rev() {
            self.pending_resolves.remove(index);
            if resolved_photos > 0 {
                self.events.push_back(Event::Notify(format!(
                    "{resolved_photos} Immich-Bild(er) aus dem Projekt nachgeladen"
                )));
            }
        }

        self.drain_events();
        layout::use_case::tick(&self.state, &mut self.events);
        self.drain_events();
        self.prune_selection();

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            project::ui::ui(ui, &self.state, &mut self.events, &mut self.project_ui);
            ui.horizontal(|ui| {
                ui.toggle_value(&mut self.show_auto, "Auto-Modus");
                ui.toggle_value(&mut self.show_settings, "Einstellungen");
                ui.toggle_value(&mut self.show_export, "Export (.mcfx)");
                let color = if self.state.status_is_error {
                    egui::Color32::from_rgb(230, 90, 90)
                } else {
                    egui::Color32::from_gray(190)
                };
                ui.colored_label(color, &self.state.status);
            });
        });

        // Breite begrenzen: ein SidePanel misst seinen Inhalt in einem
        // Sizing-Pass mit unbegrenzter Breite; ohne Obergrenze wächst es auf
        // die ganze Fensterbreite, sobald ein Raster viele Kacheln hat.
        egui::SidePanel::left("bilder")
            .default_width(360.0)
            .min_width(260.0)
            .max_width(480.0)
            .resizable(true)
            .show(ctx, |ui| {
                immich::ui::ui(ui, &mut self.immich_ui);
                photos::ui::ui(ui, &self.state, &mut self.events, &mut self.photos_ui);
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            board(
                ui,
                &self.state,
                &mut self.events,
                &mut self.preview_ui,
                &mut self.selected,
            );
        });

        if self.show_auto {
            let mut open = self.show_auto;
            let source = photos::use_case::source_photos(&mut self.photos_ui);
            let busy = !self.pending_autos.is_empty() || self.immich_ui.is_busy();
            egui::Window::new("Auto-Modus")
                .open(&mut open)
                .default_width(420.0)
                .show(ctx, |ui| {
                    auto::ui::ui(
                        ui,
                        &self.state,
                        &mut self.events,
                        &mut self.auto_ui,
                        &source,
                        busy,
                    );
                });
            self.show_auto = open;
        }
        if self.show_settings {
            let mut open = self.show_settings;
            egui::Window::new("Einstellungen")
                .open(&mut open)
                .show(ctx, |ui| {
                    settings::ui::ui(ui, &mut self.state, &mut self.events);
                });
            self.show_settings = open;
        }
        if self.show_export {
            let mut open = self.show_export;
            egui::Window::new("Export (.mcfx)")
                .open(&mut open)
                .show(ctx, |ui| {
                    export_cewe::ui::ui(ui, &self.state, &mut self.events);
                });
            self.show_export = open;
        }
        if self.selected.is_some() {
            let mut open = true;
            egui::Window::new("Bildoptionen")
                .resizable(false)
                .open(&mut open)
                .show(ctx, |ui| {
                    sizes::ui::photo_options(ui, &self.state, &mut self.events, &mut self.selected);
                    ui.separator();
                    spans::ui::span_toggle(ui, &self.state, &mut self.events, &self.selected);
                    if let Some((section_id, photo_id)) = &self.selected {
                        crops::ui::options(ui, &self.state, &mut self.events, section_id, photo_id);
                        frames::ui::options(
                            ui,
                            &self.state,
                            &mut self.events,
                            section_id,
                            photo_id,
                        );
                    }
                });
            if !open {
                self.selected = None;
            }
        }

        // eframe geht ohne explizite Anforderung in den Wartezustand; ein
        // Hintergrundauftrag des Immich-Slices würde sonst sein Ergebnis nie
        // abholen (endloses Spinner). Solange ein Auftrag läuft: repainten.
        if self.immich_ui.is_busy()
            || self.hint_state.is_busy()
            || !self.pending_autos.is_empty()
            || !self.pending_resolves.is_empty()
        {
            ctx.request_repaint();
        }
    }
}

/// Rand um den sichtbaren Bereich, in dem Spreads noch gezeichnet werden
/// (verhindert Aufpoppen beim Scrollen, ohne alle Seiten zu rendern).
const SPREAD_VIRTUALIZE_MARGIN: f32 = 200.0;

/// Ob ein Event das `Book` ändern kann und deshalb für Undo gesichert werden
/// muss. Undo/Redo/PhotoPathUpdated sind bewusst ausgenommen (bestehendes
/// Verhalten); reine Status-/Thumbnail-/Layout-Events brauchen keine Kopie.
const fn book_may_change(event: &Event) -> bool {
    matches!(
        event,
        Event::ProjectNew
            | Event::ProjectOpen(_)
            | Event::SectionAdd(_)
            | Event::SectionRename(..)
            | Event::SectionRemove(_)
            | Event::SectionMove { .. }
            | Event::SectionPagesChanged(..)
            | Event::PhotosAdd(..)
            | Event::PhotoRemove(..)
            | Event::PhotoMove { .. }
            | Event::PhotosSwap { .. }
            | Event::SizeSet(..)
            | Event::SizeBulkSet(..)
            | Event::CropCenterSet(..)
            | Event::CropCenterReset(..)
            | Event::FrameSet(..)
            | Event::FrameReset(..)
            | Event::SpanSet(..)
            | Event::SettingsChanged(..)
            | Event::TemplateChanged(..)
            | Event::TemplateRemoved
    )
}

/// Hauptfläche: ein Block pro Sektion mit Kopf, zugehörigen Doppelseiten und
/// Seiten-Buttons am Ende. Die SPEC-08-Paarung bleibt global; ein grenz-
/// überschreitender Spread wird in beiden beteiligten Sektionsblöcken gezeigt,
/// wobei jeder Block nur seine eigene Seitenhälfte zeichnet.
/// Jeder Sektionskopf und jeder Spread ist eine `dnd_drop_zone` für `PathBuf`.
/// Bildklicks und Crop-Züge werden an die Composition Root gereicht.
fn board(
    ui: &mut egui::Ui,
    state: &AppState,
    events: &mut VecDeque<Event>,
    preview_ui: &mut preview::ui::UiState,
    selected: &mut Option<(SectionId, PhotoId)>,
) {
    let page_sections = preview::ui::page_section_indices(&state.book);
    let spreads = preview::ui::spread_indices(page_sections.len());
    // Einmal pro Frame bauen statt einmal pro Spread: bei vielen Seiten/Bildern
    // war das der dominierende Aufwand jedes Scroll-Frames.
    let previews = preview::ui::PhotoPreviews::new(&state.book);
    let frame_hit = preview::ui::begin_frame(ui.ctx(), preview_ui, &previews);
    if let Some((section_id, photo_id, center)) = frame_hit.crop_center {
        events.push_back(Event::CropCenterSet(section_id, photo_id, center));
    }
    if let Some((section_id, photo_id, frame)) = frame_hit.frame {
        events.push_back(Event::FrameSet(section_id, photo_id, frame));
    }

    ui.vertical(|ui| {
        ui.heading("Fotobuch");
        ui.horizontal(|ui| {
            ui.label(format!(
                "{} Seiten · {} Doppelseiten",
                state.book.total_pages(),
                preview::ui::spread_count(page_sections.len())
            ));
            ui.label("Seitenbreite passt sich automatisch dem Fenster an");
        });
        ui.label(
            "Bilder links per Drag & Drop auf eine Sektion oder Doppelseite ziehen; Bildklick öffnet die Optionen; Ziehen im Bild verschiebt den Ausschnitt; blaue Griffe verändern Breite/Höhe",
        );
        ui.separator();

        egui::ScrollArea::vertical().show_viewport(ui, |ui, _viewport| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 12.0;

                if state.book.sections.is_empty() {
                    sections::ui::add_button(ui, state, events);
                    ui.label("Noch keine Sektion vorhanden.");
                    return;
                }

                let section_of = |page: Option<usize>| -> Option<SectionId> {
                    page.and_then(|index| page_sections.get(index).copied())
                        .and_then(|section_index| state.book.sections.get(section_index))
                        .map(|section| section.id.clone())
                };

                let mut page_start = 0usize;
                for (section_index, section) in state.book.sections.iter().enumerate() {
                    let section_id = section.id.clone();
                    let section_pages = usize::from(section.pages);
                    let page_end = (page_start + section_pages).min(page_sections.len());
                    let frame = egui::Frame::group(ui.style());
                    frame.show(ui, |ui| {
                        let (_, dropped) =
                            ui.dnd_drop_zone::<PathBuf, _>(egui::Frame::NONE, |ui| {
                                sections::ui::section_header(ui, state, events, section_index);
                                sections::ui::page_hint_badge(
                                    ui,
                                    state,
                                    events,
                                    section_index,
                                );
                                ui.label(
                                    egui::RichText::new(
                                        "Bilder hier ablegen oder unten auf eine Doppelseite ziehen",
                                    )
                                    .weak()
                                    .small(),
                                );
                            });
                        if let Some(path) = dropped {
                            events.push_back(Event::PhotosAdd(
                                section_id.clone(),
                                vec![(*path).clone()],
                            ));
                        }

                        ui.separator();
                        ui.label(
                            egui::RichText::new("Doppelseiten mit Seiten dieser Sektion")
                                .strong()
                                .small(),
                        );
                        ui.label("Seite 1 beginnt rechts · die Falz liegt in der Seitenmitte");

                        if page_start < page_end {
                            let first_spread = preview::ui::spread_index_for_page(page_start);
                            let last_spread = preview::ui::spread_index_for_page(page_end - 1);
                            for spread_index in first_spread..=last_spread {
                                let Some(&(left, right)) = spreads.get(spread_index) else {
                                    continue;
                                };
                                if !preview::ui::spread_has_section(
                                    left,
                                    right,
                                    &page_sections,
                                    section_index,
                                ) {
                                    continue;
                                }
                                ui.push_id(
                                    ("section-spread", section.id.as_str(), spread_index),
                                    |ui| {
                                        let cell_size = preview::ui::spread_cell_size(
                                            ui.available_width(),
                                            &state.book.settings,
                                        );
                                        let cell_rect = egui::Rect::from_min_size(
                                            ui.next_widget_position(),
                                            cell_size,
                                        );
                                        if !cell_rect.intersects(
                                            ui.clip_rect().expand(SPREAD_VIRTUALIZE_MARGIN),
                                        ) {
                                            preview::ui::allocate_spread_placeholder(
                                                ui,
                                                &state.book.settings,
                                            );
                                            return;
                                        }
                                        let left_section = section_of(left);
                                        let right_section = section_of(right);
                                        let mut dropped_on_right = false;
                                        let (inner, dropped) = ui.dnd_drop_zone::<PathBuf, _>(
                                            egui::Frame::NONE,
                                            |ui| {
                                                dropped_on_right = ui.input(|input| {
                                                    input.pointer.hover_pos().is_some_and(|position| {
                                                        position.x > ui.max_rect().center().x
                                                    })
                                                });
                                                preview::ui::draw_spread(
                                                    ui,
                                                    state,
                                                    preview_ui,
                                                    &previews,
                                                    spread_index,
                                                    left,
                                                    right,
                                                    &page_sections,
                                                    section_index,
                                                    selected.as_ref(),
                                                    state.swap_hint.as_ref(),
                                                )
                                            },
                                        );
                                        if let Some(click) = inner.inner.clicked {
                                            *selected = Some(click);
                                        }
                                        if let Some((section_id, photo_id, center)) =
                                            inner.inner.crop_center
                                        {
                                            events.push_back(Event::CropCenterSet(
                                                section_id, photo_id, center,
                                            ));
                                        }
                                        if let Some((section_id, photo_id, frame)) =
                                            inner.inner.frame
                                        {
                                            events.push_back(Event::FrameSet(
                                                section_id, photo_id, frame,
                                            ));
                                        }
                                        if inner.inner.swap_clicked {
                                            if let Some(hint) = &state.swap_hint {
                                                events.push_back(Event::PhotosSwap {
                                                    section_id: hint.section_id.clone(),
                                                    first: hint.photo_id.clone(),
                                                    second: hint.partner_id.clone(),
                                                });
                                            }
                                        }
                                        if let Some(path) = dropped {
                                            let target = if dropped_on_right {
                                                right_section.or(left_section)
                                            } else {
                                                left_section.or(right_section)
                                            };
                                            if let Some(section_id) = target {
                                                events.push_back(Event::PhotosAdd(
                                                    section_id,
                                                    vec![(*path).clone()],
                                                ));
                                            }
                                        }
                                    },
                                );
                            }
                        }

                        sections::ui::page_buttons(ui, section, events);
                    });
                    page_start += section_pages;
                }

                sections::ui::add_button(ui, state, events);
            });
        });
    });
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1400.0, 900.0]),
        ..eframe::NativeOptions::default()
    };
    eframe::run_native(
        "fotobuch",
        options,
        Box::new(|_cc| Ok(Box::new(App::default()))),
    )
}
