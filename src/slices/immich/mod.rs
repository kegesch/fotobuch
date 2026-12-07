//! Slice `immich`: ein Album aus einer Immich-Instanz als **zusätzliche**
//! Bildquelle öffnen (Nutzerbeschluss 2026-12-07).
//!
//! Der Slice besitzt UI, Logik, HTTP-Client, Persistenz und Tests selbst
//! (AGENTS.md §3). Er importiert **keinen** anderen Slice: die heruntergeladenen
//! Assets landen in einem lokalen Cache-Verzeichnis; die Composition Root
//! (`main.rs`) übergibt dieses Verzeichnis an `photos::use_case::open_folder`.
//! Damit bleiben `kernel::model::Photo`, das `*.foto.json`-Format, EXIF,
//! Thumbnails, Drag & Drop und der `.mcfx`-BLOB-Export unverändert — die
//! vollständigen Bildbytes liegen weiterhin als Datei vor (AGENTS.md §2).
//!
//! Es werden **nur** REST-Aufrufe gegen die dokumentierte Immich-API gemacht;
//! Immich selbst ist AGPL-3.0 und wird weder als Dependency noch als Code
//! übernommen (AGENTS.md §2/§8).

pub mod client;
pub mod store;
pub mod ui;
pub mod use_case;

#[cfg(test)]
mod tests;
