//! Slice `sections`: Sektionen anlegen, benennen, sortieren, Seitenanzahl.

/// Obergrenze der Einzelblätter pro Sektion (wie bisher im Seiten-Control).
pub const MAX_SECTION_PAGES: u16 = 250;

pub mod ui;
pub mod use_case;

#[cfg(test)]
mod tests;
