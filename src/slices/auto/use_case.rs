//! Logik des Auto-Modus: Quelle auswählen, chronologisch gruppieren und daraus
//! fertige Sektionen erzeugen.
//!
//! Die Bilddekodierung bleibt über einen injizierten Foto-Loader im
//! `photos`-Slice; diese Datei ist daher ohne IO testbar.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use crate::kernel::{
    events::{AutoGrouping, AutoOptions, AutoSourcePhoto, Event},
    model::{Photo, Section, SectionId},
    state::AppState,
};

const MAX_AUTO_PHOTOS_PER_SECTION: usize = 200;
const MAX_PHOTOS_PER_PAGE: u16 = 8;
static NEXT_SECTION_ID: AtomicU64 = AtomicU64::new(1);

/// Kompakte Vorschau dessen, was der Auto-Modus aktuell erzeugen würde.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AutoPreview {
    pub photos: usize,
    pub sections: usize,
    pub unknown_dates: usize,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Date {
    year: u16,
    month: u8,
    day: u8,
}

#[derive(Clone, Debug)]
struct SourceGroup {
    items: Vec<AutoSourcePhoto>,
    start: Option<Date>,
    end: Option<Date>,
}

impl SourceGroup {
    fn from_items(items: Vec<AutoSourcePhoto>) -> Self {
        let start = items.first().and_then(date_of);
        let end = items.last().and_then(date_of);
        Self { items, start, end }
    }
}

/// Klemmt UI-Werte auf sichere, vom Layout unterstützte Bereiche.
#[must_use]
pub fn normalized_options(options: &AutoOptions) -> AutoOptions {
    let max_photos = options.max_photos.clamp(1, MAX_AUTO_PHOTOS_PER_SECTION);
    AutoOptions {
        grouping: options.grouping,
        min_photos: options.min_photos.clamp(1, max_photos),
        max_photos,
        photos_per_page: options.photos_per_page.clamp(1, MAX_PHOTOS_PER_PAGE),
        only_unused: options.only_unused,
    }
}

/// Wählt eindeutige Quellbilder aus; optional nur noch nicht benutzte.
#[must_use]
pub fn select_source(
    options: &AutoOptions,
    source: &[AutoSourcePhoto],
    state: &AppState,
) -> Vec<AutoSourcePhoto> {
    let used: HashSet<PathBuf> = state
        .book
        .sections
        .iter()
        .flat_map(|section| section.photos.iter().map(|photo| photo.path.clone()))
        .collect();
    let mut seen = HashSet::new();
    source
        .iter()
        .filter(|item| seen.insert(item.path.clone()))
        .filter(|item| !options.only_unused || !used.contains(&item.path))
        .cloned()
        .collect()
}

/// Berechnet die Sektionsanzahl ohne Bilder zu dekodieren.
#[must_use]
pub fn preview(options: &AutoOptions, source: &[AutoSourcePhoto], state: &AppState) -> AutoPreview {
    let options = normalized_options(options);
    let mut selected = select_source(&options, source, state);
    sort_sources(&mut selected);
    AutoPreview {
        photos: selected.len(),
        sections: group_sources(&selected, &options).len(),
        unknown_dates: selected
            .iter()
            .filter(|item| date_of(item).is_none())
            .count(),
    }
}

/// Erstellt die Sektionen in einem einzigen Buch-Schritt. `photo_from_path`
/// wird von der Composition Root mit `photos::use_case::photo_from_path`
/// verdrahtet; Tests liefern einen deterministischen Fake.
pub fn create<F>(
    options: &AutoOptions,
    source: &[AutoSourcePhoto],
    state: &mut AppState,
    events: &mut VecDeque<Event>,
    mut photo_from_path: F,
) where
    F: FnMut(&Path) -> Result<Photo, String>,
{
    let options = normalized_options(options);
    let mut selected = select_source(&options, source, state);
    if selected.is_empty() {
        events.push_back(Event::Error(
            "Keine passenden Bilder in der zuletzt geöffneten Quelle".to_owned(),
        ));
        return;
    }
    sort_sources(&mut selected);
    let groups = group_sources(&selected, &options);
    let names = section_names(&groups, &options);
    let mut created_sections = 0_usize;
    let mut failed = 0_usize;
    let mut first_error = None;

    for (group, name) in groups.into_iter().zip(names) {
        let mut photos = Vec::with_capacity(group.items.len());
        for item in group.items {
            match photo_from_path(&item.path) {
                Ok(photo) => photos.push(photo),
                Err(error) => {
                    failed += 1;
                    if first_error.is_none() {
                        first_error = Some(format!("{}: {error}", item.path.display()));
                    }
                }
            }
        }
        if photos.is_empty() {
            continue;
        }
        let pages = pages_for(photos.len(), options.photos_per_page);
        state.book.sections.push(Section {
            id: next_section_id(state),
            name,
            pages,
            photos,
        });
        created_sections += 1;
    }

    if created_sections == 0 {
        let detail = first_error.unwrap_or_else(|| "Keine lesbaren Bilder".to_owned());
        events.push_back(Event::Error(format!("Auto-Modus: {detail}")));
        return;
    }

    state.touch();
    events.push_back(Event::RequestLayout);
    let mut message =
        format!("Auto-Modus: {created_sections} Sektion(en) aus der Bildquelle erstellt");
    if failed > 0 {
        let detail = first_error.unwrap_or_else(|| "unbekannter Fehler".to_owned());
        let _ = write!(message, " · {failed} Bild(er) übersprungen ({detail})");
    }
    events.push_back(Event::Notify(message));
}

fn sort_sources(selected: &mut [AutoSourcePhoto]) {
    selected.sort_by(|left, right| {
        match (date_of(left), date_of(right)) {
            (Some(left), Some(right)) => left.cmp(&right),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
        .then_with(|| left.path.cmp(&right.path))
    });
}

fn group_sources(selected: &[AutoSourcePhoto], options: &AutoOptions) -> Vec<SourceGroup> {
    match options.grouping {
        AutoGrouping::ByCount => selected
            .chunks(options.max_photos)
            .map(|chunk| SourceGroup::from_items(chunk.to_vec()))
            .collect(),
        AutoGrouping::ByDay => group_by_day(selected, options),
    }
}

fn group_by_day(selected: &[AutoSourcePhoto], options: &AutoOptions) -> Vec<SourceGroup> {
    let mut raw: Vec<SourceGroup> = Vec::new();
    for item in selected {
        let date = date_of(item);
        let same_group = raw
            .last()
            .is_some_and(|group| group.start == date && group.end == date);
        if same_group {
            if let Some(group) = raw.last_mut() {
                group.items.push(item.clone());
            }
        } else {
            raw.push(SourceGroup {
                items: vec![item.clone()],
                start: date,
                end: date,
            });
        }
    }

    let mut chunks = Vec::new();
    for group in raw {
        for chunk in group.items.chunks(options.max_photos) {
            chunks.push(SourceGroup {
                items: chunk.to_vec(),
                start: group.start,
                end: group.end,
            });
        }
    }

    // Kleine benachbarte Tage zusammenführen. Große Tage bleiben in maximalen
    // Blöcken; undatierte Bilder bilden eigene Sektionen am Ende.
    let mut merged: Vec<SourceGroup> = Vec::new();
    for chunk in chunks {
        if let Some(previous) = merged.last_mut() {
            let can_merge = previous.start.is_some()
                && chunk.start.is_some()
                && previous.items.len() + chunk.items.len() <= options.max_photos
                && (previous.items.len() < options.min_photos
                    || chunk.items.len() < options.min_photos);
            if can_merge {
                previous.items.extend(chunk.items);
                previous.end = chunk.end;
                continue;
            }
        }
        merged.push(chunk);
    }
    merged
}

fn section_names(groups: &[SourceGroup], options: &AutoOptions) -> Vec<String> {
    if options.grouping == AutoGrouping::ByCount {
        let mut offset = 0_usize;
        return groups
            .iter()
            .map(|group| {
                let start = offset + 1;
                offset += group.items.len();
                let end = offset;
                let mut name = format!("Bilder {start}–{end}");
                if let (Some(first), Some(last)) = (group.start, group.end) {
                    name.push_str(" · ");
                    name.push_str(&format_range(first, last));
                }
                name
            })
            .collect();
    }

    let bases: Vec<String> = groups
        .iter()
        .map(|group| match (group.start, group.end) {
            (Some(first), Some(last)) => format_range(first, last),
            _ => "Ohne Aufnahmedatum".to_owned(),
        })
        .collect();
    let mut totals: HashMap<String, usize> = HashMap::new();
    for base in &bases {
        *totals.entry(base.clone()).or_default() += 1;
    }
    let mut occurrences: HashMap<String, usize> = HashMap::new();
    bases
        .into_iter()
        .map(|base| {
            let occurrence = occurrences.entry(base.clone()).or_default();
            *occurrence += 1;
            let total = totals.get(&base).copied().unwrap_or(1);
            if total > 1 {
                format!("{base} ({occurrence}/{total})")
            } else {
                base
            }
        })
        .collect()
}

fn format_range(first: Date, last: Date) -> String {
    if first == last {
        format_date(first)
    } else {
        format!("{} – {}", format_date(first), format_date(last))
    }
}

fn format_date(date: Date) -> String {
    format!("{:02}.{:02}.{:04}", date.day, date.month, date.year)
}

fn date_of(item: &AutoSourcePhoto) -> Option<Date> {
    item.captured_on.as_deref().and_then(parse_date)
}

fn parse_date(raw: &str) -> Option<Date> {
    let bytes = raw.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes[..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let year = raw[0..4].parse::<u16>().ok()?;
    let month = raw[5..7].parse::<u8>().ok()?;
    let day = raw[8..10].parse::<u8>().ok()?;
    if !valid_date(year, month, day) {
        return None;
    }
    Some(Date { year, month, day })
}

const fn valid_date(year: u16, month: u8, day: u8) -> bool {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    day >= 1 && day <= days
}

fn pages_for(photos: usize, photos_per_page: u16) -> u16 {
    let per_page = usize::from(photos_per_page.max(1));
    let pages = photos / per_page + usize::from(photos % per_page != 0);
    u16::try_from(pages).unwrap_or(u16::MAX).max(1)
}

fn next_section_id(state: &AppState) -> SectionId {
    loop {
        let id = SectionId::new(format!(
            "auto-s{}",
            NEXT_SECTION_ID.fetch_add(1, Ordering::Relaxed)
        ));
        if state.book.section(&id).is_none() {
            return id;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::model::{CropCenter, PhotoId, PhotoSize};

    fn source(index: usize, date: Option<&str>) -> AutoSourcePhoto {
        AutoSourcePhoto {
            path: PathBuf::from(format!("img-{index:03}.jpg")),
            captured_on: date.map(str::to_owned),
        }
    }

    fn photo(index: usize) -> Photo {
        Photo {
            id: PhotoId::from_literal(&format!("p{index}")),
            path: PathBuf::from(format!("img-{index:03}.jpg")),
            px: (4000, 3000),
            exif_rot: 0,
            size: PhotoSize::ThreeQuarter,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        }
    }

    fn options(grouping: AutoGrouping, min_photos: usize, max_photos: usize) -> AutoOptions {
        AutoOptions {
            grouping,
            min_photos,
            max_photos,
            photos_per_page: 2,
            only_unused: true,
        }
    }

    #[test]
    fn by_day_merges_small_days_splits_large_days_and_keeps_unknown_last() {
        let mut selected = Vec::new();
        for index in 0..4 {
            selected.push(source(index, Some("2026-12-08")));
        }
        for index in 4..9 {
            selected.push(source(index, Some("2026-12-09")));
        }
        for index in 9..44 {
            selected.push(source(index, Some("2026-12-10")));
        }
        selected.push(source(44, None));
        selected.push(source(45, Some("ungültig")));
        sort_sources(&mut selected);

        let opts = options(AutoGrouping::ByDay, 8, 30);
        let groups = group_sources(&selected, &opts);
        assert_eq!(groups.len(), 4, "{groups:?}");
        assert_eq!(
            groups[0].items.len(),
            9,
            "kleine Tage werden zusammengeführt: {groups:?}"
        );
        assert_eq!(groups[1].items.len(), 30);
        assert_eq!(groups[2].items.len(), 5, "großer Tag wird geteilt");
        assert_eq!(
            groups[3].items.len(),
            2,
            "undatierte Bilder bleiben am Ende"
        );
        assert_eq!(groups[0].start, parse_date("2026-12-08"));
        assert_eq!(groups[0].end, parse_date("2026-12-09"));
    }

    #[test]
    fn by_count_uses_fixed_chronological_chunks() {
        let mut selected: Vec<_> = (0..7)
            .map(|index| source(index, Some("2026-12-09")))
            .collect();
        selected.reverse();
        sort_sources(&mut selected);
        let groups = group_sources(&selected, &options(AutoGrouping::ByCount, 1, 3));
        assert_eq!(
            groups
                .iter()
                .map(|group| group.items.len())
                .collect::<Vec<_>>(),
            [3, 3, 1]
        );
        assert_eq!(groups[0].items[0].path, PathBuf::from("img-000.jpg"));
    }

    #[test]
    fn select_source_dedupes_and_honors_only_unused() {
        let mut state = AppState::default();
        state.book.sections.push(Section {
            id: SectionId::from_literal("s1"),
            name: "Alt".to_owned(),
            pages: 1,
            photos: vec![photo(1)],
        });
        let source = vec![
            source(0, Some("2026-12-08")),
            source(0, Some("2026-12-08")),
            source(1, Some("2026-12-09")),
        ];
        let mut opts = options(AutoGrouping::ByDay, 1, 30);
        assert_eq!(select_source(&opts, &source, &state).len(), 1);
        opts.only_unused = false;
        assert_eq!(select_source(&opts, &source, &state).len(), 2);
    }

    #[test]
    fn names_show_ranges_and_number_split_days() {
        let selected: Vec<_> = (0..35)
            .map(|index| source(index, Some("2026-12-09")))
            .collect();
        let opts = options(AutoGrouping::ByDay, 8, 30);
        let groups = group_sources(&selected, &opts);
        assert_eq!(
            section_names(&groups, &opts),
            ["09.12.2026 (1/2)".to_owned(), "09.12.2026 (2/2)".to_owned()]
        );

        let first = source(100, Some("2026-12-08"));
        let second = source(101, Some("2026-12-09"));
        let groups = group_sources(&[first, second], &opts);
        assert_eq!(
            section_names(&groups, &opts),
            ["08.12.2026 – 09.12.2026".to_owned()]
        );
    }

    #[test]
    fn create_appends_sections_sets_pages_and_requests_layout() {
        let mut state = AppState::default();
        let mut events = VecDeque::new();
        let source: Vec<_> = (0..5)
            .map(|index| source(index, Some("2026-12-09")))
            .collect();
        let opts = options(AutoGrouping::ByCount, 1, 3);
        create(&opts, &source, &mut state, &mut events, |path| {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| "Dateiname ungültig".to_owned())?;
            let digits = name
                .strip_prefix("img-")
                .and_then(|name| name.strip_suffix(".jpg"))
                .ok_or_else(|| "Dateiname ungültig".to_owned())?;
            let index = digits.parse::<usize>().map_err(|error| error.to_string())?;
            Ok(photo(index))
        });

        assert_eq!(state.book.sections.len(), 2);
        assert_eq!(state.book.sections[0].photos.len(), 3);
        assert_eq!(state.book.sections[1].photos.len(), 2);
        assert_eq!(state.book.sections[0].pages, 2);
        assert_eq!(state.book.sections[1].pages, 1);
        assert!(state.dirty && state.layout_dirty);
        assert!(events
            .iter()
            .any(|event| matches!(event, Event::RequestLayout)));
        assert!(events.iter().any(|event| matches!(event, Event::Notify(_))));
    }

    #[test]
    fn create_skips_failed_images_without_empty_sections() {
        let mut state = AppState::default();
        let mut events = VecDeque::new();
        let source = vec![source(0, Some("2026-12-09")), source(1, Some("2026-12-09"))];
        let opts = options(AutoGrouping::ByDay, 1, 30);
        create(&opts, &source, &mut state, &mut events, |path| {
            if path.ends_with("img-000.jpg") {
                Err("defekt".to_owned())
            } else {
                Ok(photo(1))
            }
        });
        assert_eq!(state.book.sections.len(), 1);
        assert_eq!(state.book.sections[0].photos.len(), 1);
        assert!(events.iter().any(|event| matches!(event, Event::Notify(message) if message.contains("1 Bild(er) übersprungen"))));
    }

    #[test]
    fn options_and_dates_are_clamped_and_validated() {
        let opts = normalized_options(&AutoOptions {
            grouping: AutoGrouping::ByDay,
            min_photos: 999,
            max_photos: 2,
            photos_per_page: 99,
            only_unused: true,
        });
        assert_eq!(opts.min_photos, 2);
        assert_eq!(opts.max_photos, 2);
        assert_eq!(opts.photos_per_page, MAX_PHOTOS_PER_PAGE);
        assert_eq!(
            parse_date("2024-02-29"),
            Some(Date {
                year: 2024,
                month: 2,
                day: 29
            })
        );
        assert_eq!(parse_date("2025-02-29"), None);
        assert_eq!(parse_date("2026-13-01"), None);
    }
}
