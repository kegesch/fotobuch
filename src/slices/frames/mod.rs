//! Slice `frames`: manuelle Rahmen-Korrektur zusätzlich zum Auto-Layout.
//!
//! Die Vorschau liefert nur gezogene Millimeter-Rechtecke. Dieser Slice prüft
//! sie gegen die harten AR-Grenzen und persistenz sie im Foto; der Layout-Solver
//! lässt alle übrigen Fotos automatisch um den festen Rahmen herum fließen.

pub mod ui;
pub mod use_case;

#[cfg(test)]
mod tests;
