//! Pure Layout-Engine ohne IO: Stufe A = DP-Pagination, Stufe B = bündiges
//! Zeilen-Layout („Justified Rows", ein Zeilen-major-Slicing-Tree).
//!
//! Stufe B zerlegt die Nutzfläche in **Zeilen**: jede Zeile wird entlang der
//! Foto-Reihenfolge in Spalten geteilt und füllt die nutzbare Breite exakt
//! aus. Alle Fotos einer Zeile haben deshalb die **gleiche Höhe** und die
//! gleiche Ober-/Unterkante; zwischen Fotos und Zeilen liegt exakt `gap_mm`.
//! Wird eine Partition wegen der Blatthöhe gestaucht (`scale < 1`), behalten
//! die **Rahmen** ihre volle Breite und zeigen das Bild als zentrierten,
//! nicht-destruktiven `<cutout>`-Ausschnitt (`cover_crop_uv`, SPEC-11) — in dm
//! später verschiebbar. Es gibt **kein Strecken** und keine einseitige weiße
//! Restbreite mehr; die Bilddaten bleiben vollständig (AGENTS.md §2).
//!
//! Die Zeilen-Einteilung ist eine DP über die Anzahl der Zeilen: pro Zeile
//! wird die Abweichung von der Ziel-Zeilenhöhe minimiert. Die Gewichte
//! (`Settings.ratios`) gehen als **weiche Präferenz** in diese Kostenfunktion
//! ein (Gewichtssumme pro Zeile), nicht mehr als harte Flächen-Invariante.
//! In die Gesamtkosten jeder Zeilenanzahl geht zusätzlich der tatsächliche
//! Weißanteil **nach** der Stauchung ein (`1 − Füllgrad`, linear in `scale`):
//! eine Partition, deren natürliche Höhen die Blatthöhe stark überschreiten,
//! lässt sonst mehr Weiß, ohne dass die alten DP-Kosten das sahen. Die
//! Höhen-/Gewichtsbalance bleibt als Kostenterm erhalten (L1.7).
//!
//! Stufe A verteilt die Fotos per DP auf die Einzelblätter und richtet sich
//! am **tatsächlichen Füllgrad** der Blöcke aus (identische Berechnung wie
//! Stufe B), ergänzt um Balance von Gewichtssumme und Fotoanzahl.

use crate::kernel::{
    layout::{LayoutPlan, PageLayout, PlacedPhoto, Rect},
    model::{Book, Photo, Section, Settings},
};

/// Maximal akzeptable Anzahl Fotos pro Einzelblatt (PLAN.md Kapitel 3).
pub const MAX_PHOTOS_PER_PAGE: usize = 8;

const INF: f64 = f64::MAX / 4.0;
const EPS: f64 = 1e-9;
/// Stärke der weichen Gewichts-Präferenz in der Zeilen-DP (dimensionlos).
const WEIGHT_PREFERENCE: f64 = 0.35;
/// Zusatzstrafe für eine leere Seite (zusätzlich zu deren Weißfläche).
const EMPTY_PENALTY: f64 = 0.5;
/// Gewicht des tatsächlichen Weißanteils **nach** der Stauchung in den
/// Gesamtkosten einer Zeilenanzahl. Bewusst klein: die Höhen-/Gewichtsbalance
/// — und damit `Settings.ratios` (L1.7) — muss die Partition weiterhin
/// bestimmen; der Füllgrad soll nur nahezu gleich gute Partitionen zugunsten
/// weniger Stauchung entscheiden. Beide Terme sind dimensionslos.
const WHITE_LOSS_WEIGHT: f64 = 0.05;
/// Gewicht der Gewichtsbalance in der Seiten-DP (dimensionlos).
const BALANCE_WEIGHT: f64 = 0.10;
/// Gewicht der Fotoanzahl-Balance in der Seiten-DP (dimensionlos).
const COUNT_WEIGHT: f64 = 0.05;

/// Geometrie einer Seite: Seitenverhältnisse, Gewichte, Lückenmaß.
struct Geometry {
    aspects: Vec<f64>,
    /// `prefix_aspect[i]` = Summe der Aspekte von `0..i`.
    prefix_aspect: Vec<f64>,
    /// `prefix_weight[i]` = Summe der Gewichte von `0..i`.
    prefix_weight: Vec<f64>,
    gap: f64,
}

impl Geometry {
    fn new(photos: &[Photo], settings: &Settings) -> Self {
        let mut aspects = Vec::with_capacity(photos.len());
        let mut prefix_aspect = Vec::with_capacity(photos.len() + 1);
        let mut prefix_weight = Vec::with_capacity(photos.len() + 1);
        prefix_aspect.push(0.0);
        prefix_weight.push(0.0);
        let mut sum_aspect = 0.0;
        let mut sum_weight = 0.0;
        for photo in photos {
            let aspect = photo.aspect_ratio();
            aspects.push(if aspect.is_finite() && aspect > EPS {
                aspect
            } else {
                1.0
            });
            let weight = photo.weight.ratio(settings).max(0.01);
            sum_aspect += aspects[aspects.len() - 1];
            sum_weight += weight;
            prefix_aspect.push(sum_aspect);
            prefix_weight.push(sum_weight);
        }
        Self {
            aspects,
            prefix_aspect,
            prefix_weight,
            gap: settings.gap_mm.max(0.0),
        }
    }

    fn sum_aspect(&self, start: usize, end: usize) -> f64 {
        self.prefix_aspect[end] - self.prefix_aspect[start]
    }

    fn sum_weight(&self, start: usize, end: usize) -> f64 {
        self.prefix_weight[end] - self.prefix_weight[start]
    }
}

/// Eine Zeile: zusammenhängender Foto-Bereich und ihre gemeinsame Höhe.
#[derive(Clone, Copy)]
struct Row {
    start: usize,
    end: usize,
    height: f64,
}

/// Gemeinsame Stauchung und verbleibende Höhe einer Partition.
#[derive(Clone, Copy)]
struct Fit {
    scale: f64,
    extra: f64,
}

impl Fit {
    fn new(geo: &Geometry, usable: Rect, rows: &[Row]) -> Self {
        let sum_height: f64 = rows.iter().map(|row| row.height).sum();
        let available_height = usable.h - geo.gap * (rows.len().saturating_sub(1) as f64);
        let scale = (available_height / sum_height.max(EPS)).min(1.0);
        let extra = (available_height - sum_height * scale).max(0.0) / (rows.len() as f64);
        Self { scale, extra }
    }
}

/// Belegte **Rahmen**-Fläche einer Partition nach der Stauchung. Jede Zeile
/// füllt ihre nutzbare Breite vollständig (Rahmen = Slot-Breite × Höhe), daher
/// geht der gemeinsame Faktor `scale` nur **linear** ein — der sichtbare
/// Bildausschnitt wird über `cover_crop_uv` angepasst, nicht die Fläche
/// verkleinert.
fn covered_area(geo: &Geometry, usable: Rect, rows: &[Row], scale: f64) -> f64 {
    rows.iter()
        .map(|row| {
            let count = row.end - row.start;
            let slot_width = usable.w - geo.gap * (count.saturating_sub(1) as f64);
            slot_width * row.height * scale
        })
        .sum()
}

/// Höhe, bei der die Zeile die verfügbare Breite exakt füllt. Bei sehr
/// schmalen Hochformaten wird auf die Blatthöhe geklemmt; `place_rows`
/// füllt die Breite dennoch vollständig mit Rahmen und zeigt einen
/// zentrierten `<cutout>`-Ausschnitt (SPEC-11) statt zu strecken.
fn row_height(geo: &Geometry, usable: Rect, start: usize, end: usize) -> f64 {
    let count = end - start;
    let available_w = usable.w - geo.gap * (count.saturating_sub(1)) as f64;
    let sum_aspect = geo.sum_aspect(start, end);
    if count == 0 || available_w <= EPS || sum_aspect <= EPS {
        return 0.0;
    }
    (available_w / sum_aspect).min(usable.h).max(0.0)
}

/// Beste Einteilung in genau `rows` Zeilen. Kosten pro Zeile: Abweichung von
/// der Ziel-Zeilenhöhe plus die weiche Gewichts-Präferenz. Beides ist
/// dimensionslos normiert und damit über Zeilen verschiedener Größe
/// vergleichbar. Der zurückgegebene Gesamtwert enthält zusätzlich den
/// Weißanteil nach Stauchung (siehe unten).
fn best_partition(geo: &Geometry, usable: Rect, rows: usize) -> Option<(f64, Vec<Row>)> {
    let count = geo.aspects.len();
    if rows == 0 || rows > count {
        return None;
    }
    let target_height = (usable.h - geo.gap * (rows.saturating_sub(1)) as f64) / rows as f64;
    let target_weight = geo.sum_weight(0, count) / rows as f64;
    if target_height <= EPS || target_weight <= EPS {
        return None;
    }

    let mut costs = vec![vec![INF; count + 1]; rows + 1];
    let mut choice = vec![vec![0_usize; count + 1]; rows + 1];
    costs[0][0] = 0.0;
    for row_index in 1..=rows {
        let (before, after) = costs.split_at_mut(row_index);
        let previous = &before[row_index - 1];
        let current = &mut after[0];
        for (end, cell) in current.iter_mut().enumerate().take(count + 1).skip(1) {
            let mut best = INF;
            let mut best_start = 0;
            for (start, &previous_cost) in previous.iter().enumerate().take(end) {
                let length = end - start;
                if previous_cost >= INF
                    || length == 0
                    || length > MAX_PHOTOS_PER_PAGE
                    || count - end < rows - row_index
                {
                    continue;
                }
                let height = row_height(geo, usable, start, end);
                if height <= EPS {
                    continue;
                }
                let height_error = (height - target_height) / target_height;
                let weight_error = (geo.sum_weight(start, end) - target_weight) / target_weight;
                let cost =
                    height_error * height_error + WEIGHT_PREFERENCE * weight_error * weight_error;
                let candidate = previous_cost + cost;
                if candidate < best {
                    best = candidate;
                    best_start = start;
                }
            }
            *cell = best;
            choice[row_index][end] = best_start;
        }
    }
    if costs[rows][count] >= INF {
        return None;
    }

    let mut partition = Vec::with_capacity(rows);
    let mut end = count;
    for row_index in (1..=rows).rev() {
        let start = choice[row_index][end];
        partition.push(Row {
            start,
            end,
            height: row_height(geo, usable, start, end),
        });
        end = start;
    }
    partition.reverse();
    // Gesamtkosten = Höhen-/Gewichtsbalance + **tatsächlicher Weißanteil
    // nach der Stauchung**. Ohne diesen Term bevorzugt die DP Partitionen,
    // deren Naturhöhen die Blatthöhe überschreiten: `scale < 1` lässt dann
    // mehr Weiß (linear), ohne dass die alten Kosten das anzeigen. Beide
    // Terme sind dimensionslos; die Ratios bleiben als Kostenterm wirksam
    // (L1.7).
    let fit = Fit::new(geo, usable, &partition);
    let fill =
        (covered_area(geo, usable, &partition, fit.scale) / usable.area().max(EPS)).clamp(0.0, 1.0);
    Some((
        costs[rows][count] + WHITE_LOSS_WEIGHT * (1.0 - fill),
        partition,
    ))
}

/// Wählt die Zeilenanzahl mit den geringsten Gesamtkosten. Diese enthalten
/// seit der Stauchungs-Korrektur den **tatsächlichen Weißanteil nach der
/// Stauchung** (siehe `best_partition`), nicht nur die Höhen-/Gewichtsbalance.
/// Deterministisch: bei Gleichstand gewinnt die kleinere Zeilenanzahl.
fn justify(geo: &Geometry, usable: Rect) -> Vec<Row> {
    let count = geo.aspects.len();
    let mut best: Option<(f64, Vec<Row>)> = None;
    for rows in 1..=count {
        if let Some((cost, partition)) = best_partition(geo, usable, rows) {
            if best
                .as_ref()
                .is_none_or(|(best_cost, _)| cost < *best_cost - EPS)
            {
                best = Some((cost, partition));
            }
        }
    }
    best.map_or_else(Vec::new, |(_, partition)| partition)
}

/// Platzierung: Zeilen bündig links, Fotos einer Zeile auf gemeinsamer
/// Ober-/Unterkante. Verbleibende Höhe wird gleichmäßig als weißer Rand auf
/// die Zeilen-Slots verteilt. Jede Zeile füllt die nutzbare **Breite**
/// vollständig: die Rahmen werden proportional zu den nativen
/// Seitenverhältnissen auf die Slot-Breite verteilt. Weicht das
/// Rahmen-Verhältnis dadurch vom Bild ab, zeigt `cover_crop_uv` (SPEC-11)
/// einen zentrierten, nicht-destruktiven Ausschnitt — kein Strecken, keine
/// einseitige weiße Restbreite, Füllgrad maximal.
fn place_rows(geo: &Geometry, usable: Rect, photos: &[Photo], rows: &[Row]) -> Vec<PlacedPhoto> {
    if rows.is_empty() {
        return Vec::new();
    }
    let fit = Fit::new(geo, usable, rows);

    let mut placed = Vec::with_capacity(photos.len());
    let mut y = usable.y;
    for row in rows {
        let height = row.height * fit.scale;
        let slot_height = height + fit.extra;
        let count = row.end - row.start;
        let slot_width = usable.w - geo.gap * (count.saturating_sub(1) as f64);
        let sum_aspect = geo.sum_aspect(row.start, row.end);
        let mut x = usable.x;
        for (index, photo) in photos.iter().enumerate().take(row.end).skip(row.start) {
            let width = if sum_aspect > EPS {
                slot_width * geo.aspects[index] / sum_aspect
            } else {
                slot_width / (count as f64)
            };
            placed.push(PlacedPhoto {
                photo_id: photo.id.clone(),
                rect_mm: Rect::new(x, y + fit.extra / 2.0, width, height),
            });
            x += width + geo.gap;
        }
        y += slot_height + geo.gap;
    }
    placed
}

fn total_area(placed: &[PlacedPhoto]) -> f64 {
    placed.iter().map(|photo| photo.rect_mm.area()).sum()
}

/// Füllgrad-Schätzer für Stufe A: dieselbe Berechnung wie Stufe B.
fn estimate_fill(photos: &[Photo], settings: &Settings) -> f64 {
    let usable = usable_rect(settings, 1);
    if usable.area() <= EPS {
        return 0.0;
    }
    let geo = Geometry::new(photos, settings);
    let rows = justify(&geo, usable);
    let placed = place_rows(&geo, usable, photos, &rows);
    (total_area(&placed) / usable.area()).clamp(0.0, 1.0)
}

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

/// Stufe A: zerlegt die geordneten Fotos in zusammenhängende Blöcke.
///
/// Ein Block pro Einzelblatt. Die DP minimiert die Weißfläche (Füllgrad) bei
/// gleichzeitiger Balance von Gewichtssumme und Fotoanzahl. Leere Blöcke sind
/// Padding.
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
    let target = (total_weight / pages as f64).max(EPS);
    let average_count = n as f64 / pages as f64;
    let usable_area = usable_rect(settings, 1).area();

    // block_cost[start][end] für 0 <= start < end <= n (end exklusiv).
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
                let fill = estimate_fill(&section.photos[start..=end], settings);
                (1.0 - fill)
                    + BALANCE_WEIGHT * ((sum - target) / target).powi(2)
                    + COUNT_WEIGHT * (count as f64 - average_count).powi(2)
            };
            costs[end + 1] = cost;
        }
    }
    let empty_cost = 1.0 + EMPTY_PENALTY;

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
        // Fallback: gleichmäßig in Blöcke à maximal MAX_PHOTOS_PER_PAGE teilen.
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

/// Stufe B: ordnet die Fotos eines Einzelblatts in bündigen, breitenfüllenden
/// Zeilen an (natürliche Seitenverhältnisse, exakte `gap_mm`).
#[must_use]
pub fn arrange_page(photos: &[Photo], settings: &Settings, page_index: u16) -> Vec<PlacedPhoto> {
    if photos.is_empty() {
        return Vec::new();
    }
    let usable = usable_rect(settings, page_index);
    let geo = Geometry::new(photos, settings);
    let rows = justify(&geo, usable);
    place_rows(&geo, usable, photos, &rows)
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
