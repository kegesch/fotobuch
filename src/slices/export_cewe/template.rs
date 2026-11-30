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
        let root = Element::parse(data_mcf.as_slice())?;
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

    /// `bundlesize` eines Seitentyps in 0,1-mm-Einheiten (SPEC-09).
    #[must_use]
    pub fn bundlesize(&self, areatype: &str) -> Option<(f64, f64)> {
        let page = child_elements(&self.root).into_iter().find(|element| {
            element
                .attributes
                .get("areatype")
                .is_some_and(|value| value == areatype)
        })?;
        let size = page.get_child("bundlesize")?;
        let width = size.attributes.get("width")?.parse::<f64>().ok()?;
        let height = size.attributes.get("height")?.parse::<f64>().ok()?;
        Some((width, height))
    }

    /// Halbe Spread-Breite in mm (aus dem Template abgeleitet, nie hartcodiert).
    pub fn spread_half_width_mm(&self) -> Result<f64, TemplateError> {
        let (width, _) = self
            .bundlesize("fullcover")
            .ok_or_else(|| TemplateError::Incomplete("fullcover bundlesize".to_owned()))?;
        Ok(width / 2.0 / 10.0)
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

    /// Erster `normalpage`-Knoten als Prototyp für das Klonen.
    #[must_use]
    pub fn normalpage_prototype(&self) -> Option<&Element> {
        child_elements(&self.root).into_iter().find(|element| {
            element
                .attributes
                .get("areatype")
                .is_some_and(|value| value == "normalpage")
        })
    }
}

/// Alle direkten Kindelemente des Root-Knotens.
#[must_use]
pub fn child_elements(root: &Element) -> Vec<&Element> {
    root.children
        .iter()
        .filter_map(xmltree::XMLNode::as_element)
        .collect()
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
