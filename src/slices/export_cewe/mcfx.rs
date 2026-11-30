//! Schreibt die `.mcfx`-SQLite-Datei: Schema, BLOBs, `application_id`.
//! SPEC-01/02/03/04: eine Tabelle `Files`, alles andere bleibt aus der Vorlage.

use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use super::{page_mapper::MappedBook, template::Template};

/// Schreibt das Exportbuch. Die Vorlage wird nie überschrieben.
pub fn write(
    path: &Path,
    template: &Template,
    data_mcf: &[u8],
    mapped: &MappedBook,
) -> Result<(), String> {
    if path == template.path {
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

    let source = Connection::open_with_flags(&template.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| error.to_string())?;
    let mut statement = source
        .prepare("SELECT Filename, Data, LastModified FROM Files")
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Vec<u8>>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|error| error.to_string())?;
    for row in rows {
        let (name, data, modified) = row.map_err(|error| error.to_string())?;
        let payload: &[u8] = if name == "data.mcf" { data_mcf } else { &data };
        insert(&target, &name, payload, modified)?;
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
