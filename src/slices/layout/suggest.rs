//! Passiver Layout-Vorschlag: ein Tausch zweier Fotos **innerhalb derselben
//! Sektion**, der die Seitenfüllung verbessert (Nutzerwunsch 2026-12-13).
//!
//! Reine Funktion, vollständig deterministisch, kein RNG/GA, kein Persistenzformat.
//! Es wird nur die **schlechteste Seite ohne manuelle Rahmen** betrachtet: dort
//! ist weiße Fläche am auffälligsten; Kandidaten sind Fotos derselben Sektion
//! mit **anderer Orientierung** (das ist der vom Nutzer gewünschte Mix). Der
//! Tausch wird nicht angewendet — die Reihenfolge bleibt bis zum Badge-Klick
//! erhalten (L1.5).

use crate::kernel::{
    layout::{usable_rect, LayoutPlan},
    model::{Book, PageHint, PhotoId, SwapHint},
};

use super::{metrics, solver};

const EPS: f64 = 1e-6;
/// Unterhalb dieses Füllgrads lohnt sich kein Hinweis.
const MIN_WORST_FILL: f64 = 0.92;
/// Harte Obergrenze der Solver-Ausführungen pro Suchlauf (Hintergrundthread).
const MAX_CANDIDATES: usize = 64;
/// Mindestgewinn in Prozent der Fitness, bevor ein Seiten-Hinweis erscheint.
const MIN_PAGE_GAIN: f64 = 2.0;
/// Spiegelt `sections::MAX_SECTION_PAGES` — kein Slice-Import (VSA §3).
const MAX_HINT_PAGES: u16 = 250;
/// Harte Obergrenze probter Sektionen pro Suchlauf.
const MAX_HINT_SECTIONS: usize = 32;
/// Maximal akzeptierte Crop-Verschlechterung durch eine zusätzliche Seite.
const MAX_CROP_REGRESSION: f64 = 0.02;

/// Füllgrad einer Seite und der schlechtesten nicht-leeren Seite.
fn fill(book: &Book, plan: &LayoutPlan) -> (f64, f64) {
    let mut used_total = 0.0;
    let mut usable_total = 0.0;
    let mut worst = 1.0_f64;
    for page in &plan.pages {
        if page.areas.is_empty() {
            continue;
        }
        let used: f64 = page.areas.iter().map(|area| area.rect_mm.area()).sum();
        let usable = usable_rect(&book.settings, page.page_index).area();
        if usable <= EPS {
            continue;
        }
        used_total += used;
        usable_total += usable;
        worst = worst.min(used / usable);
    }
    if usable_total <= EPS {
        return (0.0, 0.0);
    }
    (used_total / usable_total, worst)
}

fn photo_of<'a>(book: &'a Book, id: &PhotoId) -> Option<&'a crate::kernel::model::Photo> {
    book.sections
        .iter()
        .flat_map(|section| &section.photos)
        .find(|photo| &photo.id == id)
}

/// Sucht den lohnendsten Same-Section-Tausch. `None` = kein nennenswerter
/// Gewinn (oder kein Kandidat). Der zurückgegebene `gain` sind Prozentpunkte
/// der Gesamtfüllung.
#[must_use]
pub fn suggest_swap(book: &Book) -> Option<SwapHint> {
    let base = solver::solve(book);
    let (base_total, base_worst) = fill(book, &base);

    let worst_page = base
        .pages
        .iter()
        .filter(|page| !page.areas.is_empty())
        .filter(|page| {
            !page.areas.iter().any(|area| {
                photo_of(book, &area.photo_id).is_some_and(|photo| photo.manual_frame.is_some())
            })
        })
        .min_by(|a, b| {
            let fill_of = |page: &crate::kernel::layout::PageLayout| -> f64 {
                let used: f64 = page.areas.iter().map(|area| area.rect_mm.area()).sum();
                used / usable_rect(&book.settings, page.page_index).area().max(EPS)
            };
            fill_of(a).total_cmp(&fill_of(b))
        })?;
    let worst_fill = {
        let used: f64 = worst_page
            .areas
            .iter()
            .map(|area| area.rect_mm.area())
            .sum();
        used / usable_rect(&book.settings, worst_page.page_index)
            .area()
            .max(EPS)
    };
    if worst_fill >= MIN_WORST_FILL {
        return None;
    }

    let section_index = book
        .sections
        .iter()
        .position(|section| section.id == worst_page.section_id)?;
    let section = &book.sections[section_index];
    let on_page = |id: &PhotoId| worst_page.areas.iter().any(|area| &area.photo_id == id);

    let mut pairs: Vec<(usize, usize)> = Vec::new();
    'outer: for (page_index, photo) in section.photos.iter().enumerate() {
        if !on_page(&photo.id) {
            continue;
        }
        for (donor_index, donor) in section.photos.iter().enumerate() {
            if on_page(&donor.id) {
                continue;
            }
            // Orientierung anders ⇒ gemischte Seiten, die besser füllen.
            if (photo.aspect_ratio() > 1.0) == (donor.aspect_ratio() > 1.0) {
                continue;
            }
            pairs.push((page_index, donor_index));
            if pairs.len() >= MAX_CANDIDATES {
                break 'outer;
            }
        }
    }
    if pairs.is_empty() {
        return None;
    }

    // Vergleich: zuerst die schlechteste Seite, dann die Gesamtfüllung.
    // Beide müssen sich verbessern bzw. dürfen nicht schlechter werden.
    let mut best: Option<(f64, f64, usize, usize, f64)> = None;
    for (page_index, donor_index) in pairs {
        let mut candidate = book.clone();
        candidate.sections[section_index]
            .photos
            .swap(page_index, donor_index);
        let plan = solver::solve(&candidate);
        let (total, worst) = fill(&candidate, &plan);
        let gain = (total - base_total) * 100.0;
        if gain <= EPS || worst < base_worst - EPS {
            continue;
        }
        let better = best
            .as_ref()
            .is_none_or(|(best_worst, best_total, _, _, _)| {
                worst > *best_worst + EPS
                    || ((worst - *best_worst).abs() <= EPS && total > *best_total + EPS)
            });
        if better {
            best = Some((worst, total, page_index, donor_index, gain));
        }
    }

    best.map(|(_, _, page_index, donor_index, gain)| SwapHint {
        section_id: section.id.clone(),
        photo_id: section.photos[page_index].id.clone(),
        partner_id: section.photos[donor_index].id.clone(),
        gain,
    })
}

/// Sucht die Sektion, in der eine zusätzliche Seite am meisten hilft.
///
/// Vergleich mit echten Solver-Läufen (Beschluss 2026-12-14). Reine, deterministische
/// Funktion: für jede Sektion wird ein echter Solver-Lauf mit `pages + 1`
/// verglichen. Weißfläche muss sinken, der Crop darf nicht nennenswert
/// schlechter werden; sonst gibt es keinen Hinweis. Der Benutzer entscheidet
/// per Badge-Klick — die Seite wird hier nicht hinzugefügt.
#[must_use]
pub fn suggest_page(book: &Book) -> Option<PageHint> {
    let base_plan = solver::solve(book);
    let base = metrics::measure(book, &base_plan);
    let base_fitness = base.default_fitness();
    if base_fitness <= EPS {
        return None;
    }
    let mut best: Option<PageHint> = None;
    for (index, section) in book.sections.iter().enumerate().take(MAX_HINT_SECTIONS) {
        if section.photos.is_empty() || section.pages >= MAX_HINT_PAGES {
            continue;
        }
        let mut candidate = book.clone();
        candidate.sections[index].pages += 1;
        let plan = solver::solve(&candidate);
        let measured = metrics::measure(&candidate, &plan);
        if measured.free_ratio >= base.free_ratio - EPS
            || measured.weighted_crop_loss_ratio
                > base.weighted_crop_loss_ratio + MAX_CROP_REGRESSION
        {
            continue;
        }
        let gain = (base_fitness - measured.default_fitness()) / base_fitness * 100.0;
        if gain < MIN_PAGE_GAIN {
            continue;
        }
        if best
            .as_ref()
            .is_none_or(|current| gain > current.gain + EPS)
        {
            best = Some(PageHint {
                section_id: section.id.clone(),
                gain,
            });
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::model::{Book, CropCenter, Photo, PhotoSize, Section, SectionId};

    fn photo(id: &str, portrait: bool, size: PhotoSize) -> Photo {
        Photo {
            id: PhotoId::from_literal(id),
            path: format!("{id}.jpg").into(),
            px: if portrait { (600, 900) } else { (900, 600) },
            exif_rot: 0,
            size,
            span: false,
            crop_center: CropCenter::default(),
            manual_frame: None,
            immich: None,
        }
    }

    /// Drei schwere Hochformate vor drei leichten Querformaten: die DP muss
    /// eine gemischte Seite bauen; ein Tausch verbessert den Füllgrad messbar.
    fn mixed_book() -> Book {
        let mut book = Book::new();
        let flags = [true, false, true, true, true, false];
        let weights = [
            PhotoSize::ThreeQuarter,
            PhotoSize::ThreeQuarter,
            PhotoSize::ThreeQuarter,
            PhotoSize::Half,
            PhotoSize::Half,
            PhotoSize::Half,
        ];
        book.sections.push(Section {
            id: crate::kernel::model::SectionId::from_literal("a"),
            name: "A".to_owned(),
            // Drei Seiten mit sechs Bildern lassen eine schlecht gefüllte Seite —
            // genau dort lohnt ein Tausch (mit zwei Seiten ist das Buch schon dicht).
            pages: 3,
            photos: flags
                .iter()
                .enumerate()
                .map(|(index, &portrait)| photo(&format!("p{index}"), portrait, weights[index]))
                .collect(),
        });
        book
    }

    #[test]
    fn suggestion_is_deterministic_and_rewarding() {
        let book = mixed_book();
        let first = suggest_swap(&book);
        assert_eq!(first, suggest_swap(&book), "rein und deterministisch");
        let hint = first.expect("dieses Fixture hat einen lohnenden Tausch");
        assert!(hint.gain > 0.0 && hint.gain < 100.0);
        assert_ne!(hint.photo_id, hint.partner_id);
    }

    #[test]
    fn suggestion_never_leaves_its_section() {
        let mut book = mixed_book();
        let other = crate::kernel::model::SectionId::from_literal("b");
        book.sections.push(Section {
            id: other.clone(),
            name: "B".to_owned(),
            pages: 1,
            photos: vec![photo("q0", false, PhotoSize::ThreeQuarter)],
        });
        let hint = suggest_swap(&book).expect("Vorschlag in Sektion a");
        assert_ne!(hint.section_id, other);
        let section = book.section(&hint.section_id).expect("Sektion existiert");
        for id in [&hint.photo_id, &hint.partner_id] {
            assert!(section.photos.iter().any(|photo| &photo.id == id));
        }
    }

    #[test]
    fn page_suggestion_is_deterministic_and_rewarding() {
        let mut book = Book::new();
        book.sections.push(Section {
            id: SectionId::from_literal("a"),
            name: "A".to_owned(),
            pages: 1,
            photos: (0..6)
                .map(|index| {
                    photo(
                        &format!("p{index}"),
                        index % 2 == 0,
                        PhotoSize::ThreeQuarter,
                    )
                })
                .collect(),
        });
        let first = suggest_page(&book);
        assert_eq!(first, suggest_page(&book), "rein und deterministisch");
        let hint = first.expect("dieses Fixture hat einen lohnenden Tausch");
        assert_eq!(hint.section_id, SectionId::from_literal("a"));
        assert!(hint.gain >= MIN_PAGE_GAIN && hint.gain < 100.0);
    }

    #[test]
    fn page_suggestion_needs_a_dense_section() {
        assert!(suggest_page(&Book::new()).is_none(), "leeres Buch");
        let mut book = Book::new();
        book.sections.push(Section {
            id: SectionId::from_literal("a"),
            name: "A".to_owned(),
            pages: 2,
            photos: vec![photo("p0", false, PhotoSize::ThreeQuarter)],
        });
        assert!(
            suggest_page(&book).is_none(),
            "eine leere Extra-Seite hilft nicht"
        );
    }

    #[test]
    fn dense_pages_get_no_suggestion() {
        let mut book = Book::new();
        book.sections.push(Section {
            id: crate::kernel::model::SectionId::from_literal("a"),
            name: "A".to_owned(),
            pages: 2,
            photos: [true, true, true, false, false, false]
                .iter()
                .enumerate()
                .map(|(index, &portrait)| {
                    photo(&format!("p{index}"), portrait, PhotoSize::ThreeQuarter)
                })
                .collect(),
        });
        assert!(suggest_swap(&book).is_none());
    }
}
