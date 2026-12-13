//! Slice `layout`: DP-Pagination + bündiges Zeilen-Layout. `solve()` ist pure (kein IO).

// Messbare Layout-Fitness (freie Fläche, Crop-Verlust, Gewichte, Reihenfolge);
// die Modul-Doku steht in `metrics.rs`.
pub mod metrics;
pub mod solver;
pub mod suggest;
pub mod use_case;

#[cfg(test)]
mod tests;
