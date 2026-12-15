use crate::{
    kernel::{
        events::{Event, ThumbData},
        model::{Book, PhotoId, Section, SectionId},
    },
    slices::preview::ui::{
        handle, page_count, page_section_indices, spread_count, spread_has_section, spread_indices,
        UiState,
    },
};

#[test]
fn preview_receives_thumbnails_via_events() {
    let mut ui = UiState::default();
    let data = ThumbData {
        width: 2,
        height: 2,
        rgba: std::sync::Arc::new(vec![255; 16]),
    };
    assert!(handle(
        &Event::ThumbnailReady(
            PhotoId::from_literal("p"),
            std::path::PathBuf::from("bild.jpg"),
            data,
        ),
        &mut ui
    ));
    assert_eq!(ui.pending_count(), 1);
}

#[test]
fn page_count_reads_plan() {
    let plan = crate::kernel::layout::LayoutPlan::default();
    assert_eq!(page_count(&plan), 0);
}

#[test]
fn spread_pairing_follows_spec_08() {
    // SPEC-08: Seite 1 = einzelne rechte Seite, Spreads (2,3), (4,5), …,
    // eine verbleibende letzte gerade Seite steht allein links.
    type Spreads = Vec<(Option<usize>, Option<usize>)>;
    let cases: Vec<(usize, Spreads)> = vec![
        (0, vec![]),
        (1, vec![(None, Some(0))]),
        (2, vec![(None, Some(0)), (Some(1), None)]),
        (3, vec![(None, Some(0)), (Some(1), Some(2))]),
        (
            4,
            vec![(None, Some(0)), (Some(1), Some(2)), (Some(3), None)],
        ),
        (
            5,
            vec![(None, Some(0)), (Some(1), Some(2)), (Some(3), Some(4))],
        ),
        (
            6,
            vec![
                (None, Some(0)),
                (Some(1), Some(2)),
                (Some(3), Some(4)),
                (Some(5), None),
            ],
        ),
    ];
    for (count, expected) in cases {
        assert_eq!(
            spread_indices(count),
            expected,
            "Paarung bei {count} Einzelblättern"
        );
    }
}

#[test]
fn spread_pairing_is_global_across_sections() {
    let mut book = Book::new();
    book.sections
        .push(Section::new(SectionId::from_literal("a"), "A".to_owned()));
    book.sections
        .push(Section::new(SectionId::from_literal("b"), "B".to_owned()));
    book.sections[0].pages = 2;
    book.sections[1].pages = 3;

    let page_sections = page_section_indices(&book);
    assert_eq!(page_sections, vec![0, 0, 1, 1, 1]);
    let spreads = spread_indices(page_sections.len());
    // Spread 1 verbindet A's letzte Seite (global 1) mit B's erster (global 2).
    assert_eq!(spreads[1], (Some(1), Some(2)));
    assert_ne!(
        page_sections[1], page_sections[2],
        "Doppelseite überschreitet die Sektionsgrenze"
    );
    assert_eq!(spread_count(page_sections.len()), 3);
}

#[test]
fn boundary_spreads_are_shown_in_both_section_blocks() {
    let page_sections = vec![0, 0, 1, 1, 1];
    let spreads = spread_indices(page_sections.len());

    assert!(spread_has_section(
        spreads[0].0,
        spreads[0].1,
        &page_sections,
        0
    ));
    assert!(!spread_has_section(
        spreads[0].0,
        spreads[0].1,
        &page_sections,
        1
    ));

    // Der grenzüberschreitende Spread enthält Seiten aus A und B.
    assert!(spread_has_section(
        spreads[1].0,
        spreads[1].1,
        &page_sections,
        0
    ));
    assert!(spread_has_section(
        spreads[1].0,
        spreads[1].1,
        &page_sections,
        1
    ));

    assert!(spread_has_section(
        spreads[2].0,
        spreads[2].1,
        &page_sections,
        1
    ));
    assert!(!spread_has_section(None, None, &page_sections, 0));
}

#[test]
fn spread_pairing_puts_gutter_on_the_fold() {
    // `usable_rect` (layout/solver.rs, SPEC-08) setzt den Gutter bei
    // ungeraden Seiten links und bei geraden rechts. Bei globalem Seitenindex
    // muss daher links im Spread eine gerade Seite liegen (Gutter rechts =
    // Falz) und rechts eine ungerade (Gutter links = Falz). Genau das
    // verhindert die zu breiten Außenränder / zu schmale Falz.
    for count in 1..=12 {
        for (left, right) in spread_indices(count) {
            if let Some(index) = left {
                assert_eq!(
                    (index + 1) % 2,
                    0,
                    "linke Spread-Hälfte muss gerade Seite sein ({count} Blätter)"
                );
            }
            if let Some(index) = right {
                assert_eq!(
                    (index + 1) % 2,
                    1,
                    "rechte Spread-Hälfte muss ungerade Seite sein ({count} Blätter)"
                );
            }
        }
    }
}
