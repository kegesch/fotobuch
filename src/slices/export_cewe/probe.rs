//! M3a: erzeugt das Kalibrierungsbuch `validation/probe/kalibrierung.mcfx`
//! zusammen mit `validation/probe_expected.toml`.
//!
//! ⚠️ Es wird ein **synthetisches** Template verwendet (`fixture.rs`), weil echte
//! dm-Templates lokale Nutzerdateien sind. Für die echte L3-Probe muss der Mensch
//! dieselbe Prozedur mit seiner dm-Vorlage wiederholen und `probe_result.toml`
//! füllen. Ein Agent öffnet die dm-App **nie** selbst (AGENTS.md §7).

use std::{
    fmt::Write as _,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};

use image::{ImageFormat, Rgba, RgbaImage};

use crate::kernel::{
    layout::LayoutPlan,
    model::{Book, CropCenter, Photo, PhotoId, PhotoSize, Section, SectionId, Settings},
};

use super::{fixture, use_case};

/// 5×7-Bitmap-Ziffern für die sichtbaren Seitennummern der Probe.
const DIGITS: [[u8; 7]; 10] = [
    [
        0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
    ], // 0
    [
        0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
    ], // 1
    [
        0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
    ], // 2
    [
        0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
    ], // 3
    [
        0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
    ], // 4
    [
        0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
    ], // 5
    [
        0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
    ], // 6
    [
        0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
    ], // 7
    [
        0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
    ], // 8
    [
        0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
    ], // 9
];

/// Erzeugt alle L3-Artefakte und gibt die Pfade zurück.
pub fn run(root: &Path) -> Result<Vec<PathBuf>, String> {
    let probe_dir = root.join("validation/probe");
    fs::create_dir_all(&probe_dir).map_err(|error| error.to_string())?;

    let template_path = probe_dir.join("template.mcfx");
    fixture::create_template(&template_path, 6)?;

    let mut book = Book::new();
    book.settings = Settings::default();
    book.template = Some(template_path.clone());
    let mut photos = Vec::new();
    for number in 1..=6_u16 {
        let path = probe_dir.join(format!("nr{number}.png"));
        fs::write(&path, number_png(number)?).map_err(|error| error.to_string())?;
        photos.push(Photo {
            id: PhotoId::from_literal(&format!("probe{number}")),
            path,
            px: (256, 256),
            exif_rot: 0,
            size: PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        });
    }
    book.sections.push(Section {
        id: SectionId::from_literal("probe"),
        name: "Kalibrierung".to_owned(),
        pages: 6,
        photos,
    });

    let plan = crate::slices::layout::use_case::solve_now(&book);
    let destination = probe_dir.join("kalibrierung.mcfx");
    use_case::export(&book, &plan, &template_path, &destination)?;

    let expected_path = root.join("validation/probe_expected.toml");
    fs::write(&expected_path, expected_toml(&plan)).map_err(|error| error.to_string())?;

    Ok(vec![destination, expected_path])
}

/// PNG mit einer großen Zahl und schwarzen Randmarkern.
fn number_png(number: u16) -> Result<Vec<u8>, String> {
    let mut image = RgbaImage::from_pixel(256, 256, Rgba([255, 255, 255, 255]));
    // Randmarker: oben_links und unten_rechts schwarz.
    for x in 0..12 {
        for y in 0..12 {
            image.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            image.put_pixel(255 - x, 255 - y, Rgba([0, 0, 0, 255]));
        }
    }
    let digits: Vec<u32> = number
        .to_string()
        .bytes()
        .map(|byte| u32::from(byte - b'0'))
        .collect();
    let scale = 16_u32;
    let digit_width = 5 * scale;
    let total_width = u32::try_from(digits.len()).unwrap_or(1) * (digit_width + scale) - scale;
    let start_x = (256_u32.saturating_sub(total_width)) / 2;
    let start_y = (256_u32 - 7 * scale) / 2;
    for (index, digit) in digits.iter().enumerate() {
        let glyph = DIGITS[*digit as usize];
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..5_u32 {
                if (bits >> (4 - column)) & 1 == 1 {
                    let x0 = start_x
                        + u32::try_from(index).unwrap_or(0) * (digit_width + scale)
                        + column * scale;
                    let y0 = start_y + u32::try_from(row).unwrap_or(0) * scale;
                    for x in x0..x0 + scale {
                        for y in y0..y0 + scale {
                            if x < 256 && y < 256 {
                                image.put_pixel(x, y, Rgba([0, 0, 0, 255]));
                            }
                        }
                    }
                }
            }
        }
    }
    let mut buffer = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut buffer, ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(buffer.into_inner())
}

/// Maschinenlesbare Erwartung (SPEC-07/08).
#[must_use]
pub fn expected_toml(plan: &LayoutPlan) -> String {
    let mut text = String::from(
        "# L3-Probe: Erwartung. Vom Agenten erzeugt/gefuellt (M3a), eingecheckt.\n\
         # Gegenstueck: validation/probe_result.toml (vom Menschen nach dm-Oeffnen gefuellt).\n\
         # Vergleich: cargo test --test probe_consistency\n\n\
         [probe]\n\
         purpose = \"Seitenzuordnung Einzelblatt -> CEWE-Spread verifizieren\"\n\
         generated_by = \"M3a\"\n\
         page_unit = \"Einzelblatt\"\n",
    );
    let _ = writeln!(text, "page_count = {}", plan.pages.len());
    text.push_str(
        "# Erwartete Carrier-Regel laut docs/MCFX_SPEC.md SPEC-07 / SPEC-08.\n\
         carrier_rule = \"even pagenr traegt eigene + folgende ungerade Seite\"\n\
         normalpages_expected = 26   # nach Padding auf naechsten gueltigen Katalogwert\n\
         totalpages_expected = 31    # SPEC-10: Innenseiten + 5\n\n\
         # Welche Nummer muss auf welcher Spread-Haelfte erscheinen?\n",
    );
    for (index, page) in plan.pages.iter().enumerate() {
        let side = if page.page_index % 2 == 1 {
            "right"
        } else {
            "left"
        };
        let comment = match index {
            0 => "   # SPEC-08: Seite 1 = einzelne rechte Seite",
            2 => "   # gleicher Carrier wie Seite 2",
            4 => "   # gleicher Carrier wie Seite 4",
            _ => "",
        };
        let _ = write!(
            text,
            "[[pages]]\nindex = {}\nseen_on = \"{side}\"{comment}\n\n",
            index + 1
        );
    }
    while text.ends_with("\n\n") {
        text.pop();
    }
    text
}
