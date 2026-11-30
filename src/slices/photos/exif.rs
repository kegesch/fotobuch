//! Minimaler EXIF-Orientation-Reader (Tag 0x0112) für JPEG und PNG/eXIf.
//!
//! Wir brauchen nur die Rotation, um das native Seitenverhältnis zu bestimmen.
//! Ein eigenes Modul ist erlaubt: Thumbnails/EXIF gehören zum `photos`-Slice
//! (AGENTS.md §3). Kein externes Crate nötig — der `exif`-Crate ist im lokalen
//! Index nur als 0.0.1 verfügbar (Stand 2026-11-30).

/// Liest die EXIF-Orientation aus einer Datei; `None` = nicht vorhanden/ungültig.
#[must_use]
pub fn orientation_from_path(path: &std::path::Path) -> Option<u16> {
    let bytes = std::fs::read(path).ok()?;
    orientation_from_bytes(&bytes)
}

/// Liest die EXIF-Orientation aus rohen Bytes.
#[must_use]
pub fn orientation_from_bytes(bytes: &[u8]) -> Option<u16> {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        jpeg_orientation(bytes)
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        png_exif_orientation(bytes)
    } else {
        None
    }
}

fn jpeg_orientation(bytes: &[u8]) -> Option<u16> {
    let mut offset = 2_usize; // hinter SOI
    while offset + 4 <= bytes.len() {
        if bytes[offset] != 0xFF {
            offset += 1;
            continue;
        }
        let marker = bytes[offset + 1];
        if marker == 0xDA || marker == 0xD9 {
            return None; // Bilddaten erreicht
        }
        let segment_len = read_u16_be(bytes, offset + 2)? as usize;
        if segment_len < 2 || offset + 2 + segment_len > bytes.len() {
            return None;
        }
        if marker == 0xE1 {
            let start = offset + 4;
            let data = &bytes[start..offset + 2 + segment_len];
            if data.starts_with(b"Exif\0\0") {
                return tiff_orientation(&data[6..]);
            }
        }
        offset += 2 + segment_len;
    }
    None
}

fn png_exif_orientation(bytes: &[u8]) -> Option<u16> {
    let mut offset = 8_usize; // hinter PNG-Signatur
    while offset + 8 <= bytes.len() {
        let len = read_u32_be(bytes, offset)? as usize;
        let kind = &bytes[offset + 4..offset + 8];
        if offset + 12 + len > bytes.len() {
            return None;
        }
        if kind == b"eXIf" {
            return tiff_orientation(&bytes[offset + 8..offset + 8 + len]);
        }
        if kind == b"IEND" {
            return None;
        }
        offset += 12 + len;
    }
    None
}

fn tiff_orientation(data: &[u8]) -> Option<u16> {
    if data.len() < 8 {
        return None;
    }
    let little = match &data[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let read16 = |at: usize| -> Option<u16> {
        if at + 2 > data.len() {
            return None;
        }
        Some(if little {
            u16::from_le_bytes([data[at], data[at + 1]])
        } else {
            u16::from_be_bytes([data[at], data[at + 1]])
        })
    };
    let read32 = |at: usize| -> Option<u32> {
        if at + 4 > data.len() {
            return None;
        }
        Some(if little {
            u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
        } else {
            u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
        })
    };
    if read16(2)? != 42 {
        return None;
    }
    let ifd = read32(4)? as usize;
    let count = read16(ifd)? as usize;
    for index in 0..count {
        let entry = ifd + 2 + index * 12;
        if entry + 12 > data.len() {
            return None;
        }
        if read16(entry)? == 0x0112 {
            return read16(entry + 8);
        }
    }
    None
}

fn read_u16_be(bytes: &[u8], at: usize) -> Option<u16> {
    let slice = bytes.get(at..at + 2)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u32_be(bytes: &[u8], at: usize) -> Option<u32> {
    let slice = bytes.get(at..at + 4)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiff(little: bool, orientation: u16) -> Vec<u8> {
        let mut data = Vec::new();
        if little {
            data.extend_from_slice(b"II");
            data.extend_from_slice(&42_u16.to_le_bytes());
            data.extend_from_slice(&8_u32.to_le_bytes());
            data.extend_from_slice(&1_u16.to_le_bytes());
            data.extend_from_slice(&0x0112_u16.to_le_bytes());
            data.extend_from_slice(&3_u16.to_le_bytes());
            data.extend_from_slice(&1_u32.to_le_bytes());
            data.extend_from_slice(&orientation.to_le_bytes());
            data.extend_from_slice(&0_u16.to_le_bytes());
        } else {
            data.extend_from_slice(b"MM");
            data.extend_from_slice(&42_u16.to_be_bytes());
            data.extend_from_slice(&8_u32.to_be_bytes());
            data.extend_from_slice(&1_u16.to_be_bytes());
            data.extend_from_slice(&0x0112_u16.to_be_bytes());
            data.extend_from_slice(&3_u16.to_be_bytes());
            data.extend_from_slice(&1_u32.to_be_bytes());
            data.extend_from_slice(&orientation.to_be_bytes());
            data.extend_from_slice(&0_u16.to_be_bytes());
        }
        data
    }

    #[test]
    fn parses_little_and_big_endian() {
        assert_eq!(tiff_orientation(&tiff(true, 6)), Some(6));
        assert_eq!(tiff_orientation(&tiff(false, 8)), Some(8));
    }

    #[test]
    fn parses_jpeg_app1() {
        let mut jpeg = vec![0xFF, 0xD8];
        let payload = {
            let mut p = b"Exif\0\0".to_vec();
            p.extend_from_slice(&tiff(true, 3));
            p
        };
        let len = payload.len() + 2;
        jpeg.extend_from_slice(&[0xFF, 0xE1]);
        jpeg.extend_from_slice(
            &u16::try_from(len)
                .expect("Test-Segment klein")
                .to_be_bytes(),
        );
        jpeg.extend_from_slice(&payload);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        assert_eq!(jpeg_orientation(&jpeg), Some(3));
    }

    #[test]
    fn ignores_garbage() {
        assert_eq!(orientation_from_bytes(&[1, 2, 3]), None);
    }
}
