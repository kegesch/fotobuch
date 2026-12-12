//! Bildet N **Einzelblätter** auf CEWE-Seitenknoten ab (SPEC-06/07/08).
//!
//! ⚠️ Hier — und **nur hier** — passiert die Umrechnung mm → 0,1-mm-CEWE-Einheiten
//! (`× 10`, SPEC-11). Domänen-Code rechnet ausschließlich in mm (AGENTS.md §4).

use std::{collections::HashMap, path::Path};

use crate::kernel::{
    layout::{positioned_crop_uv, spread_indices, LayoutPlan},
    model::{Book, Photo},
};

use super::template::{pad_page_count, Template};

/// Ein Bild-Area in CEWE-Koordinaten (0,1 mm).
#[derive(Debug)]
pub struct MappedArea {
    pub name: String,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub zposition: usize,
    /// Sichtbares Teilrechteck des Quellbilds in Pixeln (SPEC-11/SPEC-19).
    pub cutout_left: u32,
    pub cutout_top: u32,
    pub cutout_width: u32,
    pub cutout_height: u32,
    pub scale: f64,
}

/// Ein `normalpage`-Datensatz. `pagenr` ist 1-basiert.
#[derive(Debug)]
pub struct MappedPage {
    pub pagenr: u16,
    pub areas: Vec<MappedArea>,
}

/// Gesamtes Mapping inklusive BLOB-Zeilen und Katalog-Seitenzahlen.
#[derive(Debug)]
pub struct MappedBook {
    pub pages: Vec<MappedPage>,
    pub images: Vec<(String, Vec<u8>)>,
    pub normalpages: u16,
    pub totalpages: u16,
    pub spread_width_units: f64,
}

/// Führt das Mapping aus.
pub fn map(book: &Book, plan: &LayoutPlan, template: &Template) -> Result<MappedBook, String> {
    let spread_width_units = template.spread_half_width_mm()? * 10.0 * 2.0;
    let normalpages = pad_page_count(
        u16::try_from(plan.pages.len()).unwrap_or(u16::MAX),
        template.catalog_base(),
    );
    let totalpages = normalpages + 5; // SPEC-10

    let mut pages: Vec<MappedPage> = (1..=normalpages)
        .map(|pagenr| MappedPage {
            pagenr,
            areas: Vec::new(),
        })
        .collect();
    let mut images: Vec<(String, Vec<u8>)> = Vec::new();
    let mut next_z: HashMap<u16, usize> = HashMap::new();
    let photo_count = u16::try_from(plan.pages.len()).unwrap_or(u16::MAX);

    for (index, page) in plan.pages.iter().enumerate() {
        let our_page = u16::try_from(index + 1).unwrap_or(u16::MAX);
        // SPEC-08/23: Seite 1 = rechte Hälfte (wird beim Schreiben in den
        // öffnenden emptypage verschoben); gerade Seiten = linke Hälfte;
        // ungerade Folgeseiten liegen auf dem vorangehenden Carrier; die letzte
        // Seite ist eine einzelne linke Seite.
        let (carrier, x_offset_units) = if our_page == 1 {
            (1_u16, spread_width_units / 2.0)
        } else if our_page % 2 == 0 || our_page == photo_count {
            (our_page, 0.0)
        } else {
            (our_page - 1, spread_width_units / 2.0)
        };
        let Some(target) = pages.get_mut(usize::from(carrier) - 1) else {
            return Err(format!("Carrier {carrier} außerhalb des Katalogs"));
        };

        for area in &page.areas {
            let photo = find_photo(book, &area.photo_id)?;
            let (name, bytes) = image_blob(photo)?;
            let z = next_z.entry(carrier).or_insert(0);
            let (px_w, px_h) = display_pixels(photo);

            let left = (area.rect_mm.x * 10.0) + x_offset_units;
            let top = area.rect_mm.y * 10.0;
            let width = area.rect_mm.w * 10.0;
            let height = area.rect_mm.h * 10.0;
            if !left.is_finite()
                || !top.is_finite()
                || width <= 0.0
                || height <= 0.0
                || left < 0.0
                || top < 0.0
                || left + width > spread_width_units + 1e-6
            {
                return Err(format!(
                    "Ungültige Koordinaten für {}: {left}/{top} {width}×{height}",
                    area.photo_id
                ));
            }
            // SPEC-11 / SPEC-19: `<cutout left top scale>` beschreibt den
            // sichtbaren Teilbereich; `scale` = 0,1 mm pro Quellpixel. Die
            // internen Pixelmaße werden beim Schreiben in signierte Offsets
            // umgerechnet. Nicht-destruktiver Crop-Viewport: die BLOB-Zeile
            // behält das volle Bild (docs/MCFX_SPEC.md).
            // SPEC-19: Nur die Lage des Viewports folgt dem gewählten
            // Bildmittelpunkt; seine Größe bleibt AR-bestimmt.
            let uv = positioned_crop_uv(area.rect_mm, photo.aspect_ratio(), photo.crop_center);
            let cutout_left = crop_pixels(uv.x, px_w);
            let cutout_top = crop_pixels(uv.y, px_h);
            let cutout_width = crop_pixels(uv.w, px_w)
                .min(px_w.saturating_sub(cutout_left))
                .max(1);
            let cutout_height = crop_pixels(uv.h, px_h)
                .min(px_h.saturating_sub(cutout_top))
                .max(1);
            let scale = width / f64::from(cutout_width);
            if !scale.is_finite() || scale <= 0.0 {
                return Err(format!("Ungültiger cutout.scale für {}", area.photo_id));
            }

            target.areas.push(MappedArea {
                name: name.clone(),
                left,
                top,
                width,
                height,
                zposition: *z,
                cutout_left,
                cutout_top,
                cutout_width,
                cutout_height,
                scale,
            });
            *z += 1;
            images.push((name, bytes));
        }
    }

    // M4: Streifen über die Falz. Alle Areas einer Doppelseite liegen auf dem
    // geraden Carrier (SPEC-08); der Streifen nutzt Spread-Koordinaten
    // (0 … 2W, Falz bei W) ohne x-Offset und geht damit über die Falz.
    // Dieselbe nicht-destruktive `<cutout>`-Logik (SPEC-11/19) wie oben;
    // die BLOB-Zeile behält das vollständige Bild.
    let spreads = spread_indices(plan.pages.len());
    for span in &plan.spans {
        let Some((spread_left, _spread_right)) = spreads.get(span.spread_index).copied() else {
            continue;
        };
        // Seite 1 ist eine einzelne rechte Seite ohne linke Hälfte → kein Streifen.
        let Some(left_page) = spread_left else {
            continue;
        };
        let carrier = u16::try_from(left_page + 1).unwrap_or(u16::MAX);
        let Some(target) = pages.get_mut(usize::from(carrier) - 1) else {
            return Err(format!("Streifen-Carrier {carrier} außerhalb des Katalogs"));
        };

        let photo = find_photo(book, &span.photo_id)?;
        let (name, bytes) = image_blob(photo)?;
        let z = next_z.entry(carrier).or_insert(0);
        let (px_w, px_h) = display_pixels(photo);
        let rect = span.rect_mm;
        let area_left = rect.x * 10.0;
        let top = rect.y * 10.0;
        let width = rect.w * 10.0;
        let height = rect.h * 10.0;
        if !area_left.is_finite()
            || !top.is_finite()
            || width <= 0.0
            || height <= 0.0
            || area_left < 0.0
            || top < 0.0
            || area_left + width > spread_width_units + 1e-6
        {
            return Err(format!(
                "Ungültige Streifen-Koordinaten für {}: {area_left}/{top} {width}×{height}",
                span.photo_id
            ));
        }
        let uv = positioned_crop_uv(rect, photo.aspect_ratio(), photo.crop_center);
        let cutout_left = crop_pixels(uv.x, px_w);
        let cutout_top = crop_pixels(uv.y, px_h);
        let cutout_width = crop_pixels(uv.w, px_w)
            .min(px_w.saturating_sub(cutout_left))
            .max(1);
        let cutout_height = crop_pixels(uv.h, px_h)
            .min(px_h.saturating_sub(cutout_top))
            .max(1);
        let scale = width / f64::from(cutout_width);
        if !scale.is_finite() || scale <= 0.0 {
            return Err(format!(
                "Ungültiger Streifen-cutout.scale für {}",
                span.photo_id
            ));
        }

        target.areas.push(MappedArea {
            name: name.clone(),
            left: area_left,
            top,
            width,
            height,
            zposition: *z,
            cutout_left,
            cutout_top,
            cutout_width,
            cutout_height,
            scale,
        });
        *z += 1;
        images.push((name, bytes));
    }

    Ok(MappedBook {
        pages,
        images,
        normalpages,
        totalpages,
        spread_width_units,
    })
}

fn find_photo<'a>(book: &'a Book, id: &crate::kernel::model::PhotoId) -> Result<&'a Photo, String> {
    book.sections
        .iter()
        .flat_map(|section| &section.photos)
        .find(|photo| &photo.id == id)
        .ok_or_else(|| format!("Foto {id} fehlt im Buch"))
}

/// Pixelmaße nach EXIF-Rotation (Rotation 90/270 tauscht Breite/Höhe).
const fn display_pixels(photo: &Photo) -> (u32, u32) {
    if matches!(photo.exif_rot, 90 | 270) {
        (photo.px.1, photo.px.0)
    } else {
        photo.px
    }
}

/// Bruch (0..1) einer Quellpixelgröße auf ganze Pixel runden und auf das Bild
/// klemmen (SPEC-11: Cutout-Koordinaten sind ganzzahlige Pixel).
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn crop_pixels(fraction: f64, full: u32) -> u32 {
    let value = (fraction * f64::from(full)).round().max(0.0);
    value.min(f64::from(full)) as u32
}

/// Dateiname und Bytes für die `safecontainer:/…`-Zeile.
fn image_blob(photo: &Photo) -> Result<(String, Vec<u8>), String> {
    let extension = photo
        .path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("jpg")
        .to_ascii_lowercase();
    let safe_name: String = photo
        .id
        .as_str()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let bytes = std::fs::read(&photo.path).map_err(|error| error.to_string())?;
    let (name, blob) = match extension.as_str() {
        "jpg" | "jpeg" => (format!("img-{safe_name}.jpg"), bytes),
        "png" => (format!("img-{safe_name}.png"), bytes),
        _ => {
            // Fremdformat: verlustfrei nach PNG re-kodieren (kein Cropping/Scaling).
            let image = image::open(&photo.path).map_err(|error| error.to_string())?;
            let mut buffer = Vec::new();
            image
                .write_to(
                    &mut std::io::Cursor::new(&mut buffer),
                    image::ImageFormat::Png,
                )
                .map_err(|error| error.to_string())?;
            (format!("img-{safe_name}.png"), buffer)
        }
    };
    Ok((name, blob))
}

/// Prüft, ob die Datei ein gültiges JPEG oder PNG ist (L2, SPEC-12).
#[must_use]
pub fn is_jpeg_or_png(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A])
}

/// Pfad-Helfer für Tests (kein Slice-Import).
#[must_use]
pub fn path_exists(path: &Path) -> bool {
    path.exists()
}
