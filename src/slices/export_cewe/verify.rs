//! L2-Invarianten für `.mcfx` (docs/VALIDATION.md, SPEC-01…12).
//! Wird von `cargo test --test export_roundtrip` und `mcfx-check` genutzt.

use std::path::Path;

use rusqlite::{Connection, OpenFlags};
use xmltree::Element;

use super::{
    page_mapper::is_jpeg_or_png,
    template::{child_elements, page_type, xml_payload, Template},
};

/// Ergebnis der Verifikation: jede Prüfung mit STATUS und Detail.
#[derive(Debug)]
pub struct VerifyReport {
    pub checks: Vec<(String, bool, String)>,
}

impl VerifyReport {
    /// true, wenn alle Prüfungen bestanden sind.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.checks.iter().all(|(_, ok, _)| *ok)
    }

    /// Fehlerbeschreibungen für die Ausgabe.
    #[must_use]
    pub fn issues(&self) -> Vec<String> {
        self.checks
            .iter()
            .filter(|(_, ok, _)| !ok)
            .map(|(name, _, detail)| format!("{name}: {detail}"))
            .collect()
    }
}

/// Prüft eine exportierte `.mcfx` gegen die Spec und optional gegen die Vorlage.
pub fn verify(export_path: &Path, template_path: Option<&Path>) -> Result<VerifyReport, String> {
    let connection = Connection::open_with_flags(export_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| error.to_string())?;
    let mut checks = Vec::new();

    let integrity: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(|error| error.to_string())?;
    checks.push(("integrity_check".to_owned(), integrity == "ok", integrity));

    let application_id: i64 = connection
        .query_row("PRAGMA application_id", [], |row| row.get(0))
        .map_err(|error| error.to_string())?;
    checks.push((
        "application_id".to_owned(),
        application_id == 0x4345_5745,
        format!("0x{application_id:08X}"),
    ));

    let schema: String = connection
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'Files'",
            [],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    let normalized: String = schema.split_whitespace().collect::<Vec<_>>().join(" ");
    let expected = "CREATE TABLE Files(Filename TEXT PRIMARY KEY, Data BLOB, LastModified INTEGER)";
    checks.push((
        "schema Files".to_owned(),
        normalized == expected,
        normalized,
    ));

    let data_mcf: Vec<u8> = connection
        .query_row(
            "SELECT Data FROM Files WHERE Filename='data.mcf'",
            [],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    let folderid: Option<Vec<u8>> = connection
        .query_row(
            "SELECT Data FROM Files WHERE Filename='folderid.xml'",
            [],
            |row| row.get(0),
        )
        .ok();
    checks.push((
        "folderid.xml".to_owned(),
        folderid.is_some(),
        format!("{} Bytes", folderid.map_or(0, |value| value.len())),
    ));

    // SPEC-13: dm-Vorlagen können hinter dem XML mit 0xFB/0x00 gepaddet sein.
    let root = Element::parse(xml_payload(&data_mcf)).map_err(|error| error.to_string())?;
    checks.push((
        "data.mcf Root".to_owned(),
        root.name == "fotobook",
        root.name.clone(),
    ));

    if let Some(template_path) = template_path {
        let template = Template::load(template_path)?;
        let exported_fields = product_fields(&root);
        let template_fields = template.product_fields();
        let same = exported_fields == template_fields;
        let detail = if same {
            format!("{} Felder hashgleich", exported_fields.len())
        } else {
            format!("export={exported_fields:?} template={template_fields:?}")
        };
        checks.push(("Produktfelder".to_owned(), same, detail));
    }

    let pages: Vec<&Element> = child_elements(&root)
        .into_iter()
        .filter(|element| element.name == "page")
        .collect();
    let normalpages: Vec<&Element> = pages
        .iter()
        .copied()
        .filter(|page| page_type(page) == Some("normalpage"))
        .collect();
    // SPEC-23: Die erste Buchseite liegt im öffnenden emptypage und wird von
    // denselben Geometrie-/BLOB-/Cutout-Checks wie die normalpages geprüft.
    let mut content_pages = normalpages.clone();
    if let Some(opening) = pages
        .iter()
        .copied()
        .find(|page| page_type(page) == Some("emptypage"))
    {
        content_pages.insert(0, opening);
    }

    let mut bundles_ok = true;
    for page in &pages {
        if let Some(size) = page.get_child("bundlesize") {
            for key in ["width", "height"] {
                let value = attribute(size, key)
                    .and_then(|text| text.parse::<f64>().ok())
                    .unwrap_or(f64::NAN);
                if !value.is_finite() || value.fract().abs() > 1e-6 {
                    bundles_ok = false;
                }
            }
        }
    }
    checks.push((
        "bundlesize ganzzahlig".to_owned(),
        bundles_ok,
        format!("{} page-Knoten", pages.len()),
    ));

    let config = child_elements(&root)
        .into_iter()
        .find(|element| element.name == "articleConfig");
    let normal_count = config
        .and_then(|element| attribute(element, "normalpages"))
        .and_then(|text| text.parse::<u16>().ok())
        .unwrap_or(0);
    let total_count = config
        .and_then(|element| attribute(element, "totalpages"))
        .and_then(|text| text.parse::<u16>().ok())
        .unwrap_or(0);
    let base = template_path
        .and_then(|path| Template::load(path).ok())
        .map_or(26, |template| template.catalog_base());
    let catalog_ok =
        normal_count >= base && normal_count <= 202 && (u32::from(normal_count - base)) % 4 == 0;
    checks.push((
        "Seitenzahl/Katalog".to_owned(),
        catalog_ok
            && total_count == normal_count + 5
            && normalpages.len() == usize::from(normal_count),
        format!(
            "normal={normal_count} total={total_count} nodes={}",
            normalpages.len()
        ),
    ));

    let sequence_ok = normalpages.iter().enumerate().all(|(index, page)| {
        attribute(page, "pagenr").as_deref() == Some(&(index + 1).to_string())
    });
    checks.push((
        "pagenr-Sequenz".to_owned(),
        sequence_ok,
        format!("{} normalpages", normalpages.len()),
    ));

    let mut geometry_ok = true;
    let mut refs_ok = true;
    let mut cutout_ok = true;
    let mut z_monotonic = true;
    let mut row_names = Vec::new();
    {
        let mut rows = connection
            .prepare(
                "SELECT Filename FROM Files WHERE Filename NOT IN ('data.mcf', 'folderid.xml')",
            )
            .map_err(|error| error.to_string())?;
        let names = rows
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|error| error.to_string())?;
        for name in names.flatten() {
            row_names.push(name);
        }
    }

    for page in &content_pages {
        let size = page.get_child("bundlesize");
        let spread_w = size
            .and_then(|node| attribute(node, "width"))
            .and_then(|text| text.parse::<f64>().ok())
            .unwrap_or(0.0);
        let spread_h = size
            .and_then(|node| attribute(node, "height"))
            .and_then(|text| text.parse::<f64>().ok())
            .unwrap_or(0.0);
        let mut last_z: Option<usize> = None;
        // SPEC-22: Areas sind direkte Kinder der Seite.
        let areas: Vec<&Element> = child_elements(page)
            .into_iter()
            .filter(|element| element.name == "area")
            .collect();
        for area in areas {
            let position = area.get_child("position");
            let values: Vec<f64> = ["left", "top", "width", "height"]
                .iter()
                .filter_map(|key| {
                    position
                        .and_then(|node| attribute(node, key))
                        .and_then(|text| text.parse::<f64>().ok())
                })
                .collect();
            if values.len() != 4
                || values
                    .iter()
                    .any(|value| !value.is_finite() || *value < 0.0)
                || values[0] + values[2] > spread_w + 1e-6
                || values[1] + values[3] > spread_h + 1e-6
            {
                geometry_ok = false;
            }
            if attribute(position.unwrap_or(area), "rotation").as_deref() != Some("0") {
                geometry_ok = false;
            }
            let z = attribute(position.unwrap_or(area), "zposition")
                .and_then(|text| text.parse::<usize>().ok());
            if let Some(z) = z {
                if last_z.is_some_and(|previous| z <= previous) {
                    z_monotonic = false;
                }
                last_z = Some(z);
            } else {
                z_monotonic = false;
            }

            let image = area.get_child("image");
            let filename = image
                .and_then(|node| attribute(node, "filename"))
                .unwrap_or_default();
            let Some(name) = filename.strip_prefix("safecontainer:/") else {
                refs_ok = false;
                continue;
            };
            if !row_names.iter().any(|row| row == name) {
                refs_ok = false;
                continue;
            }
            let blob: Option<Vec<u8>> = connection
                .query_row(
                    "SELECT Data FROM Files WHERE Filename = ?1",
                    [name],
                    |row| row.get(0),
                )
                .ok();
            if !blob.is_some_and(|bytes| is_jpeg_or_png(&bytes)) {
                refs_ok = false;
            }
            let cutout = image.and_then(|node| node.get_child("cutout"));
            let scale = cutout
                .and_then(|node| attribute(node, "scale"))
                .and_then(|text| text.parse::<f64>().ok())
                .unwrap_or(f64::NAN);
            let cut_left = cutout
                .and_then(|node| attribute(node, "left"))
                .and_then(|text| text.parse::<f64>().ok())
                .unwrap_or(f64::NAN);
            let cut_top = cutout
                .and_then(|node| attribute(node, "top"))
                .and_then(|text| text.parse::<f64>().ok())
                .unwrap_or(f64::NAN);
            // SPEC-11/19: scale ist 0,1 mm/pro Pixel; left/top sind signierte
            // 0,1-mm-Offsets und dürfen negativ sein.
            if !scale.is_finite() || scale <= 0.0 || !cut_left.is_finite() || !cut_top.is_finite() {
                cutout_ok = false;
            }
        }
    }
    checks.push((
        "Koordinaten".to_owned(),
        geometry_ok,
        "≥ 0, innerhalb Spread".to_owned(),
    ));
    checks.push((
        "zposition monoton".to_owned(),
        z_monotonic,
        "pro Carrier".to_owned(),
    ));
    checks.push((
        "safecontainer-BLOBs".to_owned(),
        refs_ok,
        format!("{} referenzierte Zeilen", row_names.len()),
    ));
    checks.push((
        "cutout.scale".to_owned(),
        cutout_ok,
        "> 0, finite, Offsets finite".to_owned(),
    ));

    Ok(VerifyReport { checks })
}

fn attribute(element: &Element, name: &str) -> Option<String> {
    element.attributes.get(name).cloned()
}

fn product_fields(root: &Element) -> std::collections::BTreeMap<String, String> {
    let mut fields = std::collections::BTreeMap::new();
    for name in [
        "art_id",
        "productname",
        "article_name",
        "folderID",
        "version",
        "imagedir",
    ] {
        if let Some(value) = attribute(root, name) {
            fields.insert(name.to_owned(), value);
        }
    }
    if let Some(config) = child_elements(root)
        .into_iter()
        .find(|element| element.name == "articleConfig")
    {
        for (name, value) in &config.attributes {
            if name != "normalpages" && name != "totalpages" {
                fields.insert(format!("articleConfig.{name}"), value.clone());
            }
        }
    }
    fields
}
