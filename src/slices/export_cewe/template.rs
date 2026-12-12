//! Liest die dm-Vorlage (`.mcfx`) und bewahrt alle Produktfelder.
//! SPEC-05/09/10: Nie Produktdaten neu berechnen, Cover/Spine unverändert lassen.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OpenFlags};
use thiserror::Error;
use xmltree::Element;

/// Fehler beim Öffnen einer Vorlage.
#[derive(Debug, Error)]
pub enum TemplateError {
    /// Datei oder Zeile fehlt.
    #[error("Template-Zugriff: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// `data.mcf` ist kein gültiges XML.
    #[error("data.mcf Parsefehler: {0}")]
    Xml(#[from] xmltree::ParseError),
    /// Erwarteter Knoten fehlt.
    #[error("Template unvollständig: {0}")]
    Incomplete(String),
}

impl From<TemplateError> for String {
    fn from(error: TemplateError) -> Self {
        error.to_string()
    }
}

/// Eine geladene dm-Vorlage.
#[derive(Debug)]
pub struct Template {
    pub path: PathBuf,
    pub data_mcf: Vec<u8>,
    pub folderid_xml: Vec<u8>,
    pub root: Element,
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
        // SPEC-13: dm legt hinter das XML ein 4-MiB-Padding aus 0xFB-/0x00-
        // Bytes. Das ist Container-Padding, kein XML-Inhalt.
        let root = Element::parse(xml_payload(&data_mcf))?;
        Ok(Self {
            path: path.to_path_buf(),
            data_mcf,
            folderid_xml,
            root,
        })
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
