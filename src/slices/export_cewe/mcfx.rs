//! Schreibt die `.mcfx`-SQLite-Datei: Schema, BLOBs, `application_id`.
//! SPEC-01/02/03/04: eine Tabelle `Files`, alles andere bleibt aus der Vorlage.

use std::path::Path;

use rusqlite::Connection;

use super::{page_mapper::MappedBook, template::Template};

/// Schreibt das Exportbuch. Die Vorlage wird nie überschrieben.
pub fn write(
    path: &Path,
    template: &Template,
    data_mcf: &[u8],
    mapped: &MappedBook,
) -> Result<(), String> {
    if template.path.as_deref() == Some(path) {
        return Err("Ziel darf nicht die Vorlage sein".to_owned());
    }
    if path.exists() {
        std::fs::remove_file(path).map_err(|error| error.to_string())?;
    }
    let target = Connection::open(path).map_err(|error| error.to_string())?;
    target
        .execute_batch(
            "BEGIN;
             CREATE TABLE Files(Filename TEXT PRIMARY KEY, Data BLOB, LastModified INTEGER);",
        )
        .map_err(|error| error.to_string())?;

    for file in &template.files {
        let payload: &[u8] = if file.name == "data.mcf" {
            data_mcf
        } else {
            &file.data
        };
        insert(&target, &file.name, payload, file.modified)?;
    }

    for (name, bytes) in &mapped.images {
        insert(&target, name, bytes, 0)?;
    }

    // SPEC-02: PRAGMA application_id = ASCII "CEWE".
    target
        .pragma_update(None, "application_id", 0x4345_5745_i64)
        .map_err(|error| error.to_string())?;
    target
        .execute_batch("COMMIT;")
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn insert(connection: &Connection, name: &str, data: &[u8], modified: i64) -> Result<(), String> {
    connection
        .execute(
            "INSERT OR REPLACE INTO Files(Filename, Data, LastModified) VALUES (?1, ?2, ?3)",
            rusqlite::params![name, data, modified],
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}
