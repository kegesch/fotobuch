//! Pure Layout-Engine ohne IO: Stufe A = DP-Pagination, Stufe B = bündiges
//! Zeilen-Layout („Justified Rows", ein Zeilen-major-Slicing-Tree).
//!
//! **Priorität (Beschluss 2026-12-03):** Das `Weight` ist der **primäre
//! Flächenschlüssel**. **Pro Einzelblatt** erhält jeder Rahmen — unabhängig
//! von seiner Position und vom nativen Seitenverhältnis — eine Fläche
//! proportional zu `Settings.ratios` (Groß ≈ 5× Klein). Die Reihenfolge der
//! Fotos wirkt nur noch **weich**: als grobe Seitenzuordnung (zusammenhängende
//! Blöcke in Stufe A) und als Tie-Break innerhalb gleicher Gewichte (stabile
//! Sortierung in Stufe B). Ein Bild weit nach hinten schieben ⇒ andere Seite
//! der Sektion; feines Verschieben innerhalb einer Seite ändert die Größe nicht.
//! (Ein Blatt mit nur einem Foto füllt es vollständig — L1.10 —, unabhängig
//! vom Gewicht; die Proportionalität gilt innerhalb einer Seite, nicht über
//! Seiten hinweg. Stufe A balanciert die Gewichtssummen, damit gleich schwere
//! Fotos auf verschiedenen Seiten ähnlich groß werden.)
//!
//! Stufe B zerlegt die Nutzfläche in **Zeilen**. Die Höhe einer Zeile ist
//! proportional zur **Gewichtssumme** ihrer Fotos, die Breite eines Rahmens
//! innerhalb der Zeile proportional zu seinem **einzelnen** Gewicht. Damit
//! gilt für die Rahmenfläche `A_i = W_zeile · H_verfügbar · w_i / Σw` — also
//! proportional zum Gewicht, bis auf den kleinen Lückenanteil `W_zeile`.
//! Jede Zeile füllt die nutzbare Breite exakt, alle ihre Rahmen teilen Höhe
//! und Ober-/Unterkante, zwischen Fotos und Zeilen liegt exakt `gap_mm`.
//! Weicht das Rahmen-Verhältnis vom Bild ab, setzt `cover_crop_uv`
//! (SPEC-11/19) einen zentrierten, **nicht-destruktiven** `<cutout>`-Viewport:
//! kein Strecken, keine einseitige weiße Restbreite, Bilddaten vollständig
//! (AGENTS.md §2).
//!
//! Welche Fotos eine Zeile teilen, entscheidet eine DP über die Zeilenanzahl:
//! minimiert wird die Abweichung des Rahmen-Seitenverhältnisses vom nativen
//! Bildverhältnis (möglichst wenig Crop), bei Mindestbreite `min_slot_mm`
//! pro Rahmen. Das gruppiert ähnliche Größen, ohne die Flächenzuordnung
//! anzutasten. Deterministisch, kein GA/RNG.
//!
//! Stufe A verteilt die geordneten Fotos als zusammenhängende Blöcke auf die
//! Einzelblätter und balanciert dabei die **Gewichtssumme** (nicht die
//! Fotoanzahl): ein „Groß"-Foto braucht mehr Flächenbudget als ein „Klein".
//! Der tatsächliche Füllgrad (identisch zu Stufe B berechnet) bleibt als
//! Kostenterm erhalten; leere Seiten werden zusätzlich bestraft.

use crate::kernel::{
    layout::{spread_indices, LayoutPlan, PageLayout, PlacedPhoto, Rect, SpanPlacement},
    model::{Book, Photo, PhotoId, Section, Settings},
};

/// Maximal akzeptable Anzahl Fotos pro Einzelblatt (PLAN.md Kapitel 3).
pub const MAX_PHOTOS_PER_PAGE: usize = 8;

const INF: f64 = f64::MAX / 4.0;
const EPS: f64 = 1e-9;
/// Gewicht des Weißanteils in den Gesamtkosten einer Zeilenanzahl. Bewusst
/// klein: die Crop-Balance bestimmt die Partition, der Füllgrad entscheidet
/// nur nahezu gleich gute Partitionen zugunsten weniger Lücken.
const WHITE_LOSS_WEIGHT: f64 = 0.05;
/// Zusatzstrafe für eine leere Seite (zusätzlich zu deren Weißfläche).
const EMPTY_PENALTY: f64 = 0.5;
/// Gewicht der Gewichtssummen-Balance in der Seiten-DP. Dies ist der
/// **Hauptterm** von Stufe A (Beschluss 2026-12-03): Größe vor Reihenfolge.
const BALANCE_WEIGHT: f64 = 1.0;

/// Geometrie einer Seite: native Seitenverhältnisse, Gewichte, Lückenmaß.
struct Geometry {
    /// Native Bild-Seitenverhältnisse (nur für die Crop-Kosten, nicht für
    /// die Flächenaufteilung — die folgt ausschließlich den Gewichten).
    aspects: Vec<f64>,
    /// `weights[i]` = konfigurierte Flächen-Ratio des i-ten Fotos.
    weights: Vec<f64>,
    /// `prefix_weight[i]` = Summe der Gewichte von `0..i`.
    prefix_weight: Vec<f64>,
    total_weight: f64,
    gap: f64,
    min_slot: f64,
}

impl Geometry {
    fn new(photos: &[Photo], settings: &Settings) -> Self {
        let mut aspects = Vec::with_capacity(photos.len());
        let mut weights = Vec::with_capacity(photos.len());
        let mut prefix_weight = Vec::with_capacity(photos.len() + 1);
        prefix_weight.push(0.0);
        let mut sum = 0.0;
        for photo in photos {
            let aspect = photo.aspect_ratio();
            aspects.push(if aspect.is_finite() && aspect > EPS {
                aspect
            } else {
                1.0
            });
            let weight = photo.weight.ratio(settings).max(0.01);
            weights.push(weight);
            sum += weight;
            prefix_weight.push(sum);
        }
        Self {
            aspects,
            weights,
            prefix_weight,
            total_weight: sum,
            gap: settings.gap_mm.max(0.0),
            min_slot: settings.min_slot_mm.max(0.0),
        }
    }

    fn sum_weight(&self, start: usize, end: usize) -> f64 {
        self.prefix_weight[end] - self.prefix_weight[start]
    }
}

/// Eine Zeile: zusammenhängender Bereich der (gewichts-sortierten) Fotos.
#[derive(Clone, Copy)]
struct Row {
    start: usize,
    end: usize,
}

/// Nutzbare Breite einer Zeile nach Abzug der inneren Lücken.
fn row_width(geo: &Geometry, usable: Rect, row: Row) -> f64 {
    let count = row.end - row.start;
    usable.w - geo.gap * (count.saturating_sub(1) as f64)
}

/// Höhe einer Zeile: proportional zur **Gewichtssumme** der Zeile. Die
/// Summe aller Zeilenhöhen ist exakt `available_height`.
fn row_height(geo: &Geometry, available_height: f64, row: Row) -> f64 {
    let sum = geo.sum_weight(row.start, row.end);
    available_height * sum / geo.total_weight.max(EPS)
}

/// Verfügbare Höhe nach Abzug der Lücken zwischen den Zeilen.
fn available_height(geo: &Geometry, usable: Rect, rows: usize) -> f64 {
    usable.h - geo.gap * (rows.saturating_sub(1) as f64)
}

/// Kosten einer Zeile: quadratische Abweichung des Rahmen-Seitenverhältnisses
/// vom nativen Bildverhältnis (logarithmisch ⇒ zu breit / zu schmal wirken
/// symmetrisch). `None` ⇒ Zeile unzulässig, weil ein Rahmen schmaler als
/// `min_slot_mm` würde (AGENTS.md §8: „Sehr klein" darf ~2 cm klein werden,
/// aber kein Unsinn). Die Summe über alle Zeilen ist unabhängig von der
/// Zeilenanzahl, weil jedes Foto genau einen Beitrag liefert.
fn row_cost(geo: &Geometry, usable: Rect, height: f64, row: Row, min_slot: f64) -> Option<f64> {
    let count = row.end - row.start;
    if count == 0 || count > MAX_PHOTOS_PER_PAGE {
        return None;
    }
    let width = row_width(geo, usable, row);
    let sum = geo.sum_weight(row.start, row.end);
    let row_h = row_height(geo, height, row);
    if width <= EPS || sum <= EPS || row_h <= EPS {
        return None;
    }
    let mut cost = 0.0;
    for index in row.start..row.end {
        let frame_width = width * geo.weights[index] / sum;
        if frame_width < min_slot {
            return None;
        }
        let frame_aspect = frame_width / row_h;
        let deviation = (frame_aspect / geo.aspects[index]).ln();
        cost += deviation * deviation;
    }
    Some(cost)
}

/// Belegte **Rahmen**-Fläche einer Partition: jede Zeile füllt ihre Breite
/// `W_zeile` vollständig, alle ihre Rahmen haben Höhe `row_height`.
fn covered_area(geo: &Geometry, usable: Rect, rows: &[Row], height: f64) -> f64 {
    rows.iter()
        .map(|row| row_width(geo, usable, *row) * row_height(geo, height, *row))
        .sum()
}

/// Beste Einteilung in genau `rows` Zeilen bei gegebener Mindestbreite.
/// Gesamtkosten = Crop-Balance (normiert auf die Fotoanzahl) + Weißanteil.
fn best_partition(
    geo: &Geometry,
    usable: Rect,
    rows: usize,
    min_slot: f64,
) -> Option<(f64, Vec<Row>)> {
    let count = geo.weights.len();
    if rows == 0 || rows > count {
        return None;
    }
    let height = available_height(geo, usable, rows);
    if height <= EPS {
        return None;
    }

    let mut costs = vec![vec![INF; count + 1]; rows + 1];
    let mut choice = vec![vec![0_usize; count + 1]; rows + 1];
    costs[0][0] = 0.0;
    for row_index in 1..=rows {
        let (before, after) = costs.split_at_mut(row_index);
        let previous = &before[row_index - 1];
        let current = &mut after[0];
        for end in 1..=count {
            // Genug Fotos für die verbleibenden Zeilen übrig lassen.
            if count - end < rows - row_index {
                continue;
            }
            let mut best = INF;
            let mut best_start = 0;
            for (start, &previous_cost) in previous.iter().enumerate().take(end) {
                if previous_cost >= INF {
                    continue;
                }
                if let Some(cost) = row_cost(geo, usable, height, Row { start, end }, min_slot) {
                    let candidate = previous_cost + cost;
                    if candidate < best {
                        best = candidate;
                        best_start = start;
                    }
                }
            }
            current[end] = best;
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
        partition.push(Row { start, end });
        end = start;
    }
    partition.reverse();

    let fill =
        (covered_area(geo, usable, &partition, height) / usable.area().max(EPS)).clamp(0.0, 1.0);
    Some((
        costs[rows][count] / (count as f64) + WHITE_LOSS_WEIGHT * (1.0 - fill),
        partition,
    ))
}

/// Wählt die Zeilenanzahl mit den geringsten Gesamtkosten. Bei Gleichstand
/// gewinnt die kleinere Zeilenanzahl (deterministisch, kein RNG).
fn best_over_row_counts(geo: &Geometry, usable: Rect, min_slot: f64) -> Option<Vec<Row>> {
    let count = geo.weights.len();
    let mut best: Option<(f64, Vec<Row>)> = None;
    for rows in 1..=count {
        if let Some((cost, partition)) = best_partition(geo, usable, rows, min_slot) {
            if best
                .as_ref()
                .is_none_or(|(best_cost, _)| cost < *best_cost - EPS)
            {
                best = Some((cost, partition));
            }
        }
    }
    best.map(|(_, partition)| partition)
}

/// Fallback-Reihenfolge: zunächst mit `min_slot_mm`, dann ohne die
/// Mindestbreite (nur für pathologische Settings), zuletzt eine einzige
/// Zeile. So bleibt der Plan auch bei extremen Lücken wohldefiniert.
fn justify(geo: &Geometry, usable: Rect) -> Vec<Row> {
    let count = geo.weights.len();
    best_over_row_counts(geo, usable, geo.min_slot)
        .or_else(|| best_over_row_counts(geo, usable, 0.0))
        .unwrap_or_else(|| {
            vec![Row {
                start: 0,
                end: count,
            }]
        })
}

/// Platzierung: Zeilen bündig links, Fotos einer Zeile auf gemeinsamer
/// Ober-/Unterkante. Die Breite folgt dem **Gewicht**, nicht dem nativen
/// Seitenverhältnis; `cover_crop_uv` (SPEC-11) zeigt dazu den zentrierten,
/// nicht-destruktiven Ausschnitt. Kein Strecken, keine Restbreite.
fn place_rows(geo: &Geometry, usable: Rect, photos: &[Photo], rows: &[Row]) -> Vec<PlacedPhoto> {
    if rows.is_empty() {
        return Vec::new();
    }
    let height = available_height(geo, usable, rows.len()).max(EPS);
    let mut placed = Vec::with_capacity(photos.len());
    let mut y = usable.y;
    for row in rows {
        let width = row_width(geo, usable, *row).max(EPS);
        let sum = geo.sum_weight(row.start, row.end).max(EPS);
        let row_h = row_height(geo, height, *row).max(EPS);
        let mut x = usable.x;
        for (index, photo) in photos.iter().enumerate().take(row.end).skip(row.start) {
            let frame_width = width * geo.weights[index] / sum;
            placed.push(PlacedPhoto {
                photo_id: photo.id.clone(),
                rect_mm: Rect::new(x, y, frame_width, row_h),
            });
            x += frame_width + geo.gap;
        }
        y += row_h + geo.gap;
    }
    placed
}

/// Ein vollständig angeordnetes Rechteck: weiche Reihenfolge (stabil nach
/// Gewicht absteigend), dann Zeilen-DP und Platzierung. Stufe A und Stufe B
/// benutzen **dieselbe** Funktion, damit der Füllgrad-Schätzer exakt ist.
/// `usable` ist ein explizites mm-Rechteck — so belegt ein Spread-Blatt auch
/// nur die Regionen rund um das mittige Bild (M4).
fn layout_in_rect(photos: &[Photo], settings: &Settings, usable: Rect) -> Vec<PlacedPhoto> {
    if photos.is_empty() || usable.w <= 0.0 || usable.h <= 0.0 {
        return Vec::new();
    }
    // Weiche Reihenfolge: `sort_by` ist stabil ⇒ die Ursprungsreihenfolge
    // bleibt als Tie-Break innerhalb gleicher Gewichte erhalten. Die grobe
    // Seitenzuordnung kommt aus den zusammenhängenden Blöcken der Stufe A.
    let mut ordered = photos.to_vec();
    ordered.sort_by(|a, b| {
        b.weight
            .ratio(settings)
            .total_cmp(&a.weight.ratio(settings))
    });
    let geo = Geometry::new(&ordered, settings);
    let rows = justify(&geo, usable);
    place_rows(&geo, usable, &ordered, &rows)
}

/// Ein vollständig angeordnetes Einzelblatt (Nutzfläche aus `page_index`).
fn layout_page(photos: &[Photo], settings: &Settings, page_index: u16) -> Vec<PlacedPhoto> {
    layout_in_rect(photos, settings, usable_rect(settings, page_index))
}

/// Das spannende Bild behält eine **normale** Höhe (max. 50 % der Nutzfläche);
/// ober-/unterhalb bleiben mind. 8 mm für die übrigen Fotos. Die Breite folgt
/// der nativen Aspect Ratio: ein 4:3-Foto bleibt 4:3 und liegt mittig über der
/// Falz, ein Panorama wird entsprechend breiter. Mindestens 1/4 Seitenbreite
/// (damit es sichtbar über die Falz ragt), höchstens die Spread-Nutzbreite.
const BAND_HEIGHT_FRACTION: f64 = 0.50;
const BAND_MIN_REGION_MM: f64 = 8.0;
const BAND_MIN_WIDTH_FRACTION: f64 = 0.25;

/// Geometrie des spannenden Bildes in **Spread-Koordinaten** (M4): horizontal
/// auf der Falz (`x = page_width_mm`) zentriert, vertikal zentriert. Die Breite
/// ergibt sich aus `Höhe × native Aspect Ratio` — kein Vollbreit-Zwang.
/// `None` ⇒ kein Platz (pathologische Lücken) ⇒ Foto wird normal einsortiert.
fn band_geometry(photo: &Photo, settings: &Settings) -> Option<Rect> {
    let margin = settings.margin_mm.max(0.0);
    let gap = settings.gap_mm.max(0.0);
    let page_w = settings.page_width_mm.max(1.0);
    let usable_h = (settings.page_height_mm - 2.0 * margin).max(1.0);
    let max_w = (2.0 * page_w - 2.0 * margin).max(1.0);
    let min_w = (page_w * BAND_MIN_WIDTH_FRACTION).min(max_w);

    let room = usable_h - 2.0 * gap - 2.0 * BAND_MIN_REGION_MM;
    let band_h = (usable_h * BAND_HEIGHT_FRACTION).min(room);
    if band_h <= 0.0 {
        return None;
    }
    let aspect = photo.aspect_ratio();
    let aspect = if aspect.is_finite() && aspect > EPS {
        aspect
    } else {
        1.0
    };
    let band_w = (band_h * aspect).clamp(min_w, max_w);
    // Zentrierung auf der Falz garantiert x < W < right().
    let band_x = page_w - band_w / 2.0;
    let band_y = margin + (usable_h - band_h) / 2.0;
    Some(Rect::new(band_x, band_y, band_w, band_h))
}

/// Legt die Fotos eines Spread-Blatts **rund um** das mittige Bild an (M4,
/// Nutzerbeschluss 2026-12-04): oben, unten **und links/rechts daneben**.
/// `band` liegt in **Spread-Koordinaten**; für die Regionen wird es in die
/// Seitenkoordinaten der jeweiligen Blatthälfte projiziert. Jede Region ist
/// ein Rechteck, das das Bild mit `gap_mm` Abstand ausspart; `layout_in_rect`
/// füllt sie gewichtsproportional. Die Fotos werden so verteilt, dass die
/// Gewichtsdichte (Gewicht/Fläche) in allen Regionen ähnlich bleibt — die
/// großen Seiten-Regionen neben dem Bild werden dadurch bevorzugt befüllt.
fn layout_around_band(
    photos: &[Photo],
    settings: &Settings,
    page_index: u16,
    band: Rect,
) -> Vec<PlacedPhoto> {
    let usable = usable_rect(settings, page_index);
    let gap = settings.gap_mm.max(0.0);
    let page_w = settings.page_width_mm.max(1.0);
    let band_bottom = band.bottom();

    // Obere / untere Region über die volle Nutzbreite.
    let top = Rect::new(
        usable.x,
        usable.y,
        usable.w,
        (band.y - usable.y - gap).max(0.0),
    );
    let bottom = Rect::new(
        usable.x,
        band_bottom + gap,
        usable.w,
        (usable.bottom() - (band_bottom + gap)).max(0.0),
    );

    // Horizontale Projektion des Bandes in **Seitenkoordinaten**. Linkes
    // Blatt (gerade globale Seitenzahl): spread-x == seiten-x, das Bild
    // reicht bis zur Falz x = W. Rechtes Blatt: spread-x = W + seiten-x, das
    // Bild beginnt an der Falz (seiten-x = 0). Die Falz-Seite des Bildes
    // liegt damit immer am Blattrand ⇒ je Blatt höchstens eine Seiten-Region.
    let (band_lo, band_hi) = if page_index % 2 == 0 {
        (band.x, page_w)
    } else {
        (0.0, band.right() - page_w)
    };
    let lo = band_lo.max(usable.x);
    let hi = band_hi.min(usable.right());

    // Mittelzeile: links und rechts des Bildes bleibt freier Platz.
    let mut middle: Vec<Rect> = Vec::with_capacity(2);
    if hi <= lo + EPS {
        // Bild berührt die Nutzfläche in der Mittelzeile nicht ⇒ ganze Zeile frei.
        let full = Rect::new(usable.x, band.y, usable.w, band.h);
        if full.h > 1.0 {
            middle.push(full);
        }
    } else {
        let left = Rect::new(usable.x, band.y, (lo - usable.x - gap).max(0.0), band.h);
        let right = Rect::new(
            hi + gap,
            band.y,
            (usable.right() - (hi + gap)).max(0.0),
            band.h,
        );
        if left.w > 1.0 {
            middle.push(left);
        }
        if right.w > 1.0 {
            middle.push(right);
        }
    }

    // Reihenfolge steuert den Gleichstand der Greedy-Verteilung: linkes Blatt
    // belegt zuerst die obere, rechtes zuerst die untere Zeile. Bei wenigen
    // Fotos bleibt so nicht auf **beiden** Blättern dieselbe Zeile leer —
    // die Doppelseite trägt dann oben und unten Fotos.
    let (first_row, last_row) = if page_index % 2 == 0 {
        (top, bottom)
    } else {
        (bottom, top)
    };
    let mut regions: Vec<Rect> = Vec::with_capacity(4);
    if first_row.h > 1.0 {
        regions.push(first_row);
    }
    regions.extend(middle);
    if last_row.h > 1.0 {
        regions.push(last_row);
    }
    if regions.is_empty() {
        // Pathologische Settings: keine Region belegbar ⇒ Fotos trotzdem
        // platzieren (kein Verlust), notfalls über dem Bild.
        return layout_in_rect(photos, settings, usable);
    }

    // Gewichtsabsteigend (stabil) ⇒ L1.5 bleibt nach dem Sortieren erfüllt.
    let mut ordered = photos.to_vec();
    ordered.sort_by(|a, b| {
        b.weight
            .ratio(settings)
            .total_cmp(&a.weight.ratio(settings))
    });

    // Greedy: jedes Foto in die Region mit der kleinsten resultierenden
    // Gewichtsdichte. Große Regionen (neben dem Bild) werden so zuerst
    // belegt — genau der Platz, der vorher weiß blieb.
    let mut buckets: Vec<Vec<Photo>> = (0..regions.len()).map(|_| Vec::new()).collect();
    let mut loads = vec![0.0_f64; regions.len()];
    for photo in &ordered {
        let weight = photo.weight.ratio(settings).max(0.01);
        let mut best = 0_usize;
        let mut best_density = f64::INFINITY;
        for (index, region) in regions.iter().enumerate() {
            let density = (loads[index] + weight) / region.area().max(EPS);
            if density < best_density - EPS {
                best_density = density;
                best = index;
            }
        }
        loads[best] += weight;
        buckets[best].push(photo.clone());
    }

    // Regionen einzeln anordnen, danach global nach Gewicht sortieren
    // (Rang = Position in `ordered`) ⇒ `page.areas` bleibt fallend sortiert.
    let mut placed: Vec<PlacedPhoto> = Vec::with_capacity(ordered.len());
    for (region, bucket) in regions.iter().zip(&buckets) {
        placed.extend(layout_in_rect(bucket, settings, *region));
    }
    let rank = |id: &PhotoId| -> usize {
        ordered
            .iter()
            .position(|photo| &photo.id == id)
            .unwrap_or(usize::MAX)
    };
    let mut ranked: Vec<(usize, PlacedPhoto)> = placed
        .into_iter()
        .map(|area| (rank(&area.photo_id), area))
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, area)| area).collect()
}

/// Gehören **beide** Hälften eines Spreads zur Sektion `section`?
fn spread_both_in(
    spreads: &[(Option<usize>, Option<usize>)],
    section_of_page: &[usize],
    spread_index: usize,
    section: usize,
) -> bool {
    let (left, right) = spreads[spread_index];
    left.is_some_and(|page| section_of_page[page] == section)
        && right.is_some_and(|page| section_of_page[page] == section)
}

/// Gehört **mindestens eine** Hälfte eines Spreads zur Sektion `section`?
fn spread_any_in(
    spreads: &[(Option<usize>, Option<usize>)],
    section_of_page: &[usize],
    spread_index: usize,
    section: usize,
) -> bool {
    let (left, right) = spreads[spread_index];
    left.is_some_and(|page| section_of_page[page] == section)
        || right.is_some_and(|page| section_of_page[page] == section)
}

/// Erzeugt den vollständigen `LayoutPlan` für ein Buch.
///
/// Seiten werden **global** (1-basiert über alle Sektionen) nummeriert — die
/// Gutter-Seite (`usable_rect`, SPEC-08) und die Spread-Paarung
/// (`spread_indices`) müssen dieselbe Zählung verwenden, sonst sitzt die Falz
/// an Sektionsgrenzen falsch. Markierte Fotos (`Photo.span`) liegen als Bild
/// über der Falz einer Doppelseite (M4); die übrigen Fotos der beiden Blätter
/// füllen den Platz rundherum (oben, unten, links/rechts daneben). Die
/// Geometrie steht in `LayoutPlan.spans` (Spread-Koordinaten, AGENTS.md §3.5).
#[must_use]
pub fn solve(book: &Book) -> LayoutPlan {
    let settings = &book.settings;
    let page_count: usize = book
        .sections
        .iter()
        .map(|section| usize::from(section.pages))
        .sum();
    if page_count == 0 {
        return LayoutPlan::default();
    }

    // Globaler Seitenindex -> Sektion.
    let mut section_of_page: Vec<usize> = Vec::with_capacity(page_count);
    for (section_index, section) in book.sections.iter().enumerate() {
        for _ in 0..section.pages {
            section_of_page.push(section_index);
        }
    }
    let spreads = spread_indices(page_count);

    // Als „spannend" markierte Fotos in Buchreihenfolge.
    let mut span_photos: Vec<(usize, Photo)> = Vec::new();
    for (section_index, section) in book.sections.iter().enumerate() {
        for photo in &section.photos {
            if photo.span {
                span_photos.push((section_index, photo.clone()));
            }
        }
    }

    // Volle Spreads (linke + rechte Hälfte) in globaler Reihenfolge.
    let full_spreads: Vec<usize> = spreads
        .iter()
        .enumerate()
        .filter(|(_, (left, right))| left.is_some() && right.is_some())
        .map(|(index, _)| index)
        .collect();

    // Je Spread genau ein Streifen-Foto: bevorzugt ein Spread, dessen beide
    // Hälften in derselben Sektion liegen, sonst einer mit mindestens einer
    // Hälfte, sonst der erste freie volle Spread (sektionsübergreifend).
    // Überschüssige markierte Fotos werden normal einsortiert (kein Verlust).
    let mut claimed: Vec<Option<(usize, Photo)>> = vec![None; spreads.len()];
    for (section_index, photo) in &span_photos {
        let mut chosen = None;
        for &spread_index in &full_spreads {
            if claimed[spread_index].is_none()
                && spread_both_in(&spreads, &section_of_page, spread_index, *section_index)
            {
                chosen = Some(spread_index);
                break;
            }
        }
        if chosen.is_none() {
            for &spread_index in &full_spreads {
                if claimed[spread_index].is_none()
                    && spread_any_in(&spreads, &section_of_page, spread_index, *section_index)
                {
                    chosen = Some(spread_index);
                    break;
                }
            }
        }
        if chosen.is_none() {
            for &spread_index in &full_spreads {
                if claimed[spread_index].is_none() {
                    chosen = Some(spread_index);
                    break;
                }
            }
        }
        if let Some(spread_index) = chosen {
            claimed[spread_index] = Some((*section_index, photo.clone()));
        }
    }

    // Streifen-Geometrie je Spread (mittig über der Falz); ohne Platz ⇒
    // Claim aufgeben, damit das Foto normal einsortiert wird.
    let mut band_rects: Vec<Option<Rect>> = vec![None; spreads.len()];
    for (spread_index, claim) in claimed.iter().enumerate() {
        if let Some((_, photo)) = claim {
            band_rects[spread_index] = band_geometry(photo, settings);
        }
    }
    for (spread_index, rect) in band_rects.iter().enumerate() {
        if rect.is_none() {
            claimed[spread_index] = None;
        }
    }

    // Pro globaler Seite: welcher Spread trägt den Streifen?
    let mut band_of_page: Vec<Option<usize>> = vec![None; page_count];
    let mut band_ids: Vec<PhotoId> = Vec::new();
    for (spread_index, claim) in claimed.iter().enumerate() {
        if band_rects[spread_index].is_none() {
            continue;
        }
        if let Some((_, photo)) = claim {
            band_ids.push(photo.id.clone());
            let (left, right) = spreads[spread_index];
            if let Some(page) = left {
                band_of_page[page] = Some(spread_index);
            }
            if let Some(page) = right {
                band_of_page[page] = Some(spread_index);
            }
        }
    }

    // Seiten in globaler Reihenfolge. Stufe A sieht nur die nicht-spannenden
    // Fotos; Seiten mit Streifen werden um ihn herum angeordnet.
    // `page_index` = globale 1-basierte Seitenzahl (SPEC-08).
    let mut plan = LayoutPlan::default();
    let mut global_index = 0_usize;
    for section in &book.sections {
        let normal: Vec<Photo> = section
            .photos
            .iter()
            .filter(|photo| !band_ids.contains(&photo.id))
            .cloned()
            .collect();
        let temp = Section {
            id: section.id.clone(),
            name: section.name.clone(),
            pages: section.pages,
            photos: normal.clone(),
        };
        let blocks = paginate(&temp, settings);
        for (local_index, block) in blocks.iter().enumerate() {
            let global = global_index + local_index;
            let page_index = u16::try_from(global + 1).unwrap_or(u16::MAX);
            let mut page = PageLayout::new(section.id.clone(), page_index);
            let photos: Vec<Photo> = block.iter().map(|&index| normal[index].clone()).collect();
            let band = band_of_page.get(global).copied().flatten();
            if photos.is_empty() {
                // Eine Streifen-Seite ist nicht „leer" (der Streifen liegt
                // als `LayoutPlan.spans` darüber).
                page.empty = band.is_none();
            } else if let Some(spread_index) = band {
                if let Some(band_rect) = band_rects.get(spread_index).copied().flatten() {
                    page.areas = layout_around_band(&photos, settings, page_index, band_rect);
                } else {
                    page.areas =
                        layout_in_rect(&photos, settings, usable_rect(settings, page_index));
                }
            } else {
                page.areas = layout_in_rect(&photos, settings, usable_rect(settings, page_index));
            }
            plan.pages.push(page);
        }
        global_index += usize::from(section.pages);
    }

    // Streifen in den Plan (nach spread_index sortiert ⇒ deterministisch).
    for (spread_index, claim) in claimed.iter().enumerate() {
        if let (Some((section_index, photo)), Some(rect)) =
            (claim.as_ref(), band_rects[spread_index])
        {
            plan.spans.push(SpanPlacement {
                photo_id: photo.id.clone(),
                section_id: book.sections[*section_index].id.clone(),
                spread_index,
                rect_mm: rect,
            });
        }
    }
    plan
}

/// Stufe A: zerlegt die geordneten Fotos in zusammenhängende Blöcke.
///
/// Ein Block pro Einzelblatt. Die Reihenfolge bleibt damit als **grobe**
/// Seitenzuordnung wirksam; die DP balanciert die **Gewichtssumme** pro Seite
/// (Größe vor Reihenfolge, Beschluss 2026-12-03) statt die Fotoanzahl.
/// Zusätzlich gehen Füllgrad und Leerseiten-Strafe ein.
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
                (1.0 - fill) + BALANCE_WEIGHT * ((sum - target) / target).powi(2)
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

/// Füllgrad-Schätzer für Stufe A: dieselbe Berechnung wie Stufe B.
fn estimate_fill(photos: &[Photo], settings: &Settings) -> f64 {
    let usable = usable_rect(settings, 1);
    if usable.area() <= EPS {
        return 0.0;
    }
    let placed = layout_page(photos, settings, 1);
    (placed.iter().map(|photo| photo.rect_mm.area()).sum::<f64>() / usable.area()).clamp(0.0, 1.0)
}

/// Stufe B: ordnet die Fotos eines Einzelblatts in bündigen,
/// breitenfüllenden Zeilen an — **Fläche nach Gewicht**, Reihenfolge weich.
#[must_use]
pub fn arrange_page(photos: &[Photo], settings: &Settings, page_index: u16) -> Vec<PlacedPhoto> {
    layout_page(photos, settings, page_index)
}

/// Nutzbares Rechteck eines Einzelblatts (SPEC-08).
///
/// `page_index` ist die **globale, 1-basierte** Seitenzahl über alle
/// Sektionen. Seite 1 ist eine rechte Seite (Falz links), gerade Seiten sind
/// linke Seiten (Falz rechts). In einem Spread `(2k, 2k+1)` zeigt der Gutter
/// beider Hälften damit zur Falz; mit sektions-lokaler Zählung würde er an
/// Sektionsgrenzen umkippen.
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
