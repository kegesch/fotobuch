//! Synthetisches Template für L2-Tests und die L3-Kalibrierungsprobe.
//!
//! **Kein echtes dm-Template** — es imitiert nur die in `docs/MCFX_SPEC.md`
//! dokumentierte Struktur (SPEC-01/02/03/05/06/09/10/11). Das echte Template
//! bleibt eine lokale Nutzerdatei und wird nie eingecheckt (AGENTS.md §5).

use std::{io::Cursor, path::Path};

use rusqlite::Connection;
use xmltree::{Element, EmitterConfig, XMLNode};

use super::template::pad_page_count;

/// Erzeugt eine minimale, strukturgültige `.mcfx`-Vorlage.
pub fn create_template(path: &Path, requested_pages: u16) -> Result<(), String> {
    if path.exists() {
        std::fs::remove_file(path).map_err(|error| error.to_string())?;
    }
    let pages = pad_page_count(requested_pages, 26);
    let xml = build_data_mcf(pages);
    let mut buffer = Vec::new();
    xml.write_with_config(&mut buffer, EmitterConfig::new().perform_indent(true))
        .map_err(|error| format!("XML schreiben: {error}"))?;

    let connection = Connection::open(path).map_err(|error| error.to_string())?;
    connection
        .execute_batch(
            "CREATE TABLE Files(Filename TEXT PRIMARY KEY, Data BLOB, LastModified INTEGER);",
        )
        .map_err(|error| error.to_string())?;
    insert_row(&connection, "data.mcf", &buffer)?;
    let folder = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><folder folderID=\"{}\"/>",
        "11111111-2222-3333-4444-555555555555"
    );
    insert_row(&connection, "folderid.xml", folder.as_bytes())?;
    // SPEC-02: application_id = "CEWE".
    connection
        .pragma_update(None, "application_id", 0x4345_5745_i64)
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn insert_row(connection: &Connection, name: &str, data: &[u8]) -> Result<(), String> {
    connection
        .execute(
            "INSERT INTO Files(Filename, Data, LastModified) VALUES (?1, ?2, 0)",
            rusqlite::params![name, data],
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Baut das `data.mcf` der synthetischen Vorlage.
#[must_use]
pub fn build_data_mcf(pages: u16) -> Element {
    let mut root = Element::new("fotobook");
    root.attributes
        .insert("art_id".to_owned(), "123456".to_owned());
    root.attributes
        .insert("productname".to_owned(), "dm Fotobuch Matt".to_owned());
    root.attributes
        .insert("article_name".to_owned(), "dm%20Fotobuch%20Matt".to_owned());
    root.attributes.insert(
        "folderID".to_owned(),
        "11111111-2222-3333-4444-555555555555".to_owned(),
    );
    root.attributes.insert("version".to_owned(), "1".to_owned());
    root.attributes
        .insert("imagedir".to_owned(), "images".to_owned());

    let mut config = Element::new("articleConfig");
    config
        .attributes
        .insert("normalpages".to_owned(), pages.to_string());
    config
        .attributes
        .insert("totalpages".to_owned(), (pages + 5).to_string());
    config
        .attributes
        .insert("productCode".to_owned(), "dm-matt".to_owned());
    root.children.push(XMLNode::Element(config));

    root.children
        .push(XMLNode::Element(cover_element("fullcover")));
    root.children.push(XMLNode::Element(cover_element("spine")));
    root.children
        .push(XMLNode::Element(cover_element("fullcover")));
    root.children.push(XMLNode::Element(empty_page(0)));

    for pagenr in 1..=pages {
        root.children.push(XMLNode::Element(normal_page(pagenr)));
    }
    root.children.push(XMLNode::Element(empty_page(pages + 1)));
    root
}

fn bundlesize() -> Element {
    let mut size = Element::new("bundlesize");
    size.attributes
        .insert("width".to_owned(), "4200".to_owned());
    size.attributes
        .insert("height".to_owned(), "2900".to_owned());
    size
}

fn cover_element(areatype: &str) -> Element {
    let mut page = Element::new("page");
    page.attributes
        .insert("areatype".to_owned(), areatype.to_owned());
    page.attributes.insert("pagenr".to_owned(), "0".to_owned());
    page.attributes
        .insert("id".to_owned(), format!("cover-{areatype}"));
    page.children.push(XMLNode::Element(bundlesize()));
    page
}

fn empty_page(pagenr: u16) -> Element {
    let mut page = Element::new("page");
    page.attributes
        .insert("areatype".to_owned(), "emptypage".to_owned());
    page.attributes
        .insert("pagenr".to_owned(), pagenr.to_string());
    page.attributes
        .insert("id".to_owned(), format!("empty-{pagenr}"));
    page.children.push(XMLNode::Element(bundlesize()));
    page
}

fn normal_page(pagenr: u16) -> Element {
    let mut page = Element::new("page");
    page.attributes
        .insert("areatype".to_owned(), "normalpage".to_owned());
    page.attributes
        .insert("pagenr".to_owned(), pagenr.to_string());
    page.attributes
        .insert("id".to_owned(), format!("normal-{pagenr}"));

    let mut background = Element::new("backgroundcolor");
    background
        .attributes
        .insert("value".to_owned(), "#FFFFFF".to_owned());
    page.children.push(XMLNode::Element(background));
    page.children.push(XMLNode::Element(bundlesize()));

    let mut content = Element::new("content");
    let mut area = Element::new("area");
    area.attributes
        .insert("areatype".to_owned(), "imagearea".to_owned());
    area.attributes
        .insert("id".to_owned(), "prototype".to_owned());
    content.children.push(XMLNode::Element(area));
    page.children.push(XMLNode::Element(content));
    page
}

/// Liest das generierte XML zurück (für Tests).
#[must_use]
pub fn parse_generated(data: &[u8]) -> Option<Element> {
    Element::parse(Cursor::new(data)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_template_is_parseable() {
        let root = build_data_mcf(26);
        let mut buffer = Vec::new();
        root.write_with_config(&mut buffer, EmitterConfig::new().perform_indent(true))
            .expect("XML serialisierbar");
        let parsed = parse_generated(&buffer).expect("XML parsebar");
        assert_eq!(parsed.name, "fotobook");
        assert_eq!(parsed.children.len(), 32); // config + 3 cover + 1 empty + 26 normal + 1 empty
    }
}
