//! Preserve-and-Replace im `data.mcf`-DOM.
//!
//! `normalpage`-Knoten, der öffnende `emptypage` und `articleConfig` werden
//! ersetzt; Cover, Spine, Bundlesize und alle anderen Knoten bleiben unangetastet
//! (SPEC-05/06/09/23).

use xmltree::{Element, XMLNode};

use super::{
    page_mapper::{MappedArea, MappedBook},
    template::page_type,
};

/// Ersetzt die `normalpage`-Knoten im DOM durch das gemappte Buch.
pub fn apply(root: &mut Element, mapped: &MappedBook, prototype: &Element) -> Result<(), String> {
    update_article_config(root, mapped)?;

    let insert_at = root
        .children
        .iter()
        .position(|node| {
            node.as_element().is_some_and(|element| {
                element.name == "page" && page_type(element) == Some("normalpage")
            })
        })
        .ok_or_else(|| "Template hat keinen normalpage-Prototypen".to_owned())?;

    // SPEC-23: Die erste Buchseite gehört in den öffnenden emptypage pagenr=0.
    // Der erste normalpage bleibt leer; sonst verliert der unabhängige Reader
    // die ersten beiden Fotos einer ungeraden Seitenzahl.
    let opening_at = root
        .children
        .iter()
        .position(|node| {
            node.as_element().is_some_and(|element| {
                element.name == "page" && page_type(element) == Some("emptypage")
            })
        })
        .ok_or_else(|| "Template hat keinen öffnenden emptypage".to_owned())?;
    if let Some(first) = mapped.pages.first() {
        if let Some(opening) = root.children[opening_at].as_mut_element() {
            opening.children.retain(|node| {
                node.as_element()
                    .is_none_or(|element| element.name != "area")
            });
            for area in &first.areas {
                opening.children.push(XMLNode::Element(build_area(area)));
            }
        }
    }

    root.children.retain(|node| {
        !node.as_element().is_some_and(|element| {
            element.name == "page" && page_type(element) == Some("normalpage")
        })
    });

    let generated: Vec<XMLNode> = mapped
        .pages
        .iter()
        .map(|page| {
            let areas: &[MappedArea] = if page.pagenr == 1 { &[] } else { &page.areas };
            XMLNode::Element(build_page(prototype, page, areas))
        })
        .collect();
    for (offset, node) in generated.into_iter().enumerate() {
        root.children.insert(insert_at + offset, node);
    }
    Ok(())
}

fn update_article_config(root: &mut Element, mapped: &MappedBook) -> Result<(), String> {
    let config = root
        .children
        .iter_mut()
        .filter_map(XMLNode::as_mut_element)
        .find(|element| element.name == "articleConfig")
        .ok_or_else(|| "articleConfig fehlt".to_owned())?;
    config
        .attributes
        .insert("normalpages".to_owned(), mapped.normalpages.to_string());
    config
        .attributes
        .insert("totalpages".to_owned(), mapped.totalpages.to_string());
    Ok(())
}

fn build_page(
    prototype: &Element,
    page: &super::page_mapper::MappedPage,
    areas: &[MappedArea],
) -> Element {
    let mut result = prototype.clone();
    result
        .attributes
        .insert("pagenr".to_owned(), page.pagenr.to_string());
    // SPEC-22: Areas sind direkte Kinder von <page>; ein <content>-Wrapper
    // existiert im dm-Format nicht. Cover/Spine bleiben unberührt.
    result.children.retain(|node| {
        node.as_element()
            .is_none_or(|element| element.name != "area")
    });
    for area in areas {
        result.children.push(XMLNode::Element(build_area(area)));
    }
    result
}

fn build_area(area: &MappedArea) -> Element {
    let mut element = Element::new("area");
    element
        .attributes
        .insert("areatype".to_owned(), "imagearea".to_owned());
    element
        .attributes
        .insert("id".to_owned(), format!("area-{}", area.name));

    let mut position = Element::new("position");
    insert_number(&mut position, "left", area.left);
    insert_number(&mut position, "top", area.top);
    insert_number(&mut position, "width", area.width);
    insert_number(&mut position, "height", area.height);
    // SPEC-11: keine Rotation.
    position
        .attributes
        .insert("rotation".to_owned(), "0".to_owned());
    position
        .attributes
        .insert("zposition".to_owned(), area.zposition.to_string());
    element.children.push(XMLNode::Element(position));

    let mut image = Element::new("image");
    // SPEC-12: safecontainer:/<Row-Name> zeigt auf die BLOB-Zeile.
    image.attributes.insert(
        "filename".to_owned(),
        format!("safecontainer:/{}", area.name),
    );
    let mut cutout = Element::new("cutout");
    // SPEC-11 / SPEC-19: Teilrechteck des Quellbilds in Pixeln. Nicht-
    // destruktiver Crop-Viewport — die BLOB-Zeile behält das volle Bild,
    // in dm bleibt der Ausschnitt verschiebbar.
    // SPEC-19: left/top sind signierte 0,1-mm-Offsets, keine Pixelkoordinaten.
    // Der Reader startet bei int(0.5 - offset/scale) im Quellbild.
    insert_number(
        &mut cutout,
        "left",
        -f64::from(area.cutout_left) * area.scale,
    );
    insert_number(&mut cutout, "top", -f64::from(area.cutout_top) * area.scale);
    insert_number(&mut cutout, "scale", area.scale);
    image.children.push(XMLNode::Element(cutout));
    element.children.push(XMLNode::Element(image));
    element
}

fn insert_number(element: &mut Element, name: &str, value: f64) {
    element
        .attributes
        .insert(name.to_owned(), format!("{value:.6}"));
}

/// Serialisiert das DOM zurück in `data.mcf`.
///
/// Deterministisch: `xmltree` nutzt intern eine `HashMap` für Attribute, deren
/// Iterationsreihenfolge pro Prozess zufällig ist. Für Golden-/Snapshot-Tests
/// sortieren wir Attribute beim Schreiben explizit (L2, Snapshot-Anforderung).
pub fn serialize(root: &Element) -> Result<Vec<u8>, String> {
    let mut output = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    write_element(root, 0, &mut output);
    Ok(output.into_bytes())
}

fn write_element(element: &Element, depth: usize, output: &mut String) {
    let indent = "  ".repeat(depth);
    output.push_str(&indent);
    output.push('<');
    output.push_str(&element.name);
    let mut attributes: Vec<(&String, &String)> = element.attributes.iter().collect();
    attributes.sort_by(|left, right| left.0.cmp(right.0));
    for (name, value) in attributes {
        output.push(' ');
        output.push_str(name);
        output.push_str("=\"");
        output.push_str(&escape_xml(value));
        output.push('"');
    }
    if element.children.is_empty() {
        output.push_str(" />\n");
        return;
    }
    output.push_str(">\n");
    for node in &element.children {
        match node {
            XMLNode::Element(child) => write_element(child, depth + 1, output),
            XMLNode::Text(text) => {
                if !text.trim().is_empty() {
                    output.push_str(&"  ".repeat(depth + 1));
                    output.push_str(&escape_xml(text));
                    output.push('\n');
                }
            }
            XMLNode::Comment(text) => {
                output.push_str(&"  ".repeat(depth + 1));
                output.push_str("<!--");
                output.push_str(text);
                output.push_str("-->\n");
            }
            XMLNode::CData(text) => {
                output.push_str(&"  ".repeat(depth + 1));
                output.push_str("<![CDATA[");
                output.push_str(text);
                output.push_str("]]>\n");
            }
            XMLNode::ProcessingInstruction(name, data) => {
                output.push_str(&"  ".repeat(depth + 1));
                output.push_str("<?");
                output.push_str(name);
                output.push(' ');
                output.push_str(data.as_deref().unwrap_or_default());
                output.push_str("?>\n");
            }
        }
    }
    output.push_str(&indent);
    output.push_str("</");
    output.push_str(&element.name);
    output.push_str(">\n");
}

fn escape_xml(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_format_is_plain_decimal() {
        let mut element = Element::new("position");
        insert_number(&mut element, "left", 1234.5);
        assert_eq!(
            element.attributes.get("left").map(String::as_str),
            Some("1234.500000")
        );
    }
}
