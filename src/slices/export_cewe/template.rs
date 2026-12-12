//! Liest die dm-Vorlage (`.mcfx`) und bewahrt alle Produktfelder.
//! SPEC-05/09/10: Nie Produktdaten neu berechnen, Cover/Spine unverändert lassen.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OpenFlags};
use thiserror::Error;
use xmltree::Element;

use crate::kernel::model::{EmbeddedTemplate, EmbeddedTemplateFile};

/// Fehler beim Öffnen einer Vorlage.
#[derive(Debug, Error)]
pub enum TemplateError {
    /// Datei oder Zeile fehlt.
    #[error("Template-Zugriff: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// `data.mcf` ist kein gültiges XML.
    #[error("data.mcf Parsefehler: {0}")]
    Xml(#[from] xmltree::ParseError),
    /// XML ist kein UTF-8-Text.
    #[error("Template-Text ist kein UTF-8: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),
    /// Eine kompakt gespeicherte Datei ist kein gültiges Hex.
    #[error("Ungültige Template-Datei {name}: {error}")]
    InvalidHex { name: String, error: String },
    /// Erwarteter Knoten fehlt.
    #[error("Template unvollständig: {0}")]
    Incomplete(String),
}

impl From<TemplateError> for String {
    fn from(error: TemplateError) -> Self {
        error.to_string()
    }
}

/// Eine Datei aus der dm-Vorlage.
#[derive(Debug)]
pub struct TemplateFile {
    pub name: String,
    pub data: Vec<u8>,
    pub modified: i64,
}

/// Eine geladene dm-Vorlage.
///
/// `path` ist nur bei einer externen `.mcfx` gesetzt. Eine eingebettete
/// Vorlage (SPEC-24) lebt vollständig im Projekt-JSON und exportiert ohne
/// die Originaldatei.
#[derive(Debug)]
pub struct Template {
    pub path: Option<PathBuf>,
    pub data_mcf: Vec<u8>,
    pub folderid_xml: Vec<u8>,
    pub root: Element,
    /// Alle Zeilen der Vorlage, die beim Export unverändert übernommen werden.
    /// `data.mcf` wird beim Schreiben durch das erzeugte Buch ersetzt.
    pub files: Vec<TemplateFile>,
}

impl Template {
    /// Öffnet die Vorlage read-only und parst `data.mcf`.
    pub fn load(path: &Path) -> Result<Self, TemplateError> {
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let data_mcf: Vec<u8> = connection.query_row(
            "SELECT Data FROM Files WHERE Filename = 'data.mcf'",
            [],
            |row| row.get(0),
        )?;
        let folderid_xml: Vec<u8> = connection.query_row(
            "SELECT Data FROM Files WHERE Filename = 'folderid.xml'",
            [],
            |row| row.get(0),
        )?;
        let files = load_files(&connection)?;
        // SPEC-13: dm legt hinter das XML ein 4-MiB-Padding aus 0xFB-/0x00-
        // Bytes. Das ist Container-Padding, kein XML-Inhalt.
        let root = Element::parse(xml_payload(&data_mcf))?;
        Ok(Self {
            path: Some(path.to_path_buf()),
            data_mcf,
            folderid_xml,
            root,
            files,
        })
    }

    /// Baut eine Vorlage aus den kompakt im Projekt gespeicherten Daten (SPEC-24).
    pub fn from_embedded(embedded: &EmbeddedTemplate) -> Result<Self, TemplateError> {
        let data_mcf = embedded.data_mcf.as_bytes().to_vec();
        let root = Element::parse(xml_payload(&data_mcf))?;
        let mut files = vec![TemplateFile {
            name: "data.mcf".to_owned(),
            data: data_mcf.clone(),
            modified: 0,
        }];
        for file in &embedded.files {
            if file.name == "data.mcf" {
                continue;
            }
            files.push(TemplateFile {
                name: file.name.clone(),
                data: decode_hex(&file.name, &file.data_hex)?,
                modified: file.modified,
            });
        }
        let folderid_xml = files
            .iter()
            .find(|file| file.name == "folderid.xml")
            .map(|file| file.data.clone())
            .ok_or_else(|| TemplateError::Incomplete("folderid.xml".to_owned()))?;
        Ok(Self {
            path: None,
            data_mcf,
            folderid_xml,
            root,
            files,
        })
    }

    /// Erzeugt die kompakte Projektform (SPEC-24).
    ///
    /// `data.mcf` wird ohne CEWE-Padding gespeichert; die bis zu 4 `MiB` große
    /// Backup-Zeile `data.mcf~` ist laut SPEC-13 optional und wird bewusst
    /// ausgelassen. Alle übrigen Zeilen bleiben erhalten.
    pub fn to_embedded(&self) -> Result<EmbeddedTemplate, TemplateError> {
        let data_mcf = String::from_utf8(xml_payload(&self.data_mcf).to_vec())?;
        let mut files = Vec::new();
        for file in &self.files {
            if file.name == "data.mcf" || file.name == "data.mcf~" {
                continue;
            }
            files.push(EmbeddedTemplateFile {
                name: file.name.clone(),
                modified: file.modified,
                data_hex: encode_hex(&file.data),
            });
        }
        Ok(EmbeddedTemplate { data_mcf, files })
    }

    /// Produktspezifische Felder, die bytegleich übernommen werden müssen (SPEC-05).
    #[must_use]
    pub fn product_fields(&self) -> BTreeMap<String, String> {
        let mut fields = BTreeMap::new();
        for name in [
            "art_id",
            "productname",
            "article_name",
            "folderID",
            "version",
            "imagedir",
        ] {
            if let Some(value) = self.root.attributes.get(name) {
                fields.insert(name.to_owned(), value.clone());
            }
        }
        if let Some(config) = child_elements(&self.root)
            .into_iter()
            .find(|node| node.name == "articleConfig")
        {
            for (name, value) in &config.attributes {
                if name != "normalpages" && name != "totalpages" {
                    fields.insert(format!("articleConfig.{name}"), value.clone());
                }
            }
        }
        fields
    }

    /// `bundlesize` eines Seitentyps in 0,1-mm-Einheiten (SPEC-09/20).
    #[must_use]
    pub fn bundlesize(&self, kind: &str) -> Option<(f64, f64)> {
        let page = child_elements(&self.root)
            .into_iter()
            .find(|element| page_type(element).is_some_and(|value| value == kind))?;
        let size = page.get_child("bundlesize")?;
        let width = size.attributes.get("width")?.parse::<f64>().ok()?;
        let height = size.attributes.get("height")?.parse::<f64>().ok()?;
        Some((width, height))
    }

    /// Halbe innere Spread-Breite in mm (SPEC-21: normalpage, nicht fullcover).
    pub fn spread_half_width_mm(&self) -> Result<f64, TemplateError> {
        let (width, _) = self
            .normalpage_size_mm()
            .ok_or_else(|| TemplateError::Incomplete("normalpage bundlesize".to_owned()))?;
        Ok(width)
    }

    /// Maße eines Einzelblatts in mm aus dem `normalpage`-Bundle (SPEC-21).
    #[must_use]
    pub fn normalpage_size_mm(&self) -> Option<(f64, f64)> {
        let (width, height) = self.bundlesize("normalpage")?;
        Some((width / 2.0 / 10.0, height / 10.0))
    }

    /// Gültige Seitenzahlen laut Template-Katalog (SPEC-10): Baseline + 4er-Schritte.
    #[must_use]
    pub fn catalog_base(&self) -> u16 {
        let normalpages = child_elements(&self.root)
            .into_iter()
            .find(|node| node.name == "articleConfig")
            .and_then(|config| config.attributes.get("normalpages"))
            .and_then(|value| value.parse::<u16>().ok())
            .unwrap_or(26);
        normalpages.clamp(2, 202)
    }

    /// Erster `normalpage`-Knoten als Prototyp für das Klonen (SPEC-20).
    #[must_use]
    pub fn normalpage_prototype(&self) -> Option<&Element> {
        child_elements(&self.root)
            .into_iter()
            .find(|element| page_type(element) == Some("normalpage"))
    }
}

/// Liest alle Zeilen der Vorlage, damit der Export sie unverändert übernehmen kann.
fn load_files(connection: &Connection) -> Result<Vec<TemplateFile>, TemplateError> {
    let mut statement = connection
        .prepare("SELECT Filename, Data, LastModified FROM Files ORDER BY Filename")
        .map_err(TemplateError::from)?;
    let rows = statement
        .query_map([], |row| {
            Ok(TemplateFile {
                name: row.get(0)?,
                data: row.get(1)?,
                modified: row.get(2)?,
            })
        })
        .map_err(TemplateError::from)?;
    let mut files = Vec::new();
    for row in rows {
        files.push(row.map_err(TemplateError::from)?);
    }
    Ok(files)
}

/// Hex-Kodierung ohne zusätzliche Dependency (zwei Zeichen pro Byte).
fn encode_hex(data: &[u8]) -> String {
    data.iter()
        .fold(String::with_capacity(data.len() * 2), |mut output, byte| {
            output.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
            output.push(char::from_digit(u32::from(byte & 0x0F), 16).unwrap_or('0'));
            output
        })
}

/// Hex-Dekodierung einer im Projekt gespeicherten Datei.
fn decode_hex(name: &str, text: &str) -> Result<Vec<u8>, TemplateError> {
    if text.len() % 2 != 0 {
        return Err(TemplateError::InvalidHex {
            name: name.to_owned(),
            error: "ungerade Länge".to_owned(),
        });
    }
    text.as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let high = char::from(pair[0]).to_digit(16);
            let low = char::from(pair[1]).to_digit(16);
            match (high, low) {
                (Some(high), Some(low)) => {
                    let high = u8::try_from(high).unwrap_or(0);
                    let low = u8::try_from(low).unwrap_or(0);
                    Ok((high << 4) | low)
                }
                _ => Err(TemplateError::InvalidHex {
                    name: name.to_owned(),
                    error: "kein Hex-Byte".to_owned(),
                }),
            }
        })
        .collect()
}

/// Entfernt ausschließlich das dokumentierte CEWE-Padding am XML-Ende.
/// Alle anderen Bytes bleiben unverändert, damit defektes XML weiterhin als
/// Parsefehler meldet statt stillschweigend abgeschnitten zu werden.
pub(super) fn xml_payload(data: &[u8]) -> &[u8] {
    let Some(end) = data.iter().rposition(|byte| *byte != 0x00 && *byte != 0xFB) else {
        return &[];
    };
    &data[..=end]
}

/// Alle direkten Kindelemente des Root-Knotens.
#[must_use]
pub fn child_elements(root: &Element) -> Vec<&Element> {
    root.children
        .iter()
        .filter_map(xmltree::XMLNode::as_element)
        .collect()
}

/// Seitentyp laut SPEC-20: dm 8.1.3 nutzt `type`, ältere/synthetische
/// Templates `areatype`. Areas behalten unverändert `areatype="imagearea"`.
#[must_use]
pub fn page_type(page: &Element) -> Option<&str> {
    page.attributes
        .get("type")
        .or_else(|| page.attributes.get("areatype"))
        .map(String::as_str)
}

/// Rundet eine Seitezahl auf den nächsten gültigen Katalogwert (SPEC-10).
#[must_use]
pub fn pad_page_count(requested: u16, base: u16) -> u16 {
    let base = base.max(2);
    if requested <= base {
        return base;
    }
    let steps = u32::from(requested - base).div_ceil(4);
    let padded = u32::from(base) + steps * 4;
    u16::try_from(padded.min(202)).unwrap_or(202)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_uses_four_step_grid() {
        assert_eq!(pad_page_count(3, 26), 26);
        assert_eq!(pad_page_count(26, 26), 26);
        assert_eq!(pad_page_count(27, 26), 30);
        assert_eq!(pad_page_count(30, 26), 30);
        assert_eq!(pad_page_count(31, 26), 34);
        assert_eq!(pad_page_count(300, 26), 202);
    }
}
