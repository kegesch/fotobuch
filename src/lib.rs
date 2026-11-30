//! `fotobuch` — sektionsbasierter Fotobuch-Generator mit dm/CEWE `.mcfx`-Export.
//!
//! Dieses Crate-Root stellt `kernel` (Domain-Typen, Events, `AppState`) und `slices`
//! (Vertical Slices mit je eigener UI, Logik, Persistenz und Tests) bereit.
//! `src/main.rs` ist nur die Composition Root und nutzt dieses Crate.
//!
//! Einzige erlaubte Ausnahme von den deny-Lints: Tests dürfen unwrap/expect/panic nutzen.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
// Gezielte, begründete Ausnahmen von pedantic/nursery:
// - Zähler, Seitenzahlen und Gewichte sind kleine Werte; die f64-Mantissa reicht.
// - Geometrische Formeln bleiben lesbar statt in FMA-Ausdrücke zerlegt zu werden.
#![allow(clippy::cast_precision_loss, clippy::suboptimal_flops)]

pub mod kernel;
pub mod slices;
