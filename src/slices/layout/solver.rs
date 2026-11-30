//! Pure Layout-Engine ohne IO: Stufe A = DP-Pagination, Stufe B = Slicing-Tree.
//!
//! Stufe B ist ein Guillotine-Baum: zuerst horizontale Splits (Zeilen), dann
//! vertikale Splits (Spalten). Jedes Foto erhält ein Slot mit Fläche ∝ Gewicht;
//! das native Foto wird zentriert hineingepasst — der Rest bleibt weiß.
//! Es wird **nie** gecroppt oder gestreckt (AGENTS.md §2).

use crate::kernel::{
    layout::{LayoutPlan, PageLayout, PlacedPhoto, Rect},
    model::{Book, Photo, Section, Settings},
};

/// Maximal akzeptable Anzahl Fotos pro Einzelblatt (PLAN.md Kapitel 3).
pub const MAX_PHOTOS_PER_PAGE: usize = 8;

const INF: f64 = f64::MAX / 4.0;
const FILL: f64 = 0.82;
const EPS: f64 = 1e-9;

/// Erzeugt den vollständigen `LayoutPlan` für ein Buch.
#[must_use]
pub fn solve(book: &Book) -> LayoutPlan {
    let mut plan = LayoutPlan::default();
    for section in &book.sections {
        let blocks = paginate(section, &book.settings);
        for (index, block) in blocks.iter().enumerate() {
            let page_index = u16::try_from(index + 1).unwrap_or(u16::MAX);
            let mut page = PageLayout::new(section.id.clone(), page_index);
            if block.is_empty() {
                page.empty = true;
            } else {
                let photos: Vec<Photo> = block
                    .iter()
                    .map(|&index| section.photos[index].clone())
                    .collect();
                page.areas = arrange_page(&photos, &book.settings, page_index);
            }
            plan.pages.push(page);
        }
    }
    plan
}

/// Stufe A: zerlegt die geordneten Fotos in zusammenhängende Blöcke, einen pro
/// Einzelblatt. Leere Blöcke sind Padding und werden als `empty` markiert.
#[must_use]
pub fn paginate(section: &Section, settings: &Settings) -> Vec<Vec<usize>> {
    let n = section.photos.len();
    let pages = usize::from(section.pages).max(1);
    if n == 0 {
        return vec![Vec::new(); pages];
    }
    if n <= pages {
        let mut blocks: Vec<Vec<usize>> = (0..pages).map(|_| Vec::new()).collect();
        for (index, block) in blocks.iter_mut().take(n).enumerate() {
            block.push(index);
        }
        return blocks;
    }

    let weights: Vec<f64> = section
        .photos
        .iter()
        .map(|photo| photo.weight.ratio(settings).max(0.01))
        .collect();
    let total_weight: f64 = weights.iter().sum();
    let target = total_weight / pages as f64;
    let usable_area = usable_rect(settings, 1).area();

    // block_cost[start][end] für 0 <= start <= end <= n.
    let mut block_cost = vec![vec![0.0; n + 1]; n + 1];
    for (start, costs) in block_cost.iter_mut().enumerate().take(n) {
        let mut sum = 0.0;
        for end in start..n {
            sum += weights[end];
            let count = end - start + 1;
            let cost = if count > MAX_PHOTOS_PER_PAGE
                || usable_area / (count as f64) < settings.min_slot_mm * settings.min_slot_mm
            {
                INF
            } else {
                (sum - target).powi(2) + 0.05 * (count as f64 - n as f64 / pages as f64).powi(2)
            };
            costs[end + 1] = cost;
        }
    }
    let empty_cost = 250.0;

    let mut dp = vec![vec![INF; n + 1]; pages + 1];
    let mut choice = vec![vec![0_usize; n + 1]; pages + 1];
    dp[0][0] = 0.0;
    for page in 1..=pages {
        for used in 0..=n {
            if dp[page - 1][used] >= INF {
                continue;
            }
            let max_end = n.min(used + MAX_PHOTOS_PER_PAGE);
            for end in used..=max_end {
                let cost = if end == used {
                    empty_cost
                } else {
                    block_cost[used][end]
                };
                if cost >= INF {
                    continue;
                }
                let candidate = dp[page - 1][used] + cost;
                if candidate < dp[page][end] {
                    dp[page][end] = candidate;
                    choice[page][end] = used;
                }
            }
        }
    }

    if dp[pages][n] >= INF {
        // Fallback: gleichmäßig in Blöcke à maximal MAX_PHOTOS_PER_PAGE teaslen.
        let mut blocks: Vec<Vec<usize>> = (0..pages).map(|_| Vec::new()).collect();
        let mut index = 0;
        for block in &mut blocks {
            let take = MAX_PHOTOS_PER_PAGE.min(n - index);
            block.extend(index..index + take);
            index += take;
        }
        if index < n {
            blocks[pages - 1].extend(index..n);
        }
        return blocks;
    }

    let mut blocks = Vec::with_capacity(pages);
    let mut end = n;
    for page in (1..=pages).rev() {
        let start = choice[page][end];
        blocks.push((start..end).collect());
        end = start;
    }
    blocks.reverse();
    blocks
}

/// Stufe B: platziert die Fotos eines Einzelblatts.
#[must_use]
pub fn arrange_page(photos: &[Photo], settings: &Settings, page_index: u16) -> Vec<PlacedPhoto> {
    if photos.is_empty() {
        return Vec::new();
    }
    let usable = usable_rect(settings, page_index);

    let total_weight: f64 = photos
        .iter()
        .map(|photo| photo.weight.ratio(settings).max(0.01))
        .sum();
    let areas: Vec<f64> = photos
        .iter()
        .map(|photo| {
            let share = photo.weight.ratio(settings).max(0.01) / total_weight;
            share * usable.area() * FILL
        })
        .collect();
    // Kein Clamp: das native Seitenverhältnis ist unverletzlich (L1, G1.4).
    let aspects: Vec<f64> = photos.iter().map(Photo::aspect_ratio).collect();
    let raw_h: Vec<f64> = areas
        .iter()
        .zip(&aspects)
        .map(|(area, aspect)| (area / aspect).max(EPS).sqrt())
        .collect();
    let raw_w: Vec<f64> = raw_h
        .iter()
        .zip(&aspects)
        .map(|(height, aspect)| height * aspect)
        .collect();

    // Shelves: geordnete Zeilen, deren Breite die nutzbare Breite nicht überschreitet.
    let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
    let mut row_width = 0.0;
    for (index, &width) in raw_w.iter().enumerate() {
        let last_is_empty = rows.last().is_some_and(Vec::is_empty);
        let separator = if last_is_empty { 0.0 } else { settings.gap_mm };
        if !last_is_empty && row_width + separator + width > usable.w + EPS {
            rows.push(Vec::new());
            row_width = 0.0;
        }
        let separator = if rows.last().is_some_and(Vec::is_empty) {
            0.0
        } else {
            settings.gap_mm
        };
        if let Some(row) = rows.last_mut() {
            row.push(index);
        }
        row_width += separator + width;
    }

    let max_row_count = rows.iter().map(Vec::len).max().unwrap_or(1);
    let max_row_width = rows
        .iter()
        .map(|row| row.iter().map(|&i| raw_w[i]).sum::<f64>())
        .fold(0.0_f64, f64::max);
    let total_row_height: f64 = rows
        .iter()
        .map(|row| row.iter().map(|&i| raw_h[i]).fold(0.0_f64, f64::max))
        .sum();

    let gap = settings.gap_mm.max(0.0);
    let width_budget = usable.w - gap * (max_row_count.saturating_sub(1)) as f64;
    let height_budget = usable.h - gap * (rows.len().saturating_sub(1)) as f64;
    let scale_w = if max_row_width > EPS {
        width_budget / max_row_width
    } else {
        1.0
    };
    let scale_h = if total_row_height > EPS {
        height_budget / total_row_height
    } else {
        1.0
    };
    let scale = scale_w.min(scale_h).clamp(EPS, 1.0);

    let mut placed = Vec::with_capacity(photos.len());
    let mut y = usable.y;
    for row in &rows {
        let row_height = row.iter().map(|&i| raw_h[i]).fold(0.0_f64, f64::max) * scale;
        let mut x = usable.x;
        for &index in row {
            let width = raw_w[index] * scale;
            let height = raw_h[index] * scale;
            let rect = Rect::new(x, y + (row_height - height) / 2.0, width, height);
            placed.push(PlacedPhoto {
                photo_id: photos[index].id.clone(),
                rect_mm: rect,
            });
            x += width + gap;
        }
        y += row_height + gap;
    }
    placed
}

/// Nutzbares Rechteck eines Einzelblatts. Seite 1 ist eine rechte Seite
/// (Falz links), gerade Seiten sind linke Seiten (Falz rechts) — SPEC-08.
#[must_use]
pub fn usable_rect(settings: &Settings, page_index: u16) -> Rect {
    let margin = settings.margin_mm.max(0.0);
    let gutter = settings.gutter_mm.max(0.0);
    let mut x = margin;
    let mut width = settings.page_width_mm - 2.0 * margin;
    if page_index % 2 == 1 {
        x += gutter;
    }
    width -= gutter;
    let height = settings.page_height_mm - 2.0 * margin;
    Rect::new(x, margin, width.max(1.0), height.max(1.0))
}
