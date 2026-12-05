//! Slice `spans`: optionales „über die Seitenmitte spannen" pro Foto (M4).
//!
//! Das Flag selbst liegt als `Photo.span` im Kernel; dieser Slice besitzt die
//! UI (Toggle in den Bildoptionen) und die Logik (`SpanSet`-Event). Die
//! Geometrie entsteht im `layout`-Solver und landet in `LayoutPlan.spans`.

pub mod ui;
pub mod use_case;

#[cfg(test)]
mod tests;
