//! Slice `export_cewe`: Preserve-and-Replace-Export nach `.mcfx` (M3/M3b).
//!
//! Dateien: `template.rs` (Vorlage lesen), `page_mapper.rs` (Einzelblatt →
//! Spread, einzige mm→0,1-mm-Stelle), `data_mcf.rs` (DOM-Ersetzung),
//! `mcfx.rs` (SQLite), `verify.rs` (L2), `probe.rs` (M3a), `fixture.rs`
//! (synthetisches Template für Tests/Probe).

pub mod data_mcf;
pub mod fixture;
pub mod mcfx;
pub mod page_mapper;
pub mod probe;
pub mod template;
pub mod ui;
pub mod use_case;
pub mod verify;

#[cfg(test)]
mod tests;
