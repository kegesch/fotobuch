//! Minimaler Kern: Domain-Typen, IDs, Events und gemeinsamer `AppState`.
//!
//! Alles Fachliche lebt in `crate::slices`. Neue Typen hier brauchen eine Begründung
//! (AGENTS.md §3) — dieses Modul enthält nur das, was mehrere Slices zwingend teilen.

pub mod events;
pub mod layout;
pub mod model;
pub mod state;
