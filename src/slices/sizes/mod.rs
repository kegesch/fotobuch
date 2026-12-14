//! Slice `sizes`: relative Größe pro Foto (Beschluss 2026-12-14).
//!
//! Ersetzt den früheren `weights`-Slice: `Full` ist eine fixe Constraint über
//! die volle Nutzhöhe (Hochkant) bzw. Nutzbreite (Quer), die kleineren Stufen
//! sind weiche Flächenschlüssel.

pub mod ui;
pub mod use_case;

#[cfg(test)]
mod tests;
