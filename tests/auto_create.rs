//! Integration des Auto-Modus mit dem bestehenden Layout-Vertrag.

use std::{collections::HashSet, path::PathBuf};

use fotobuch::{
    kernel::{
        events::{AutoGrouping, AutoOptions, AutoSourcePhoto},
        model::{CropCenter, Photo, PhotoId, PhotoSize},
        state::AppState,
    },
    slices::{auto, layout},
};

fn source(index: usize) -> AutoSourcePhoto {
    AutoSourcePhoto {
        path: PathBuf::from(format!("img-{index:03}.jpg")),
        captured_on: Some("2026-12-09".to_owned()),
    }
}

fn photo(index: usize) -> Photo {
    Photo {
        id: PhotoId::from_literal(&format!("p{index}")),
        path: PathBuf::from(format!("img-{index:03}.jpg")),
        px: if index % 2 == 0 {
            (4000, 3000)
        } else {
            (3000, 4000)
        },
        exif_rot: 0,
        size: PhotoSize::ThreeQuarter,
        span: false,
        crop_center: CropCenter::default(),
        manual_frame: None,
        immich: None,
    }
}

#[test]
fn auto_sections_are_fully_placed_by_the_existing_layout_solver() {
    let mut state = AppState::default();
    let source: Vec<_> = (0..65).map(source).collect();
    let options = AutoOptions {
        grouping: AutoGrouping::ByCount,
        min_photos: 8,
        max_photos: 30,
        photos_per_page: 6,
        only_unused: true,
    };
    let mut events = std::collections::VecDeque::new();
    auto::use_case::create(&options, &source, &mut state, &mut events, |path| {
        let digits = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.strip_prefix("img-"))
            .ok_or_else(|| "ungültiger Testpfad".to_owned())?;
        let index = digits.parse::<usize>().map_err(|error| error.to_string())?;
        Ok(photo(index))
    });

    assert_eq!(state.book.sections.len(), 3);
    assert_eq!(state.book.total_pages(), 11);
    let plan = layout::use_case::solve_now(&state.book);
    assert_eq!(plan.pages.len(), 11);

    let expected: HashSet<PhotoId> = state
        .book
        .sections
        .iter()
        .flat_map(|section| section.photos.iter().map(|photo| photo.id.clone()))
        .collect();
    let placed: HashSet<PhotoId> = plan
        .pages
        .iter()
        .flat_map(|page| page.areas.iter().map(|area| area.photo_id.clone()))
        .collect();
    assert_eq!(placed, expected);
    assert!(plan.pages.iter().all(|page| !page.areas.is_empty()));
}
