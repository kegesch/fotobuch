//! Persistenz des `immich`-Slices: Zugangsdaten und Cache-Verzeichnis.
//!
//! Bewusst **nicht** im `*.foto.json`: der API-Key ist ein Secret und soll
//! weder in teilbaren Projektdateien noch in Undo-Snapshots landen
//! (Nutzerbeschluss 2026-12-07). Die Datei liegt im benutzerspezifischen
//! Konfigurationsverzeichnis und wird im Klartext geschrieben; sie ist daher
//! wie ein Passwort zu behandeln und nicht zu teilen.

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Zugangsdaten einer Immich-Instanz.
///
/// `Debug` zeigt den API-Key absichtlich **nicht** an, damit er nicht in
/// Logs oder Fehlermeldungen landet.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImmichConfig {
    /// Server-Root, z. B. `https://immich.example.com` (ohne `/api`).
    #[serde(default)]
    pub base_url: String,
    /// API-Key mit `album.read`, `asset.read` und `asset.download`.
    #[serde(default)]
    pub api_key: String,
}

impl std::fmt::Debug for ImmichConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImmichConfig")
            .field("base_url", &self.base_url)
            .field("api_key_set", &!self.api_key.is_empty())
            .finish()
    }
}

/// Fehler beim Laden/Speichern der Immich-Konfiguration.
#[derive(Debug, Error)]
pub enum StoreError {
    /// Konfigurationsdatei konnte nicht gelesen/geschrieben werden.
    #[error("Datei-Zugriff fehlgeschlagen: {0}")]
    Io(#[from] std::io::Error),
    /// JSON ist ungültig.
    #[error("Ungültiges Immich-JSON: {0}")]
    Json(#[from] serde_json::Error),
}

fn env_dir(names: &[&str], fallback_suffix: &str) -> Option<PathBuf> {
    for name in names {
        if let Some(value) = std::env::var_os(name) {
            return Some(PathBuf::from(value));
        }
    }
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(fallback_suffix))
}

/// Pfad der Konfigurationsdatei (`%APPDATA%`/`XDG_CONFIG_HOME`/`~/.config`).
#[must_use]
pub fn default_config_path() -> Option<PathBuf> {
    env_dir(&["APPDATA", "XDG_CONFIG_HOME"], ".config")
        .map(|dir| dir.join("fotobuch").join("immich.json"))
}

/// Persistentes Cache-Verzeichnis für heruntergeladene Album-Assets.
///
/// Die Pfade in einem gespeicherten `*.foto.json` zeigen in diesen Cache;
/// er darf daher nicht gelöscht werden, solange Projekte ihn referenzieren.
/// Fällt auf das temporäre Verzeichnis zurück, falls kein Benutzerverzeichnis
/// ermittelbar ist.
#[must_use]
pub fn cache_root() -> PathBuf {
    env_dir(&["LOCALAPPDATA", "XDG_CACHE_HOME"], ".cache")
        .unwrap_or_else(std::env::temp_dir)
        .join("fotobuch")
        .join("immich")
}

/// Liest die Konfiguration; eine fehlende Datei ist kein Fehler.
pub fn load(path: &Path) -> Result<Option<ImmichConfig>, StoreError> {
    match fs::read_to_string(path) {
        Ok(json) => Ok(Some(serde_json::from_str(&json)?)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(StoreError::Io(error)),
    }
}

/// Schreibt die Konfiguration als formatiertes JSON.
pub fn save(path: &Path, config: &ImmichConfig) -> Result<(), StoreError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, serde_json::to_string_pretty(config)?)?;
    Ok(())
}
