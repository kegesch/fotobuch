//! Logik des `crops`-Slices: setzt den Bildmittelpunkt über den Event-Bus.

use std::collections::VecDeque;

use crate::kernel::{events::Event, model::CropCenter, state::AppState};

/// Verarbeitet Crop-Events.
///
/// Eine Mittelpunktänderung ist **keine** geometrische Layout-Änderung:
/// Rahmen und Pagination bleiben unverändert, nur der später exportierte
/// `<cutout>`-Offset ändert sich (SPEC-19).
pub fn handle(event: &Event, state: &mut AppState, _events: &mut VecDeque<Event>) -> bool {
    let (section_id, photo_id, center) = match event {
        Event::CropCenterSet(section_id, photo_id, center) => {
            (section_id, photo_id, center.normalized())
        }
        Event::CropCenterReset(section_id, photo_id) => {
            (section_id, photo_id, CropCenter::default())
        }
        _ => return false,
    };

    let Some(photo) = state.book.section_mut(section_id).and_then(|section| {
        section
            .photos
            .iter_mut()
            .find(|photo| &photo.id == photo_id)
    }) else {
        return true;
    };
    if !same_center(photo.crop_center, center) {
        photo.crop_center = center;
        state.dirty = true;
    }
    true
}

fn same_center(a: CropCenter, b: CropCenter) -> bool {
    const EPS: f64 = 1e-9;
    (a.x - b.x).abs() <= EPS && (a.y - b.y).abs() <= EPS
}
