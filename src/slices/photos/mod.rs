//! Slice `photos`: Import von der Platte, Dedupe, EXIF, Reihenfolge, Thumbnails.

pub mod exif;
pub mod thumbcache;
pub mod ui;
pub mod use_case;

#[cfg(test)]
mod tests;
