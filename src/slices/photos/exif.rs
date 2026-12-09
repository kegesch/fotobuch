//! Minimaler EXIF-Reader für Orientation (Tag 0x0112) und Aufnahmedatum
//! (`DateTimeOriginal` 0x9003, `DateTimeDigitized` 0x9004, `DateTime` 0x0132).
//!
//! Wir brauchen nur die Rotation für das native Seitenverhältnis und den
//! Aufnahmetag für den Auto-Modus. Ein eigenes Modul ist erlaubt:
//! Thumbnails/EXIF gehören zum `photos`-Slice (AGENTS.md §3). Kein externer
//! Crate nötig — der `exif`-Crate ist im lokalen Index nur als 0.0.1 verfügbar.

/// Liest die EXIF-Orientation aus einer Datei; `None` = nicht vorhanden/ungültig.
#[must_use]
pub fn orientation_from_path(path: &std::path::Path) -> Option<u16> {
    let bytes = std::fs::read(path).ok()?;
    orientation_from_bytes(&bytes)
}

/// Liest den Aufnahmetag als `YYYY-MM-DD`; `None` = nicht vorhanden/ungültig.
#[must_use]
pub fn capture_date_from_path(path: &std::path::Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    capture_date_from_bytes(&bytes)
}

/// Liest die EXIF-Orientation aus rohen Bytes.
#[must_use]
pub fn orientation_from_bytes(bytes: &[u8]) -> Option<u16> {
    exif_tiff(bytes).and_then(tiff_orientation)
}

/// Liest das EXIF-Aufnahmedatum aus rohen Bytes.
#[must_use]
pub fn capture_date_from_bytes(bytes: &[u8]) -> Option<String> {
    exif_tiff(bytes).and_then(tiff_capture_date)
}

fn exif_tiff(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        jpeg_exif(bytes)
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        png_exif(bytes)
    } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        Some(bytes)
    } else {
        None
    }
}

fn jpeg_exif(bytes: &[u8]) -> Option<&[u8]> {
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
                return Some(&data[6..]);
            }
        }
        offset += 2 + segment_len;
    }
    None
}

fn png_exif(bytes: &[u8]) -> Option<&[u8]> {
    let mut offset = 8_usize; // hinter PNG-Signatur
    while offset + 8 <= bytes.len() {
        let len = read_u32_be(bytes, offset)? as usize;
        let kind = &bytes[offset + 4..offset + 8];
        if offset + 12 + len > bytes.len() {
            return None;
        }
        if kind == b"eXIf" {
            return Some(&bytes[offset + 8..offset + 8 + len]);
        }
        if kind == b"IEND" {
            return None;
        }
        offset += 12 + len;
    }
    None
}

struct TiffReader<'a> {
    data: &'a [u8],
    little: bool,
}

impl<'a> TiffReader<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        let little = match data.get(..2)? {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        Some(Self { data, little })
    }

    fn read16(&self, at: usize) -> Option<u16> {
        let slice = self.data.get(at..at + 2)?;
        Some(if self.little {
            u16::from_le_bytes([slice[0], slice[1]])
        } else {
            u16::from_be_bytes([slice[0], slice[1]])
        })
    }

    fn read32(&self, at: usize) -> Option<u32> {
        let slice = self.data.get(at..at + 4)?;
        Some(if self.little {
            u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])
        } else {
            u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]])
        })
    }

    fn first_ifd(&self) -> Option<usize> {
        if self.read16(2)? != 42 {
            return None;
        }
        Some(self.read32(4)? as usize)
    }

    fn ascii_value(&self, entry: usize, kind: u16, count: u32) -> Option<&'a str> {
        if kind != 2 {
            return None;
        }
        let count = count as usize;
        if count == 0 {
            return None;
        }
        let bytes = if count <= 4 {
            self.data.get(entry + 8..entry + 8 + count)?
        } else {
            let offset = self.read32(entry + 8)? as usize;
            self.data.get(offset..offset + count)?
        };
        std::str::from_utf8(bytes).ok()
    }
}

fn tiff_orientation(data: &[u8]) -> Option<u16> {
    let reader = TiffReader::new(data)?;
    let ifd = reader.first_ifd()?;
    let count = reader.read16(ifd)? as usize;
    for index in 0..count {
        let entry = ifd + 2 + index * 12;
        if entry + 12 > data.len() {
            return None;
        }
        if reader.read16(entry)? == 0x0112 {
            let kind = reader.read16(entry + 2)?;
            return if kind == 3 {
                reader.read16(entry + 8)
            } else {
                None
            };
        }
    }
    None
}

fn tiff_capture_date(data: &[u8]) -> Option<String> {
    let reader = TiffReader::new(data)?;
    let ifd = reader.first_ifd()?;
    let count = reader.read16(ifd)? as usize;
    let mut fallback = None;
    let mut exif_ifd = None;
    for index in 0..count {
        let entry = ifd + 2 + index * 12;
        if entry + 12 > data.len() {
            return None;
        }
        let tag = reader.read16(entry)?;
        let kind = reader.read16(entry + 2)?;
        let values = reader.read32(entry + 4)?;
        if tag == 0x0132 {
            fallback = reader
                .ascii_value(entry, kind, values)
                .and_then(normalize_exif_date);
        } else if tag == 0x8769 && values == 1 {
            exif_ifd = Some(reader.read32(entry + 8)? as usize);
        }
    }

    let mut digitized = None;
    if let Some(exif_ifd) = exif_ifd {
        let exif_count = reader.read16(exif_ifd)? as usize;
        for index in 0..exif_count {
            let entry = exif_ifd + 2 + index * 12;
            if entry + 12 > data.len() {
                return None;
            }
            let tag = reader.read16(entry)?;
            if tag != 0x9003 && tag != 0x9004 {
                continue;
            }
            let kind = reader.read16(entry + 2)?;
            let values = reader.read32(entry + 4)?;
            let date = reader
                .ascii_value(entry, kind, values)
                .and_then(normalize_exif_date);
            if tag == 0x9003 && date.is_some() {
                return date;
            }
            if tag == 0x9004 && digitized.is_none() {
                digitized = date;
            }
        }
    }
    digitized.or(fallback)
}

/// Normalisiert EXIF `YYYY:MM:DD HH:MM:SS` auf `YYYY-MM-DD`.
fn normalize_exif_date(raw: &str) -> Option<String> {
    let text = raw.trim_matches(|character| character == '\0' || character == ' ');
    let bytes = text.as_bytes();
    if bytes.len() < 10
        || bytes[4] != b':'
        || bytes[7] != b':'
        || !bytes[..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let year = text[0..4].parse::<u16>().ok()?;
    let month = text[5..7].parse::<u8>().ok()?;
    let day = text[8..10].parse::<u8>().ok()?;
    if !valid_date(year, month, day) {
        return None;
    }
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

const fn valid_date(year: u16, month: u8, day: u8) -> bool {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    day >= 1 && day <= days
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

    fn tiff_with_original_date(little: bool, date: &str) -> Vec<u8> {
        let mut data = Vec::new();
        if little {
            data.extend_from_slice(b"II");
            data.extend_from_slice(&42_u16.to_le_bytes());
            data.extend_from_slice(&8_u32.to_le_bytes());
            data.extend_from_slice(&1_u16.to_le_bytes());
            data.extend_from_slice(&0x8769_u16.to_le_bytes());
            data.extend_from_slice(&4_u16.to_le_bytes());
            data.extend_from_slice(&1_u32.to_le_bytes());
            data.extend_from_slice(&26_u32.to_le_bytes());
            data.extend_from_slice(&0_u32.to_le_bytes());
            data.extend_from_slice(&1_u16.to_le_bytes());
            data.extend_from_slice(&0x9003_u16.to_le_bytes());
            data.extend_from_slice(&2_u16.to_le_bytes());
            data.extend_from_slice(&20_u32.to_le_bytes());
            data.extend_from_slice(&44_u32.to_le_bytes());
            data.extend_from_slice(&0_u32.to_le_bytes());
        } else {
            data.extend_from_slice(b"MM");
            data.extend_from_slice(&42_u16.to_be_bytes());
            data.extend_from_slice(&8_u32.to_be_bytes());
            data.extend_from_slice(&1_u16.to_be_bytes());
            data.extend_from_slice(&0x8769_u16.to_be_bytes());
            data.extend_from_slice(&4_u16.to_be_bytes());
            data.extend_from_slice(&1_u32.to_be_bytes());
            data.extend_from_slice(&26_u32.to_be_bytes());
            data.extend_from_slice(&0_u32.to_be_bytes());
            data.extend_from_slice(&1_u16.to_be_bytes());
            data.extend_from_slice(&0x9003_u16.to_be_bytes());
            data.extend_from_slice(&2_u16.to_be_bytes());
            data.extend_from_slice(&20_u32.to_be_bytes());
            data.extend_from_slice(&44_u32.to_be_bytes());
            data.extend_from_slice(&0_u32.to_be_bytes());
        }
        data.extend_from_slice(date.as_bytes());
        data.push(0);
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
        assert_eq!(orientation_from_bytes(&jpeg), Some(3));
    }

    #[test]
    fn parses_original_date_from_exif_ifd() {
        let little = tiff_with_original_date(true, "2026:12:09 10:11:12");
        let big = tiff_with_original_date(false, "2026:12:09 10:11:12");
        assert_eq!(tiff_capture_date(&little).as_deref(), Some("2026-12-09"));
        assert_eq!(tiff_capture_date(&big).as_deref(), Some("2026-12-09"));
    }

    #[test]
    fn normalizes_and_validates_exif_dates() {
        assert_eq!(
            normalize_exif_date("2024:02:29 23:59:59\0").as_deref(),
            Some("2024-02-29")
        );
        assert_eq!(normalize_exif_date("2025:02:29 23:59:59"), None);
        assert_eq!(normalize_exif_date("2026:13:01 00:00:00"), None);
        assert_eq!(normalize_exif_date("not a date"), None);
    }

    #[test]
    fn ignores_garbage() {
        assert_eq!(orientation_from_bytes(&[1, 2, 3]), None);
        assert_eq!(capture_date_from_bytes(&[1, 2, 3]), None);
    }
}
