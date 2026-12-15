use std::collections::VecDeque;

use crate::{
    kernel::{events::Event, model::SectionId, state::AppState},
    slices::sections::use_case,
};

#[test]
fn add_rename_reorder_remove() {
    let mut state = AppState::default();
    let mut events = VecDeque::new();

    use_case::handle(&Event::SectionAdd("A".to_owned()), &mut state, &mut events);
    use_case::handle(&Event::SectionAdd("B".to_owned()), &mut state, &mut events);
    assert_eq!(state.book.sections.len(), 2);
    assert_eq!(state.book.sections[0].name, "A");

    use_case::handle(
        &Event::SectionMove { from: 0, to: 1 },
        &mut state,
        &mut events,
    );
    assert_eq!(state.book.sections[0].name, "B");

    let id = state.book.sections[0].id.clone();
    use_case::handle(
        &Event::SectionRename(id.clone(), "B2".to_owned()),
        &mut state,
        &mut events,
    );
    assert_eq!(state.book.sections[0].name, "B2");

    use_case::handle(&Event::SectionRemove(id), &mut state, &mut events);
    assert_eq!(state.book.sections.len(), 1);
    assert_ne!(state.book.sections[0].id, SectionId::from_literal("x"));
}

#[test]
fn page_buttons_change_one_page_and_keep_the_limits() {
    let mut state = AppState::default();
    let mut events = VecDeque::new();
    use_case::handle(&Event::SectionAdd("A".to_owned()), &mut state, &mut events);
    let id = state.book.sections[0].id.clone();
    assert_eq!(state.book.sections[0].pages, 1);

    use_case::handle(
        &Event::SectionPagesChanged(id.clone(), 2),
        &mut state,
        &mut events,
    );
    assert_eq!(state.book.sections[0].pages, 2);
    assert!(events
        .iter()
        .any(|event| matches!(event, Event::RequestLayout)));

    use_case::handle(
        &Event::SectionPagesChanged(id.clone(), 0),
        &mut state,
        &mut events,
    );
    assert_eq!(state.book.sections[0].pages, 1);

    use_case::handle(
        &Event::SectionPagesChanged(id, u16::MAX),
        &mut state,
        &mut events,
    );
    assert_eq!(state.book.sections[0].pages, super::MAX_SECTION_PAGES);
}

#[test]
fn book_loaded_reserves_section_ids() {
    let mut state = AppState::default();
    state.book.sections.push(crate::kernel::model::Section::new(
        SectionId::from_literal("s900000000"),
        "Alt".to_owned(),
    ));
    let mut events = VecDeque::new();
    use_case::handle(
        &Event::BookLoaded(state.book.clone()),
        &mut state,
        &mut events,
    );
    use_case::handle(
        &Event::SectionAdd("Neu".to_owned()),
        &mut state,
        &mut events,
    );
    let new_id = state.book.sections[1].id.as_str();
    let number: u64 = new_id
        .strip_prefix('s')
        .and_then(|rest| rest.parse().ok())
        .expect("numerische Sektions-ID");
    assert!(number > 900_000_000);
}
