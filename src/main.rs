//! `fotobuch` — sektionsbasierter Fotobuch-Generator mit dm/CEWE `.mcfx`-Export.
//!
//! M-1-Setup: absichtlich OHNE jegliche Fachlogik. Dieses Geruest existiert nur, damit
//! `cargo fmt`, `cargo clippy`, `cargo test` und `cargo deny check` von Anfang an laufen
//! und die Lint-Policy aus `Cargo.toml` tatsaechlich greift.
//!
//! Fachcode startet mit M0 in `src/kernel/` und `src/slices/`. Siehe `PLAN.md` Kapitel 7
//! und `AGENTS.md`.

// Einzige erlaubte Ausnahme von den deny-Regeln: Tests duerfen unwrap/expect/panic nutzen.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

// M-1-Skeleton: ein leeres `main` loest clippy::missing_const_for_fn (nursery) aus.
// Gezieltes Allow statt globaler Ausnahme - entfaellt mit M0, sobald eframe hier startet.
#[allow(clippy::missing_const_for_fn)]
fn main() {
    // M0: eframe-App + Slice-Registry + Event-Bus.
}
