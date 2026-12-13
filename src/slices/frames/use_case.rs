//! Logik des `frames`-Slices: setzt/löscht manuelle Foto-Rahmen.

use std::collections::VecDeque;

use crate::kernel::{
    events::Event,
    layout::{frame_aspect_bounds_with_cap, Rect},
    model::{FrameSpace, ManualFrame},
    state::AppState,
};

/// Verarbeitet Rahmen-Events. Eine Änderung ist genau ein Undo-Schritt und
/// löst das automatische Neu-Arrangement der übrigen Fotos aus.
pub fn handle(event: &Event, state: &mut AppState, events: &mut VecDeque<Event>) -> bool {
    match event {
        Event::FrameSet(section_id, photo_id, frame) => {
            let min_slot = state.book.settings.min_slot_mm;
            let aspect_cap = state.book.settings.max_aspect_factor;
            let Some(photo) = state.book.section_mut(section_id).and_then(|section| {
                section
                    .photos
                    .iter_mut()
                    .find(|photo| &photo.id == photo_id)
            }) else {
                return true;
            };
            if !valid_for_photo(
                frame,
                photo.aspect_ratio(),
                photo.span,
                min_slot,
                aspect_cap,
            ) {
                events.push_back(crate::kernel::events::Event::Notify(
                    "Rahmen verletzt die zulässige Bildgröße oder das Seitenverhältnis".to_owned(),
                ));
                return true;
            }
            if photo.manual_frame != Some(*frame) {
                photo.manual_frame = Some(*frame);
                state.touch();
                events.push_back(crate::kernel::events::Event::RequestLayout);
            }
            true
        }
        Event::FrameReset(section_id, photo_id) => {
            let mut changed = false;
            if let Some(section) = state.book.section_mut(section_id) {
                if let Some(photo) = section
                    .photos
                    .iter_mut()
                    .find(|photo| &photo.id == photo_id)
                {
                    changed = photo.manual_frame.take().is_some();
                }
            }
            if changed {
                state.touch();
                events.push_back(crate::kernel::events::Event::RequestLayout);
            }
            true
        }
        // Muss vor `spans::use_case` laufen: ein Wechsel des Koordinatensystems
        // verwirft den alten Rahmen, statt ihn falsch auf Seite/Spread anzuwenden.
        Event::SpanSet(section_id, photo_id, value) => {
            let mut changed = false;
            if let Some(section) = state.book.section_mut(section_id) {
                if let Some(photo) = section
                    .photos
                    .iter_mut()
                    .find(|photo| &photo.id == photo_id)
                {
                    if photo.span != *value && photo.manual_frame.is_some() {
                        photo.manual_frame = None;
                        changed = true;
                    }
                }
            }
            if changed {
                state.touch();
            }
            true
        }
        _ => false,
    }
}

fn valid_for_photo(
    frame: &ManualFrame,
    source_aspect: f64,
    is_span: bool,
    min_slot: f64,
    aspect_cap: f64,
) -> bool {
    let expected_space = if is_span {
        FrameSpace::Spread
    } else {
        FrameSpace::Page
    };
    let rect: Rect = frame.rect_mm;
    if !rect.is_finite() || rect.w <= 0.0 || rect.h <= 0.0 || frame.space != expected_space {
        return false;
    }
    let min_size = min_slot.max(1.0);
    if rect.w < min_size || rect.h < min_size {
        return false;
    }
    let (lower, upper) = frame_aspect_bounds_with_cap(source_aspect, aspect_cap);
    rect.aspect() >= lower - f64::EPSILON && rect.aspect() <= upper + f64::EPSILON
}
