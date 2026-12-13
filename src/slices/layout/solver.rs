//! Pure Layout-Engine ohne IO (Stufe A Pagination, Stufe B Packer).
//!
//! Der Packer zerlegt die Nutzfläche rekursiv in gewichtsproportionale Teile,
//! probiert dabei jeden Schnittpunkt und beide Achsen und wählt deterministisch
//! die beste Kombination aus belegter Fläche und Gewichtstreue (kein RNG, kein
//! GA). Der bisherige zeilen-/spaltenbündige Solver bleibt als Fallback und
//! als Schätzer für die Pagination erhalten.
//!
//! **Orientierung ist hart (Beschluss 2026-12-06):** `frame_aspect_bounds`
//! (kernel/layout.rs) begrenzt das Rahmen-Seitenverhältnis `f = w/h`. Ein
//! Hochkantbild wird **nie** in einen Querformat-Rahmen gezwungen und umgekehrt
//! — `1.0` (quadratisch) ist die Grenze zur anderen Orientierung. Zusätzlich
//! zusätzlich `a/cap ≤ f ≤ a·cap` auf **beiden** Seiten (Kappe korrigiert
//! 2026-12-06, konfigurierbar 2026-12-13): `cap = Settings.max_aspect_factor`,
//! Standard `1.5` ⇒ mindestens `2/3` sichtbar. Der zentrierte, nicht-destruktive
//! `<cutout>`-Viewport (SPEC-11/19)
//! bleibt bestehen; „kein Strecken" und „vollständige BLOB-Zeile" (AGENTS.md
//! §2) sind unverändert gültig.
//!
//! **Gewicht bleibt sichtbar (Beschluss 2026-12-06):** `Weight` ist der primäre
//! Flächenschlüssel — Zeilenhöhen und Rahmenbreiten folgen den Gewichten — und
//! wird von den AR-Grenzen nur **gedeckelt**, nicht lahmgelegt. Die frühere
//! strikte Proportionalität „Fläche ∝ Gewicht, unabhängig vom nativen
//! Seitenverhältnis" (2026-12-03) ist damit abgelöst: sie erzwang genau die
//! flachen, invertierten Rahmen aus dem Nutzerbefund vom 2026-12-06.
//!
//! Stufe B (seit 2026-12-13) gibt jedem Foto einen **eigenen** Rahmen: Bei
//! gleichem Seitenverhältnis in einer Zeile klemmte die gemeinsame Höhe früher
//! alle Breiten auf die AR-Untergrenze — Groß und Mittel wurden exakt gleich
//! groß (Nutzerbefund `hochzeit.foto.json`, Seite 9). Der Guillotine-Packer
//! teilt die Fläche nach Gewichten, wählt pro Knoten den Schnitt mit der
//! besten Kombination aus Flächendeckung und Gewichtstreue und klemmt jeden
//! Rahmen in die unverändert harten AR-Grenzen. Der klassische Zeilen-/Spalten-
//! Solver bleibt als Fallback für pathologische Geometrie erhalten.
//!
//! Stufe A verteilt die geordneten Fotos als zusammenhängende Blöcke auf die
//! Einzelblätter und balanciert dabei die **Gewichtssumme** (nicht die
//! Fotoanzahl): ein „Groß"-Foto braucht mehr Flächenbudget als ein „Klein".

use crate::kernel::{
    layout::{
        fit_frame, frame_aspect_bounds_with_cap, spread_indices, LayoutPlan, PageLayout,
        PlacedPhoto, Rect, SpanPlacement,
    },
    model::{Book, FrameSpace, Photo, PhotoId, Section, SectionId, Settings},
};

/// Maximal akzeptable Anzahl Fotos pro Einzelblatt (PLAN.md Kapitel 3).
pub const MAX_PHOTOS_PER_PAGE: usize = 8;

const INF: f64 = f64::MAX / 4.0;
const EPS: f64 = 1e-9;
/// Gewicht des Weißanteils in den Gesamtkosten einer Zeilenanzahl.
const WHITE_LOSS_WEIGHT: f64 = 0.05;
/// Zusatzstrafe für eine leere Seite (zusätzlich zu deren Weißfläche).
const EMPTY_PENALTY: f64 = 0.5;
/// Gewicht der Gewichtssummen-Balance in der Seiten-DP (Hauptterm Stufe A).
const BALANCE_WEIGHT: f64 = 1.0;
/// Gewicht der Abweichung der Rahmenbreite von der gewichtsproportionalen
/// Breite. Hält das `Weight` innerhalb der harten AR-Grenzen sichtbar.
const WEIGHT_LOSS_WEIGHT: f64 = 1.0;
/// Gewicht der Abweichung der **Zeilenhöhen** von ihrer gewichts-
/// proportionalen Zielhöhe. Ohne diesen Term kann eine AR-geklemmte Zeile
/// den gesamten Rest der Nutzhöhe in eine Zeile mit nur einem „Sehr klein"-
/// Foto schieben (Nutzerbefund 2026-12-06: Gewicht muss sichtbar bleiben).
const HEIGHT_LOSS_WEIGHT: f64 = 1.0;
/// Iterationen der λ-Bisektion (Wasserfüllung für Breiten und Zeilenhöhen).
const BISECTION_STEPS: usize = 80;

/// Geometrie einer Seite: native Seitenverhältnisse, AR-Grenzen, Gewichte.
struct Geometry {
    /// Native Bild-Seitenverhältnisse (Breite / Höhe).
    aspects: Vec<f64>,
    /// Erlaubtes Rahmen-Verhältnis `lo ≤ w/h ≤ hi` aus
    /// `frame_aspect_bounds_with_cap` (Beschluss 2026-12-06/13): kein
    /// Orientierungswechsel, Crop höchstens `cap`× über das native Maß.
    lo: Vec<f64>,
    hi: Vec<f64>,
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
        let mut lo = Vec::with_capacity(photos.len());
        let mut hi = Vec::with_capacity(photos.len());
        let mut weights = Vec::with_capacity(photos.len());
        let mut prefix_weight = Vec::with_capacity(photos.len() + 1);
        prefix_weight.push(0.0);
        let mut sum = 0.0;
        for photo in photos {
            let aspect = photo.aspect_ratio();
            let aspect = if aspect.is_finite() && aspect > EPS {
                aspect
            } else {
                1.0
            };
            aspects.push(aspect);
            // SPEC-11/19 + Beschluss 2026-12-06/13: kein Orientierungswechsel,
            // Crop höchstens `Settings.max_aspect_factor` über das native Maß.
            let (lower, upper) = frame_aspect_bounds_with_cap(aspect, settings.max_aspect_factor);
            lo.push(lower);
            hi.push(upper);
            let weight = photo.weight.ratio(settings).max(0.01);
            weights.push(weight);
            sum += weight;
            prefix_weight.push(sum);
        }
        Self {
            aspects,
            lo,
            hi,
            weights,
            prefix_weight,
            total_weight: sum,
            gap: settings.gap_mm.max(0.0),
            min_slot: settings.min_slot_mm.max(0.0),
        }
    }

    /// Transponiertes Dual: aus Zeilen werden Spalten. Breite ↔ Höhe und die
    /// AR-Grenzen werden invertiert (`f_t = 1/f ∈ [1/hi, 1/lo]`); Gewichte,
    /// Lücken und Mindestgrößen bleiben gleich. Deshalb sind die Kosten einer
    /// Zeilen- und einer Spaltenlösung direkt vergleichbar (Beschluss
    /// 2026-12-13).
    fn transposed(&self) -> Self {
        let mut lo = Vec::with_capacity(self.lo.len());
        let mut hi = Vec::with_capacity(self.hi.len());
        for (&lower, &upper) in self.lo.iter().zip(&self.hi) {
            lo.push(1.0 / upper.max(EPS));
            hi.push(1.0 / lower.max(EPS));
        }
        Self {
            aspects: self.aspects.iter().map(|&a| 1.0 / a.max(EPS)).collect(),
            lo,
            hi,
            weights: self.weights.clone(),
            prefix_weight: self.prefix_weight.clone(),
            total_weight: self.total_weight,
            gap: self.gap,
            min_slot: self.min_slot,
        }
    }

    fn sum_weight(&self, start: usize, end: usize) -> f64 {
        self.prefix_weight[end] - self.prefix_weight[start]
    }

    /// Summe der unteren / oberen Breiten-Grenzen einer Zeile (pro mm Höhe).
    fn sum_bounds(&self, row: Row) -> (f64, f64) {
        let mut sum_lo = 0.0;
        let mut sum_hi = 0.0;
        for index in row.start..row.end {
            sum_lo += self.lo[index];
            sum_hi += self.hi[index];
        }
        (sum_lo, sum_hi)
    }
}

/// Eine Zeile: zusammenhängender Bereich der (gewichts-sortierten) Fotos.
#[derive(Clone, Copy)]
struct Row {
    start: usize,
    end: usize,
}

impl Row {
    const fn count(self) -> usize {
        self.end - self.start
    }
}

/// Nutzbare Breite einer Zeile nach Abzug der inneren Lücken.
fn row_net_width(geo: &Geometry, usable: Rect, row: Row) -> f64 {
    usable.w - geo.gap * (row.count().saturating_sub(1) as f64)
}

/// Verfügbare Höhe nach Abzug der Lücken zwischen den Zeilen.
fn available_height(geo: &Geometry, usable: Rect, rows: usize) -> f64 {
    usable.h - geo.gap * (rows.saturating_sub(1) as f64)
}

/// Zielhöhe einer Zeile: proportional zur **Gewichtssumme** der Zeile
/// (weicher Flächenschlüssel, Beschluss 2026-12-06).
fn target_height(geo: &Geometry, height: f64, row: Row) -> f64 {
    height * geo.sum_weight(row.start, row.end) / geo.total_weight.max(EPS)
}

/// Zulässiger Höhenbereich einer Zeile: aus `Σ(h·lo_i) ≤ W ≤ Σ(h·hi_i)` folgt
/// `W/Σhi ≤ h ≤ W/Σlo`. Nur innerhalb dieses Bereichs lassen sich alle Rahmen
/// AR-konform platzieren **und** die Breite exakt füllen.
fn height_bounds(geo: &Geometry, usable: Rect, row: Row) -> (f64, f64) {
    let width = row_net_width(geo, usable, row);
    let (sum_lo, sum_hi) = geo.sum_bounds(row);
    (width / sum_hi.max(EPS), width / sum_lo.max(EPS))
}

/// Breiten einer Zeile: gewichtsproportional (`t_i = W·w_i/Σw`), aber hart auf
/// `[h·lo_i, h·hi_i]` begrenzt. Wasserfüllung über einen gemeinsamen λ, damit
/// `Σw = W` exakt gilt und die Gewichtsverhältnisse so weit wie möglich
/// erhalten bleiben. `None` ⇒ Zeile bei dieser Höhe unzulässig (auch wegen
/// `min_slot_mm`).
fn allocate_widths(
    geo: &Geometry,
    row: Row,
    width: f64,
    height: f64,
    min_slot: f64,
) -> Option<Vec<f64>> {
    let count = row.count();
    if count == 0 || count > MAX_PHOTOS_PER_PAGE || width <= EPS || height <= EPS {
        return None;
    }
    let lows: Vec<f64> = (row.start..row.end)
        .map(|index| geo.lo[index] * height)
        .collect();
    let highs: Vec<f64> = (row.start..row.end)
        .map(|index| geo.hi[index] * height)
        .collect();
    let sum_low: f64 = lows.iter().sum();
    let sum_high: f64 = highs.iter().sum();
    // Bei einer zu niedrigen Zeile (Fallback) ist die volle Breite nicht
    // AR-konform füllbar: dann die größte noch zulässige Breite belegen und
    // den Rest weiß lassen, statt die Grenze zu verletzen. In
    // `evaluate_partition` liegt `width` durch `h ∈ [L, U]` immer in der
    // Spanne — die Klemme ist dort wirkungslos.
    let width = width.clamp(sum_low, sum_high);
    let sum_weight = geo.sum_weight(row.start, row.end).max(EPS);
    let targets: Vec<f64> = (row.start..row.end)
        .map(|index| width * geo.weights[index] / sum_weight)
        .collect();

    let total_at = |lambda: f64| -> f64 {
        (0..count)
            .map(|k| (lambda * targets[k]).clamp(lows[k], highs[k]))
            .sum()
    };
    // `total_at` ist monoton wachsend von `sum_low` bis `sum_high`.
    let mut lower = 0.0_f64;
    let mut upper = 1.0_f64;
    while total_at(upper) < width && upper < 1.0e12 {
        upper *= 2.0;
    }
    for _ in 0..BISECTION_STEPS {
        let mid = f64::midpoint(lower, upper);
        if total_at(mid) < width {
            lower = mid;
        } else {
            upper = mid;
        }
    }
    let lambda = f64::midpoint(lower, upper);
    let mut widths: Vec<f64> = (0..count)
        .map(|k| (lambda * targets[k]).clamp(lows[k], highs[k]))
        .collect();
    // Rundungsrest auf den größten noch nicht festgeklemmten Rahmen legen.
    let residual = width - widths.iter().sum::<f64>();
    if residual.abs() > EPS {
        if let Some(k) = (0..count)
            .filter(|&k| widths[k] > lows[k] + EPS && widths[k] < highs[k] - EPS)
            .max_by(|&a, &b| widths[a].total_cmp(&widths[b]))
        {
            widths[k] = (widths[k] + residual).clamp(lows[k], highs[k]);
        }
    }
    if widths.iter().any(|&w| w < min_slot - EPS || w <= EPS) {
        return None;
    }
    Some(widths)
}

/// Kosten einer Zeile bei gegebener Höhe und den bereits wassergefüllten
/// Breiten: quadratische Crop-Abweichung vom nativen Verhältnis plus
/// quadratische Abweichung der Breite vom gewichtsproportionalen Soll
/// (`t_i`). Die AR-Grenzen selbst sind hart und werden von
/// `allocate_widths` durchgesetzt.
fn row_cost(geo: &Geometry, row: Row, width: f64, height: f64, widths: &[f64]) -> f64 {
    let sum_weight = geo.sum_weight(row.start, row.end).max(EPS);
    let mut cost = 0.0;
    for (k, index) in (row.start..row.end).enumerate() {
        let frame_aspect = widths[k] / height;
        let crop_deviation = (frame_aspect / geo.aspects[index]).ln();
        cost += crop_deviation * crop_deviation;
        let ideal = width * geo.weights[index] / sum_weight;
        let weight_deviation = (widths[k] / ideal.max(EPS)).ln();
        cost += WEIGHT_LOSS_WEIGHT * weight_deviation * weight_deviation;
    }
    cost
}

/// Alle zusammenhängenden Zerlegungen von `n` Fotos in genau `rows` Zeilen.
/// Bei max. `MAX_PHOTOS_PER_PAGE` Fotos sind das höchstens `2^7 = 128` Fälle —
/// vollständig enumerierbar, deterministisch, und (anders als eine lokale DP)
/// wird **jede** Partition auf ihre globale Machbarkeit geprüft.
fn partitions(n: usize, rows: usize) -> Vec<Vec<Row>> {
    fn walk(
        start: usize,
        n: usize,
        remaining: usize,
        current: &mut Vec<Row>,
        out: &mut Vec<Vec<Row>>,
    ) {
        if remaining == 1 {
            if start < n {
                current.push(Row { start, end: n });
                out.push(current.clone());
                current.pop();
            }
            return;
        }
        // Genug Fotos für die verbleibenden Zeilen übrig lassen.
        for end in start + 1..=n - (remaining - 1) {
            current.push(Row { start, end });
            walk(end, n, remaining - 1, current, out);
            current.pop();
        }
    }
    let mut out = Vec::new();
    if rows > 0 && rows <= n {
        walk(0, n, rows, &mut Vec::new(), &mut out);
    }
    out
}

/// Vollständig gelöste Zeilen-Einteilung: Höhen, Breiten, Gesamtkosten.
struct RowSolution {
    rows: Vec<Row>,
    heights: Vec<f64>,
    widths: Vec<Vec<f64>>,
    score: f64,
}

/// Bewertet **eine** Partition vollständig: Zeilenhöhen per Wasserfüllung
/// (`Σ clamp(ziel_r + λ, L_r, U_r) = S`, `S = clamp(H, ΣL, ΣU)`), dann Breiten,
/// Crop-/Gewichtskosten auf den **endgültigen** Höhen, Weißanteil und
/// Höhenabweichung. `None` ⇒ Partition verletzt die AR-Grenzen.
/// Ein `H > ΣU` lässt einen weißen Reststreifen am unteren Rand.
fn evaluate_partition(
    geo: &Geometry,
    usable: Rect,
    partition: &[Row],
    min_slot: f64,
) -> Option<RowSolution> {
    let count = geo.weights.len();
    let rows = partition.len();
    let height = available_height(geo, usable, rows);
    if height <= EPS
        || partition
            .iter()
            .any(|row| row.count() == 0 || row.count() > MAX_PHOTOS_PER_PAGE)
    {
        return None;
    }
    let mut targets = Vec::with_capacity(rows);
    let mut lowers = Vec::with_capacity(rows);
    let mut uppers = Vec::with_capacity(rows);
    for &row in partition {
        let (lower, upper) = height_bounds(geo, usable, row);
        lowers.push(lower);
        uppers.push(upper);
        targets.push(target_height(geo, height, row));
    }
    // Entartete Regionen (z. B. ein schmaler Reststreifen neben einem
    // manuellen Rahmen) können negative Nettobreiten erzeugen ⇒ Bereich
    // invertiert. Keine Partition, statt `f64::clamp` zum Paniken zu bringen.
    if lowers
        .iter()
        .zip(&uppers)
        .any(|(&lower, &upper)| lower > upper + EPS)
    {
        return None;
    }
    let sum_lower: f64 = lowers.iter().sum();
    let sum_upper: f64 = uppers.iter().sum();
    if height < sum_lower - EPS {
        // Zeilen ließen sich nur mit AR-Verletzung stauchen ⇒ verwerfen.
        return None;
    }
    let target_sum = height.min(sum_upper);
    let sum_at = |lambda: f64| -> f64 {
        (0..rows)
            .map(|r| (targets[r] + lambda).clamp(lowers[r], uppers[r]))
            .sum()
    };
    let mut lower = -height - sum_upper - 1.0;
    let mut upper = height + sum_upper + 1.0;
    for _ in 0..BISECTION_STEPS {
        let mid = f64::midpoint(lower, upper);
        if sum_at(mid) < target_sum {
            lower = mid;
        } else {
            upper = mid;
        }
    }
    let lambda = f64::midpoint(lower, upper);
    let heights: Vec<f64> = (0..rows)
        .map(|r| (targets[r] + lambda).clamp(lowers[r], uppers[r]))
        .collect();

    let mut widths = Vec::with_capacity(rows);
    let mut local_cost = 0.0;
    for (r, &row) in partition.iter().enumerate() {
        let width = row_net_width(geo, usable, row);
        let allocated = allocate_widths(geo, row, width, heights[r], min_slot)?;
        local_cost += row_cost(geo, row, width, heights[r], &allocated);
        widths.push(allocated);
    }
    let covered: f64 = (0..rows)
        .map(|r| row_net_width(geo, usable, partition[r]) * heights[r])
        .sum();
    let fill = (covered / usable.area().max(EPS)).clamp(0.0, 1.0);
    let height_deviation = (0..rows)
        .map(|r| {
            let deviation = (heights[r] / targets[r].max(EPS)).ln();
            deviation * deviation
        })
        .sum::<f64>()
        / (rows as f64).max(1.0);
    let score = local_cost / (count.max(1) as f64)
        + WHITE_LOSS_WEIGHT * (1.0 - fill)
        + HEIGHT_LOSS_WEIGHT * height_deviation;
    Some(RowSolution {
        rows: partition.to_vec(),
        heights,
        widths,
        score,
    })
}

/// Wählt unter **allen** Zeilenanzahlen und Partitionen die geringsten
/// Gesamtkosten. Bei Gleichstand gewinnt die erste (kleinere Zeilenanzahl,
/// früheste Schnitte) — deterministisch, kein RNG.
fn best_over_row_counts(geo: &Geometry, usable: Rect, min_slot: f64) -> Option<RowSolution> {
    let count = geo.weights.len();
    let mut best: Option<RowSolution> = None;
    for rows in 1..=count {
        for partition in partitions(count, rows) {
            if let Some(solution) = evaluate_partition(geo, usable, &partition, min_slot) {
                if best
                    .as_ref()
                    .is_none_or(|current| solution.score < current.score - EPS)
                {
                    best = Some(solution);
                }
            }
        }
    }
    best
}

/// Immer machbarer Fallback: **eine** Zeile, Höhe auf das AR-Maximum
/// geklemmt, Breiten wassergefüllt. Eine Zeile erfüllt `ΣL ≤ H` immer, weil
/// `Σhi ≥ Fotoanzahl` und damit `L ≤ W/Fotoanzahl < H` für normale Seiten.
fn fallback_solution(geo: &Geometry, usable: Rect) -> RowSolution {
    let row = Row {
        start: 0,
        end: geo.weights.len(),
    };
    let height = available_height(geo, usable, 1).max(EPS);
    let (_, upper) = height_bounds(geo, usable, row);
    let h = height.min(upper).max(EPS);
    let width = row_net_width(geo, usable, row);
    let widths = allocate_widths(geo, row, width, h, 0.0).unwrap_or_else(|| {
        (row.start..row.end)
            .map(|index| geo.lo[index] * h)
            .collect()
    });
    RowSolution {
        rows: vec![row],
        heights: vec![h],
        widths: vec![widths],
        score: INF,
    }
}

/// Fallback-Reihenfolge: zunächst mit `min_slot_mm`, dann ohne die
/// Mindestbreite (nur für pathologische Settings), zuletzt eine Zeile.
fn solve_geometry(geo: &Geometry, usable: Rect) -> RowSolution {
    for min_slot in [geo.min_slot, 0.0] {
        if let Some(solution) = best_over_row_counts(geo, usable, min_slot) {
            return solution;
        }
    }
    fallback_solution(geo, usable)
}

/// Gewählte Layout-Variante der Stufe B (Beschluss 2026-12-13).
enum LayoutVariant {
    Rows,
    Columns,
}

struct RectSolution {
    solution: RowSolution,
    variant: LayoutVariant,
}

/// Wählt unter **Zeilen- und Spalten-Partitionen** deterministisch die
/// bessere. Die Spalte ist das transponierte Dual der Zeile und wird mit
/// exakt derselben Kostenfunktion bewertet (`score`). Bei Gleichstand
/// gewinnt die Zeile — damit bleiben symmetriespezifische Fälle (einzelnes
/// Foto, Golden-Fixture) stabil. Kein RNG, kein GA.
fn solve_rect(geo: &Geometry, usable: Rect) -> RectSolution {
    let rows = solve_geometry(geo, usable);
    let transposed = Rect::new(usable.y, usable.x, usable.h, usable.w);
    let columns = solve_geometry(&geo.transposed(), transposed);
    if columns.score < rows.score - EPS {
        RectSolution {
            solution: columns,
            variant: LayoutVariant::Columns,
        }
    } else {
        RectSolution {
            solution: rows,
            variant: LayoutVariant::Rows,
        }
    }
}

/// Platzierung: Zeilen bündig links, Fotos einer Zeile auf gemeinsamer
/// Ober-/Unterkante. Bei gewählter Spaltenvariante wird im transponierten
/// Koordinatensystem gelegt und anschließend x↔y / w↔h zurückgespiegelt —
/// Spalten sind dann bündig oben, Fotos einer Spalte teilen x und Breite.
/// Die Breite folgt dem **Gewicht**, bleibt aber in den AR-Grenzen;
/// `cover_crop_uv` (SPEC-11/19) zeigt den zentrierten, nicht-destruktiven
/// Ausschnitt. Kein Strecken, keine Restbreite.
fn place_solution(
    geo: &Geometry,
    usable: Rect,
    photos: &[Photo],
    solved: &RectSolution,
) -> Vec<PlacedPhoto> {
    let columns = matches!(solved.variant, LayoutVariant::Columns);
    let placement_rect = if columns {
        Rect::new(usable.y, usable.x, usable.h, usable.w)
    } else {
        usable
    };
    let solution = &solved.solution;
    let mut placed = Vec::with_capacity(photos.len());
    let mut y = placement_rect.y;
    for (r, &row) in solution.rows.iter().enumerate() {
        let h = solution.heights[r].max(EPS);
        let mut x = placement_rect.x;
        for (k, index) in (row.start..row.end).enumerate() {
            let w = solution.widths[r][k].max(EPS);
            placed.push(PlacedPhoto {
                photo_id: photos[index].id.clone(),
                rect_mm: Rect::new(x, y, w, h),
            });
            x += w + geo.gap;
        }
        y += h + geo.gap;
    }
    if columns {
        for area in &mut placed {
            let rect = area.rect_mm;
            area.rect_mm = Rect::new(rect.y, rect.x, rect.h, rect.w);
        }
    }
    placed
}

// ---------------------------------------------------------------------------
// Experiment 2026-12-13 (ausdrückliche Nutzer-Freigabe): Bündigkeit aufgeweicht
// ---------------------------------------------------------------------------
//
// Der Nutzerbefund am realen Buch (`Downloads/hochzeit.foto.json`, Seite 9 und
// 17): liegen mehrere Fotos gleicher Orientierung in einer bündigen Zeile/
// Spalte, klemmt die AR-Höhe am Maximum `W/Σlo`; dort ist `Σ(loᵢ·h) = W`
// exakt und alle Breiten werden auf die AR-Untergrenze gedrückt — das Gewicht
// verliert jeden Einfluss (Seite 9: Groß und 2× Mittel alle 82×141 mm).
//
// Der neue Packer gibt **jedem Foto einen eigenen Rahmen** (keine gemeinsame
// Zeilen-/Spaltenhöhe mehr). Er zerlegt die Nutzfläche per Guillotine-Schnitt
// in gewichtsproportionale Teile, wählt pro Knoten deterministisch die bessere
// Schnittachse und klemmt jeden Rahmen in die unverändert harten AR-Grenzen.
// Kein Strecken, kein RNG, kein GA; `LayoutPlan` bleibt der einzige Vertrag.
// Bei pathologischer Geometrie greift weiterhin der bündige Solver als
// Fallback (siehe `layout_in_rect`).

/// Einzelnen Rahmen in sein Teilrechteck legen. Das Rahmenverhältnis wird auf
/// das erlaubte Intervall geklemmt und der Rahmen zentriert — die harten
/// Regeln (Orientierung, Crop-Kappe) bleiben bestehen, nur die Bündigkeit
/// entfällt (Nutzerfreigabe 2026-12-13).
fn fit_in_rect(rect: Rect, aspect: f64, settings: &Settings) -> Rect {
    let (lo, hi) = frame_aspect_bounds_with_cap(aspect, settings.max_aspect_factor);
    let lo = lo.max(EPS);
    let hi = hi.max(lo);
    let f = (rect.w / rect.h).clamp(lo, hi);
    let w = rect.w.min(f * rect.h);
    let h = (w / f).min(rect.h);
    Rect::new(
        rect.x + (rect.w - w) / 2.0,
        rect.y + (rect.h - h) / 2.0,
        w,
        h,
    )
}

/// Einen Guillotine-Schnitt entlang `vertical` ausführen. `ratio` ist der
/// Gewichtsanteil der ersten Gruppe; `gap_mm` wird zwischen den Teilen
/// reserviert, damit die L1-Abstandsregel gilt.
#[allow(clippy::too_many_arguments)]
fn pack_axis(
    first: &[usize],
    second: &[usize],
    photos: &[Photo],
    weights: &[f64],
    settings: &Settings,
    rect: Rect,
    gap: f64,
    ratio: f64,
    vertical: bool,
) -> Vec<(usize, Rect)> {
    let len = if vertical { rect.w } else { rect.h };
    let avail = (len - gap).max(EPS);
    let min_len = settings.min_slot_mm.max(0.0).min(avail / 2.0);
    let l1 = (avail * ratio).clamp(min_len, (avail - min_len).max(min_len));
    let l2 = avail - l1;
    let mut out = Vec::new();
    if vertical {
        pack_split(
            first,
            photos,
            weights,
            settings,
            Rect::new(rect.x, rect.y, l1, rect.h),
            gap,
            &mut out,
        );
        pack_split(
            second,
            photos,
            weights,
            settings,
            Rect::new(rect.x + l1 + gap, rect.y, l2, rect.h),
            gap,
            &mut out,
        );
    } else {
        pack_split(
            first,
            photos,
            weights,
            settings,
            Rect::new(rect.x, rect.y, rect.w, l1),
            gap,
            &mut out,
        );
        pack_split(
            second,
            photos,
            weights,
            settings,
            Rect::new(rect.x, rect.y + l1 + gap, rect.w, l2),
            gap,
            &mut out,
        );
    }
    out
}

/// Bewertung eines Guillotine-Schnitts: Qualität, deterministischer
/// Tie-Break-Schlüssel und die daraus resultierenden Rahmen.
#[derive(Debug)]
struct CutCandidate {
    quality: f64,
    key: (f64, usize, usize),
    slots: Vec<(usize, Rect)>,
}

/// Gewicht des Flächen-Treue-Terms bei der Schnittwahl: ein Schnitt, der die
/// belegte Fläche maximiert, aber gleichgewichtige Fotos stark verschieden
/// groß macht, wird benachteiligt (Nutzerbefund Seite 7). 0 = reine Fläche.
const PACK_WEIGHT_PENALTY: f64 = 0.05;
/// Zusatzstrafe, wenn ein leichteres Foto einen größeren Rahmen bekommt als
/// ein schwereres. Die reine Flächenmaximierung wählt sonst Schnitte, bei
/// denen ein „Mittel" ein „Groß" übertrifft (Seite 7 des Nutzerbuchs).
const PACK_INVERSION_PENALTY: f64 = 5.0;

/// Rekursive Zerlegung: Alle Schnittpunkte und beide Schnittachsen probieren
/// und deterministisch die Variante mit der besten Kombination aus belegter
/// Fläche und Gewichtstreue wählen (Gleichstand ⇒ gewichtsbalancierter
/// Schnitt, dann die längere Achse). Das ist eine kleine, vollständige
/// Enumeration — kein RNG, kein GA. Ohne die Schnittpunkt-Suche klemmen
/// gemischte Aspekte auf ungünstige Teilrechtecke und lassen viel weiß.
fn pack_split(
    indices: &[usize],
    photos: &[Photo],
    weights: &[f64],
    settings: &Settings,
    rect: Rect,
    gap: f64,
    out: &mut Vec<(usize, Rect)>,
) {
    if indices.len() == 1 {
        let index = indices[0];
        out.push((
            index,
            fit_in_rect(rect, photos[index].aspect_ratio(), settings),
        ));
        return;
    }
    let sum: f64 = indices.iter().map(|&i| weights[i]).sum();
    let area = |slots: &[(usize, Rect)]| slots.iter().map(|(_, r)| r.area()).sum::<f64>();
    // Abweichung der Rahmenflächen vom Gewichts-Ideal (log-quadratisch).
    // Gleichgewichtige Fotos möchten gleich groß sein; ein „Klein" darf ein
    // „Groß" nicht übertreffen. Die harte AR-Kappe begrenzt die Treue, aber
    // der Term verhindert vermeidbare Schieflagen (Seite 7 des Nutzerbuchs).
    let deviation = |slots: &[(usize, Rect)]| -> f64 {
        slots
            .iter()
            .map(|&(index, frame)| {
                let ideal = rect.area() * weights[index] / sum.max(EPS);
                let d = (frame.area() / ideal.max(EPS)).ln();
                d * d
            })
            .sum::<f64>()
            / (slots.len() as f64).max(1.0)
    };
    let inversion = |slots: &[(usize, Rect)]| -> f64 {
        let mut penalty = 0.0;
        for &(heavy, heavy_rect) in slots {
            for &(light, light_rect) in slots {
                if weights[heavy] > weights[light] && heavy_rect.area() < light_rect.area() {
                    let gap = (weights[heavy] - weights[light]) / sum.max(EPS);
                    penalty += gap * (light_rect.area() / heavy_rect.area().max(EPS)).ln().abs();
                }
            }
        }
        penalty / (slots.len() as f64).max(1.0)
    };
    let score = |slots: &[(usize, Rect)]| {
        area(slots)
            - PACK_WEIGHT_PENALTY * rect.area() * deviation(slots).min(1.0)
            - PACK_INVERSION_PENALTY * rect.area() * inversion(slots).min(1.0)
    };
    let mut best: Option<CutCandidate> = None;
    for cut in 1..indices.len() {
        let (first, second) = indices.split_at(cut);
        let ratio = (first.iter().map(|&i| weights[i]).sum::<f64>() / sum.max(EPS)).clamp(0.0, 1.0);
        let longer = rect.w >= rect.h;
        for vertical in [longer, !longer] {
            let slots = pack_axis(
                first, second, photos, weights, settings, rect, gap, ratio, vertical,
            );
            let quality = score(&slots);
            // Bevorzugt wird die beste Qualität; bei Gleichstand der Schnitt
            // nahe der Gewichtshälfte, dann die längere Achse, dann der
            // kleinere Schnitt. Alles deterministisch, ohne Zufall.
            let key = ((ratio - 0.5).abs(), usize::from(!vertical), cut);
            if best.as_ref().is_none_or(|current| {
                quality > current.quality + EPS
                    || ((quality - current.quality).abs() <= EPS && key < current.key)
            }) {
                best = Some(CutCandidate {
                    quality,
                    key,
                    slots,
                });
            }
        }
    }
    if let Some(candidate) = best {
        out.extend(candidate.slots);
    }
}

/// Gewichteter Guillotine-Packer mit vollständiger Validierung. `None` ⇒ der
/// Aufrufer nimmt den bündigen Fallback (robust bei pathologischer Geometrie).
fn pack_weighted(photos: &[Photo], settings: &Settings, usable: Rect) -> Option<Vec<PlacedPhoto>> {
    if photos.is_empty() {
        return Some(Vec::new());
    }
    if !usable.is_finite() || usable.w <= EPS || usable.h <= EPS {
        return None;
    }
    let gap = settings.gap_mm.max(0.0);
    let mut order: Vec<usize> = (0..photos.len()).collect();
    order.sort_by(|&a, &b| {
        photos[b]
            .weight
            .ratio(settings)
            .total_cmp(&photos[a].weight.ratio(settings))
            .then_with(|| a.cmp(&b))
    });
    let weights: Vec<f64> = photos
        .iter()
        .map(|photo| photo.weight.ratio(settings).max(0.01))
        .collect();
    let mut slots = Vec::with_capacity(photos.len());
    pack_split(&order, photos, &weights, settings, usable, gap, &mut slots);
    if slots.len() != photos.len() {
        return None;
    }
    for &(index, rect) in &slots {
        if !rect.is_finite() || rect.w <= EPS || rect.h <= EPS {
            return None;
        }
        let (lo, hi) =
            frame_aspect_bounds_with_cap(photos[index].aspect_ratio(), settings.max_aspect_factor);
        let frame = rect.aspect();
        if frame < lo - EPS || frame > hi + EPS {
            return None;
        }
        if rect.x < usable.x - EPS
            || rect.y < usable.y - EPS
            || rect.right() > usable.right() + EPS
            || rect.bottom() > usable.bottom() + EPS
        {
            return None;
        }
    }
    for (first, a) in slots.iter().enumerate() {
        for b in slots.iter().skip(first + 1) {
            if frames_conflict(a.1, b.1, gap) {
                return None;
            }
        }
    }
    // L1.5: innerhalb der Seite Gewicht fallend, Tie = Originalreihenfolge.
    slots.sort_by(|&(a, _), &(b, _)| weights[b].total_cmp(&weights[a]).then_with(|| a.cmp(&b)));
    Some(
        slots
            .into_iter()
            .map(|(index, rect)| PlacedPhoto {
                photo_id: photos[index].id.clone(),
                rect_mm: rect,
            })
            .collect(),
    )
}

/// Ein vollständig angeordnetes Rechteck: weiche Reihenfolge (stabil nach
/// Gewicht absteigend), dann AR-harte Zeilen-DP und Platzierung. Stufe A und
/// Stufe B benutzen **dieselbe** Funktion, damit der Füllgrad-Schätzer exakt
/// ist. `usable` ist ein explizites mm-Rechteck — so belegt ein Spread-Blatt
/// auch nur die Regionen rund um das mittige Bild (M4).
/// Weiche Reihenfolge: `sort_by` ist stabil ⇒ die Ursprungsreihenfolge bleibt
/// als Tie-Break innerhalb gleicher Gewichte erhalten (L1.5).
fn order_by_weight(photos: &[Photo], settings: &Settings) -> Vec<Photo> {
    let mut ordered = photos.to_vec();
    ordered.sort_by(|a, b| {
        b.weight
            .ratio(settings)
            .total_cmp(&a.weight.ratio(settings))
    });
    ordered
}

fn layout_in_rect(photos: &[Photo], settings: &Settings, usable: Rect) -> Vec<PlacedPhoto> {
    if photos.is_empty() || usable.w <= 0.0 || usable.h <= 0.0 {
        return Vec::new();
    }
    // Experiment 2026-12-13: gewichteter Packer ohne Bündigkeit zuerst.
    if let Some(packed) = pack_weighted(photos, settings, usable) {
        return packed;
    }
    // Fallback: der bewährte zeilen-/spaltenbündige Solver (Robustheit bei
    // pathologischer Geometrie — z. B. wenn ein Rahmen kleiner als gap_mm wird).
    layout_in_rect_bundig(photos, settings, usable)
}

/// Klassisches zeilen-/spaltenbündiges Layout. Bleibt der Fallback und wird
/// zusätzlich vom Pagination-Schätzer benutzt (siehe `estimate_fill`).
fn layout_in_rect_bundig(photos: &[Photo], settings: &Settings, usable: Rect) -> Vec<PlacedPhoto> {
    let ordered = order_by_weight(photos, settings);
    let geo = Geometry::new(&ordered, settings);
    let solution = solve_rect(&geo, usable);
    place_solution(&geo, usable, &ordered, &solution)
}

/// Konflikt im Sinne der L1-Abstandsregel: Zwei Rahmen dürfen sich weder
/// überlappen noch in beiden Achsen weniger als `gap_mm` Abstand haben.
fn frames_conflict(a: Rect, b: Rect, gap: f64) -> bool {
    a.x < b.right() + gap - EPS
        && b.x < a.right() + gap - EPS
        && a.y < b.bottom() + gap - EPS
        && b.y < a.bottom() + gap - EPS
}

/// Zieht ein Rechteck von einem freien Rechteck ab und zerlegt den Rest in
/// bis zu vier disjunkte Rechtecke. Die Kanten des Hindernisses bleiben als
/// Trennlinien; deshalb halten alle resultierenden Rahmen den geforderten Abstand.
fn subtract_rect(free: Rect, obstacle: Rect) -> Vec<Rect> {
    if !free.overlaps(obstacle, EPS) {
        return vec![free];
    }
    let left = free.x.max(obstacle.x);
    let top = free.y.max(obstacle.y);
    let right = free.right().min(obstacle.right());
    let bottom = free.bottom().min(obstacle.bottom());
    let mut result = Vec::new();
    if left > free.x + EPS {
        result.push(Rect::new(free.x, free.y, left - free.x, free.h));
    }
    if right < free.right() - EPS {
        result.push(Rect::new(right, free.y, free.right() - right, free.h));
    }
    if top > free.y + EPS {
        result.push(Rect::new(left, free.y, right - left, top - free.y));
    }
    if bottom < free.bottom() - EPS {
        result.push(Rect::new(
            left,
            bottom,
            right - left,
            free.bottom() - bottom,
        ));
    }
    result
}

/// Ordnet automatische Fotos in den freien Regionen um feste manuelle Rahmen
/// an. `None` bedeutet: Für alle Fotos ist kein brauchbarer Platz vorhanden —
/// der Aufrufer lässt dann die manuellen Rahmen für diese Seite fallen weg.
fn layout_around_frames(
    photos: &[Photo],
    settings: &Settings,
    usable: Rect,
    fixed: &[Rect],
) -> Option<Vec<PlacedPhoto>> {
    if photos.is_empty() {
        return Some(Vec::new());
    }
    let gap = settings.gap_mm.max(0.0);
    let mut regions = vec![usable];
    for &rect in fixed {
        let obstacle = Rect::new(
            rect.x - gap,
            rect.y - gap,
            rect.w + 2.0 * gap,
            rect.h + 2.0 * gap,
        );
        regions = regions
            .iter()
            .flat_map(|&free| subtract_rect(free, obstacle))
            .collect();
    }
    // Die Zerteilung erzeugt benachbarte Regionen mit gemeinsamer Kante.
    // Jede Region um gap/2 zurücksetzen, damit dort nicht zwei automatische
    // Rahmen mit Abstand 0 aneinander stoßen. Ohne feste Rahmen bleibt die
    // einzige Region exakt die Nutzfläche (Goldens unverändert).
    if !fixed.is_empty() && gap > 0.0 {
        let inset = gap / 2.0;
        regions = regions
            .into_iter()
            .map(|region| {
                Rect::new(
                    region.x + inset,
                    region.y + inset,
                    (region.w - 2.0 * inset).max(0.0),
                    (region.h - 2.0 * inset).max(0.0),
                )
            })
            .collect();
    }
    let min_region = settings.min_slot_mm.max(1.0);
    let mut usable_regions: Vec<Rect> = regions
        .iter()
        .copied()
        .filter(|region| region.w >= min_region && region.h >= min_region)
        .collect();
    if usable_regions.is_empty() {
        usable_regions = regions
            .into_iter()
            .filter(|region| region.w > 1.0 && region.h > 1.0)
            .collect();
    }
    if usable_regions.is_empty() {
        return None;
    }

    // Dieselbe gewichtsdichte Verteilung wie beim Falzbild: zuerst jede Region
    // belegen, dann das restliche Foto an die kleinste resultierende Dichte.
    let mut ordered = photos.to_vec();
    ordered.sort_by(|a, b| {
        b.weight
            .ratio(settings)
            .total_cmp(&a.weight.ratio(settings))
    });
    let mut order: Vec<usize> = (0..usable_regions.len()).collect();
    order.sort_by(|&a, &b| {
        usable_regions[b]
            .area()
            .total_cmp(&usable_regions[a].area())
    });
    let mut buckets: Vec<Vec<Photo>> = vec![Vec::new(); usable_regions.len()];
    let mut loads = vec![0.0_f64; usable_regions.len()];
    for (slot, photo) in ordered.iter().take(usable_regions.len()).enumerate() {
        let index = order[slot];
        loads[index] += photo.weight.ratio(settings).max(0.01);
        buckets[index].push(photo.clone());
    }
    for photo in ordered.iter().skip(usable_regions.len()) {
        let weight = photo.weight.ratio(settings).max(0.01);
        let mut best = 0_usize;
        let mut best_density = f64::INFINITY;
        for (index, region) in usable_regions.iter().enumerate() {
            let density = (loads[index] + weight) / region.area().max(EPS);
            if density < best_density - EPS {
                best_density = density;
                best = index;
            }
        }
        loads[best] += weight;
        buckets[best].push(photo.clone());
    }

    let mut placed = Vec::with_capacity(photos.len());
    for (region, bucket) in usable_regions.iter().zip(&buckets) {
        placed.extend(layout_in_rect(bucket, settings, *region));
    }
    // Wichtig (Beschluss 2026-12-13): `min_slot_mm` ist ein *weicher*
    // Schönheitswert für automatische Rahmen. Ein schmaler Auto-Rahmen darf
    // niemals zum Total-Fallback führen, der **alle** manuellen Rahmen der
    // Seite verwirft. AR-Grenzen, Abstand und Überlappung bleiben hart geprüft;
    // nur die Mindestbreite weicht hier zugunsten der Nutzer-Rahmen zurück.
    if placed.len() != photos.len()
        || placed.iter().any(|area| {
            area.rect_mm.w <= EPS
                || area.rect_mm.h <= EPS
                || fixed
                    .iter()
                    .any(|&rect| frames_conflict(area.rect_mm, rect, gap))
        })
    {
        return None;
    }
    sort_placed_by_weight(photos, settings, &mut placed);
    Some(placed)
}

/// Sortiert eine Seite nach Gewicht (weich) und innerhalb gleicher Gewichte
/// nach der ursprünglichen Foto-Reihenfolge.
fn sort_placed_by_weight(photos: &[Photo], settings: &Settings, placed: &mut [PlacedPhoto]) {
    let rank = |id: &PhotoId| {
        photos
            .iter()
            .position(|photo| &photo.id == id)
            .unwrap_or(usize::MAX)
    };
    let weight = |id: &PhotoId| {
        photos
            .iter()
            .find(|photo| &photo.id == id)
            .map_or(0.0, |photo| photo.weight.ratio(settings))
    };
    placed.sort_by(|a, b| {
        weight(&b.photo_id)
            .total_cmp(&weight(&a.photo_id))
            .then_with(|| rank(&a.photo_id).cmp(&rank(&b.photo_id)))
    });
}

/// Ordnet Fotos um beliebige feste Hindernisse (z. B. einen Falz-Streifen und
/// manuelle Rahmen). `None` heißt: Mindestens ein manueller Rahmen passt nicht
/// gleichzeitig mit allen anderen Fotos auf die Seite.
fn layout_with_fixed_frames(
    photos: &[Photo],
    settings: &Settings,
    usable: Rect,
    extra_fixed: &[Rect],
) -> Option<Vec<PlacedPhoto>> {
    let mut obstacles = extra_fixed.to_vec();
    let mut fixed = Vec::new();
    let mut automatic = Vec::new();
    for photo in photos {
        if let Some(frame) = photo
            .manual_frame
            .filter(|frame| frame.space == FrameSpace::Page)
        {
            if let Some(rect) = fit_frame(
                frame.rect_mm,
                usable,
                photo.aspect_ratio(),
                settings.min_slot_mm,
                None,
            ) {
                if obstacles
                    .iter()
                    .all(|&other| !frames_conflict(rect, other, settings.gap_mm.max(0.0)))
                {
                    obstacles.push(rect);
                    fixed.push(PlacedPhoto {
                        photo_id: photo.id.clone(),
                        rect_mm: rect,
                    });
                    continue;
                }
            }
        }
        automatic.push(photo.clone());
    }
    let mut placed = layout_around_frames(&automatic, settings, usable, &obstacles)?;
    placed.extend(fixed);
    sort_placed_by_weight(photos, settings, &mut placed);
    Some(placed)
}

/// Ordnet ein Blatt unter Beachtung gültiger manueller Rahmen an. Die übrigen
/// Fotos fließen um die festen Rahmen; bei nicht mehr ausreichendem Platz fällt
/// die Seite als Ganzes auf das unveränderte Auto-Layout zurück (kein Foto-
/// Verlust und keine Überlappung).
fn layout_page_respecting_frames(
    photos: &[Photo],
    settings: &Settings,
    usable: Rect,
) -> Vec<PlacedPhoto> {
    if !photos.iter().any(|photo| {
        photo
            .manual_frame
            .is_some_and(|frame| frame.space == FrameSpace::Page)
    }) {
        return layout_in_rect(photos, settings, usable);
    }
    layout_with_fixed_frames(photos, settings, usable, &[])
        .unwrap_or_else(|| layout_in_rect(photos, settings, usable))
}

/// Ein vollständig angeordnetes Einzelblatt (Nutzfläche aus `page_index`).
fn layout_page(photos: &[Photo], settings: &Settings, page_index: u16) -> Vec<PlacedPhoto> {
    layout_page_respecting_frames(photos, settings, usable_rect(settings, page_index))
}

// ---------------------------------------------------------------------------
// M4+: Streifen über die Falz — adaptive Größe (Beschluss 2026-12-06)
// ---------------------------------------------------------------------------

/// Mit vielen Restbildern bleibt das Bild bei 50 % der Nutzhöhe (wie bisher);
/// mit **wenigen** wächst es bis auf die volle Nutzhöhe, statt lange weiße
/// Streifen oben/unten zu lassen (Nutzerbefund 2026-12-06).
const BAND_BASE_FRACTION: f64 = 0.50;
const BAND_FULL_FRACTION: f64 = 1.00;
const BAND_SATURATION_PHOTOS: f64 = 6.0;
/// Mindestens 1/4 Seitenbreite, damit das Bild sichtbar über die Falz ragt.
const BAND_MIN_WIDTH_FRACTION: f64 = 0.25;
/// Regionen dünner als `min_slot_mm` werden nicht belegt: dort entstünden nur
/// flache Rahmen oder weiße Reststreifen (Nutzerbefund 2026-12-06).
const BAND_MIN_REGION_MM: f64 = 20.0;
/// Mindestplatz für die äußeren Streifen, solange Restbilder vorhanden sind.
const BAND_SIDE_ROOM_MM: f64 = 40.0;

/// Nutzbare Fläche eines ganzen Spreads in Spreadkoordinaten.
fn spread_usable_rect(settings: &Settings) -> Rect {
    let margin = settings.margin_mm.max(0.0);
    Rect::new(
        margin,
        margin,
        (2.0 * settings.page_width_mm - 2.0 * margin).max(1.0),
        (settings.page_height_mm - 2.0 * margin).max(1.0),
    )
}

/// Geometrie des spannenden Bildes in **Spread-Koordinaten** (M4):
/// horizontal auf der Falz (`x = page_width_mm`) zentriert, vertikal zentriert.
/// Die Breite folgt der nativen Aspect Ratio; die Höhe wächst adaptiv mit
/// `1 - 0.5·min(1, surrounding/6)` — kein Vollbreit-Zwang.
fn band_geometry(photo: &Photo, settings: &Settings, surrounding: usize) -> Rect {
    let margin = settings.margin_mm.max(0.0);
    let page_w = settings.page_width_mm.max(1.0);
    let usable_h = (settings.page_height_mm - 2.0 * margin).max(1.0);
    let full_w = (2.0 * page_w - 2.0 * margin).max(1.0);
    // Mit Restbildern bleibt außen Platz für die Streifen-Regionen.
    let max_w = if surrounding > 0 {
        (full_w - 2.0 * BAND_SIDE_ROOM_MM).max(page_w)
    } else {
        full_w
    }
    .min(2.0 * page_w);
    let min_w = (page_w * BAND_MIN_WIDTH_FRACTION).min(max_w);

    let saturation = (surrounding as f64 / BAND_SATURATION_PHOTOS).min(1.0);
    let fraction = BAND_FULL_FRACTION - (BAND_FULL_FRACTION - BAND_BASE_FRACTION) * saturation;
    let aspect = photo.aspect_ratio();
    let aspect = if aspect.is_finite() && aspect > EPS {
        aspect
    } else {
        1.0
    };
    let (lower, upper) = frame_aspect_bounds_with_cap(aspect, settings.max_aspect_factor);

    // Die adaptive Höhe darf nicht so groß werden, dass schon die **AR-
    // Untergrenze** breiter als der verfügbare Spread ist. Vor der Korrektur
    // 2026-12-06 stand `.min(2·page_w)` NACH dem AR-Clamp und drückte extrem
    // breite Panoramen dadurch wieder unter `lower` (L1.14 verletzt). Jetzt
    // wird zuerst die Höhe gestaucht, dann die Breite im **Schnitt** aus
    // AR-Spanne und Geometrie gewählt — die harte Regel gewinnt immer.
    let band_h = (usable_h * fraction)
        .min(max_w / lower.max(EPS))
        .min(usable_h)
        .max(EPS);
    let ar_min = lower * band_h;
    let ar_max = upper * band_h;
    // `min_w` ist nur kosmetisch (jede Breite > 0 geht über die Falz) und
    // wird bei Konflikt aufgegeben — nie die harte AR-Grenze.
    let w_low = ar_min.max(min_w.min(ar_max)).min(max_w);
    let w_high = ar_max.min(max_w).max(w_low);
    let band_w = (band_h * aspect).clamp(w_low, w_high);
    // Zentrierung auf der Falz garantiert x < W < right().
    let band_x = page_w - band_w / 2.0;
    let band_y = margin + (usable_h - band_h) / 2.0;
    Rect::new(band_x, band_y, band_w, band_h)
}

/// Legt die Fotos eines Spread-Blatts **rund um** das mittige Bild an.
///
/// Regionen (Beschluss 2026-12-06, ersetzt die breit-flachen Vollbreit-
/// Streifen von 2026-12-04): ein **äußerer Streifen über die volle Nutzhöhe**
/// plus je ein kurzer Streifen **ober-/unterhalb des Bildes nur in dessen
/// x-Bereich**. Dadurch entstehen keine ~178×43-mm-Rahmen mehr, in die ein
/// Hochkantbild als schmaler Querstreifen gezwungen würde. Jede Region wird
/// mit `layout_in_rect` AR-hart und gewichtsproportional gefüllt; die Fotos
/// werden so verteilt, dass zuerst **jede** Region ein Bild bekommt
/// (schwerstes in die größte), der Rest per geringster Gewichtsdichte.
fn layout_around_band(
    photos: &[Photo],
    settings: &Settings,
    page_index: u16,
    band: Rect,
) -> Vec<PlacedPhoto> {
    let usable = usable_rect(settings, page_index);
    let gap = settings.gap_mm.max(0.0);
    let page_w = settings.page_width_mm.max(1.0);
    let min_region = settings.min_slot_mm.max(BAND_MIN_REGION_MM);

    // Horizontale Projektion des Bandes in **Seitenkoordinaten**. Linkes
    // Blatt (gerade globale Seitenzahl): spread-x == seiten-x, das Bild
    // reicht bis zur Falz x = W. Rechtes Blatt: spread-x = W + seiten-x,
    // das Bild beginnt an der Falz (seiten-x = 0).
    let (band_lo, band_hi) = if page_index % 2 == 0 {
        (band.x, page_w)
    } else {
        (0.0, band.right() - page_w)
    };
    let inner_left = band_lo.max(usable.x);
    let inner_right = band_hi.min(usable.right());
    let inner_w = (inner_right - inner_left).max(0.0);

    let outer = if page_index % 2 == 0 {
        Rect::new(
            usable.x,
            usable.y,
            (inner_left - usable.x - gap).max(0.0),
            usable.h,
        )
    } else {
        Rect::new(
            inner_right + gap,
            usable.y,
            (usable.right() - inner_right - gap).max(0.0),
            usable.h,
        )
    };
    let above = Rect::new(
        inner_left,
        usable.y,
        inner_w,
        (band.y - usable.y - gap).max(0.0),
    );
    let below = Rect::new(
        inner_left,
        band.bottom() + gap,
        inner_w,
        (usable.bottom() - band.bottom() - gap).max(0.0),
    );

    // Reihenfolge steuert den Gleichstand: linkes Blatt belegt zuerst die
    // obere, rechtes zuerst die untere Zeile. Bei wenigen Fotos bleibt so
    // nicht auf **beiden** Blättern dieselbe Zeile leer.
    let raw: Vec<Rect> = if page_index % 2 == 0 {
        vec![above, outer, below]
    } else {
        vec![below, outer, above]
    };
    let mut regions: Vec<Rect> = raw
        .iter()
        .copied()
        .filter(|region| region.w >= min_region && region.h >= min_region)
        .collect();
    if regions.is_empty() {
        // Pathologische Settings: lieber kleine AR-konforme Rahmen als
        // Fotos zu verlieren oder das Bild zu überlappen.
        regions = raw
            .into_iter()
            .filter(|region| region.w > 1.0 && region.h > 1.0)
            .collect();
    }
    if regions.is_empty() {
        return Vec::new();
    }

    // Gewichtsabsteigend (stabil) ⇒ L1.5 bleibt nach dem Sortieren erfüllt.
    let mut ordered = photos.to_vec();
    ordered.sort_by(|a, b| {
        b.weight
            .ratio(settings)
            .total_cmp(&a.weight.ratio(settings))
    });

    // Pass 1: jede Region bekommt ein Foto — das schwerste in die größte
    // Region. Sonst konzentriert die Dichte-Verteilung alles in den großen
    // äußeren Streifen und oben/unten bleibt weiß.
    let mut order: Vec<usize> = (0..regions.len()).collect();
    order.sort_by(|&a, &b| regions[b].area().total_cmp(&regions[a].area()));
    let mut buckets: Vec<Vec<Photo>> = (0..regions.len()).map(|_| Vec::new()).collect();
    let mut loads = vec![0.0_f64; regions.len()];
    for (slot, photo) in ordered.iter().take(regions.len()).enumerate() {
        let index = order[slot];
        loads[index] += photo.weight.ratio(settings).max(0.01);
        buckets[index].push(photo.clone());
    }
    // Pass 2: Rest in die Region mit der kleinsten resultierenden Dichte.
    for photo in ordered.iter().skip(regions.len()) {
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

/// Anteil eines Spread-Streifens auf einem einzelnen Blatt, in Seitenkoordinaten.
fn band_rect_on_page(band: Rect, settings: &Settings, page_index: u16) -> Rect {
    let page_w = settings.page_width_mm.max(1.0);
    if page_index % 2 == 0 {
        let right = band.right().min(page_w);
        Rect::new(band.x, band.y, (right - band.x).max(0.0), band.h)
    } else {
        let left = (band.x - page_w).max(0.0);
        let right = band.right() - page_w;
        Rect::new(left, band.y, (right - left).max(0.0), band.h)
    }
}

/// Wie `layout_around_band`, berücksichtigt aber zusätzlich manuelle Rahmen auf
/// den normalen Fotos. Ohne solche Rahmen bleibt die bisherige Regionenfolge
/// unverändert; mit ihnen wird der Streifen einfach ein weiteres Hindernis.
fn layout_band_page_respecting_frames(
    photos: &[Photo],
    settings: &Settings,
    page_index: u16,
    band: Rect,
) -> Vec<PlacedPhoto> {
    let usable = usable_rect(settings, page_index);
    let band_on_page = band_rect_on_page(band, settings, page_index);
    layout_with_fixed_frames(photos, settings, usable, &[band_on_page])
        .unwrap_or_else(|| layout_around_band(photos, settings, page_index, band))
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
/// (`spread_indices`) müssen dieselbe Zählung verwenden. Markierte Fotos
/// (`Photo.span`) liegen als Bild über der Falz (M4); die übrigen Fotos
/// füllen den Platz rundherum. Die Streifenhöhe richtet sich nach der Anzahl
/// der Restbilder auf dem Spread (Beschluss 2026-12-06).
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

    // Streifen-Fotos aus der normalen Pagination herausnehmen.
    let band_ids: Vec<PhotoId> = claimed
        .iter()
        .flatten()
        .map(|(_, photo)| photo.id.clone())
        .collect();

    // Stufe A: pro globaler Seite die Fotos (zusammenhängende Blöcke).
    // Wird **vor** der Streifengeometrie benötigt, weil deren Höhe von der
    // Anzahl Restbilder auf dem Spread abhängt.
    let mut pages: Vec<(SectionId, Vec<Photo>)> = Vec::with_capacity(page_count);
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
        for block in paginate(&temp, settings) {
            let photos: Vec<Photo> = block.iter().map(|&index| normal[index].clone()).collect();
            pages.push((section.id.clone(), photos));
        }
    }

    // Restbilder je Spread ⇒ adaptive Streifenhöhe.
    let mut surrounding: Vec<usize> = vec![0; spreads.len()];
    for (index, (left, right)) in spreads.iter().enumerate() {
        let mut count = 0;
        if let Some(page) = left {
            count += pages.get(*page).map_or(0, |(_, photos)| photos.len());
        }
        if let Some(page) = right {
            count += pages.get(*page).map_or(0, |(_, photos)| photos.len());
        }
        surrounding[index] = count;
    }
    let mut band_rects: Vec<Option<Rect>> = vec![None; spreads.len()];
    for (spread_index, claim) in claimed.iter().enumerate() {
        if let Some((_, photo)) = claim {
            let automatic = band_geometry(photo, settings, surrounding[spread_index]);
            let manual = photo
                .manual_frame
                .filter(|frame| frame.space == FrameSpace::Spread)
                .and_then(|frame| {
                    fit_frame(
                        frame.rect_mm,
                        spread_usable_rect(settings),
                        photo.aspect_ratio(),
                        settings.min_slot_mm,
                        Some(settings.page_width_mm),
                    )
                })
                .filter(|&rect| {
                    // Ein manueller Streifen wird nur übernommen, wenn auf beiden
                    // Blättern noch alle übrigen Fotos Platz finden.
                    let (left, right) = spreads[spread_index];
                    left.into_iter().chain(right).all(|global| {
                        pages.get(global).is_none_or(|(_, page_photos)| {
                            let page_index = u16::try_from(global + 1).unwrap_or(u16::MAX);
                            page_photos.is_empty()
                                || layout_around_band(page_photos, settings, page_index, rect).len()
                                    == page_photos.len()
                        })
                    })
                });
            band_rects[spread_index] = Some(manual.unwrap_or(automatic));
        }
    }

    // Pro globaler Seite: welcher Spread trägt den Streifen?
    let mut band_of_page: Vec<Option<usize>> = vec![None; page_count];
    for (spread_index, rect) in band_rects.iter().enumerate() {
        if rect.is_none() {
            continue;
        }
        let (left, right) = spreads[spread_index];
        if let Some(page) = left {
            band_of_page[page] = Some(spread_index);
        }
        if let Some(page) = right {
            band_of_page[page] = Some(spread_index);
        }
    }

    // Seiten in globaler Reihenfolge. `page_index` = globale 1-basierte
    // Seitenzahl (SPEC-08).
    let mut plan = LayoutPlan::default();
    for (global, (section_id, photos)) in pages.iter().enumerate() {
        let page_index = u16::try_from(global + 1).unwrap_or(u16::MAX);
        let mut page = PageLayout::new(section_id.clone(), page_index);
        let band = band_of_page.get(global).copied().flatten();
        if photos.is_empty() {
            // Eine Streifen-Seite ist nicht „leer" (der Streifen liegt
            // als `LayoutPlan.spans` darüber).
            page.empty = band.is_none();
        } else if let Some(spread_index) = band {
            if let Some(band_rect) = band_rects.get(spread_index).copied().flatten() {
                page.areas = if photos.iter().any(|photo| {
                    photo
                        .manual_frame
                        .is_some_and(|frame| frame.space == FrameSpace::Page)
                }) {
                    layout_band_page_respecting_frames(photos, settings, page_index, band_rect)
                } else {
                    layout_around_band(photos, settings, page_index, band_rect)
                };
            } else {
                page.areas = layout_page_respecting_frames(
                    photos,
                    settings,
                    usable_rect(settings, page_index),
                );
            }
        } else {
            page.areas =
                layout_page_respecting_frames(photos, settings, usable_rect(settings, page_index));
        }
        plan.pages.push(page);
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
    // Experiment 2026-12-13 (ausdrückliche Nutzer-Freigabe): LPT-Verteilung
    // ohne zusammenhängende Blöcke wurde getestet und **verworfen**. Sie
    // mischt chronologisch verschiedene Fotos und senkt den Füllgrad auf
    // ~70 %, ohne das eigentliche Problem (Gewicht innerhalb einer Seite)
    // zu lösen. Die bewährte DP mit zusammenhängenden Blöcken bleibt aktiv.
    paginate_contiguous(section, settings)
}

/// Verworfenes Experiment: LPT-Verteilung (largest processing time first).
/// Gewichtssortierte Fotos kommen auf die Seite mit der kleinsten Last;
/// zusammenhängende Blöcke entfallen. Nur als Test-Dokumentation erhalten.
#[cfg(test)]
pub(crate) fn paginate_relaxed(section: &Section, settings: &Settings) -> Vec<Vec<usize>> {
    let n = section.photos.len();
    let pages = usize::from(section.pages).max(1);
    if n == 0 {
        return vec![Vec::new(); pages];
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        section.photos[b]
            .weight
            .ratio(settings)
            .total_cmp(&section.photos[a].weight.ratio(settings))
            .then_with(|| {
                section.photos[b]
                    .aspect_ratio()
                    .total_cmp(&section.photos[a].aspect_ratio())
            })
            .then_with(|| a.cmp(&b))
    });
    let mut blocks = vec![Vec::new(); pages];
    let mut loads = vec![0.0_f64; pages];
    for index in order {
        let best = (0..pages)
            .min_by(|&a, &b| {
                loads[a]
                    .total_cmp(&loads[b])
                    .then_with(|| blocks[a].len().cmp(&blocks[b].len()))
                    .then_with(|| a.cmp(&b))
            })
            .unwrap_or(0);
        if blocks[best].len() >= MAX_PHOTOS_PER_PAGE {
            continue;
        }
        blocks[best].push(index);
        loads[best] += section.photos[index].weight.ratio(settings).max(0.01);
    }
    for block in &mut blocks {
        block.sort_unstable();
    }
    blocks
}

/// Ursprüngliche Stufe A: DP mit zusammenhängenden Blöcken. Bleibt als
/// Fallback und für den Vergleich mit dem Experiment erhalten.
#[must_use]
fn paginate_contiguous(section: &Section, settings: &Settings) -> Vec<Vec<usize>> {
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

/// Füllgrad-Schätzer für Stufe A. Bewusst das **klassische bündige** Modell:
/// Das Experiment 2026-12-13 verändert nur die endgültige Geometrie einer
/// Seite, nicht die Seiten-Einteilung. Würde der Schätzer den neuen Packer
/// verwenden, verschiebt die DP die Blöcke (im Golden-Fixture wurde dadurch
/// ein „Mittel"-Photo größer als ein „Groß"-Photo) und die Gewichtsbilanz
/// der Pagination wird instabil.
fn estimate_fill(photos: &[Photo], settings: &Settings) -> f64 {
    let usable = usable_rect(settings, 1);
    if usable.area() <= EPS {
        return 0.0;
    }
    let placed = layout_in_rect_bundig(photos, settings, usable);
    (placed.iter().map(|photo| photo.rect_mm.area()).sum::<f64>() / usable.area()).clamp(0.0, 1.0)
}

/// Stufe B: ordnet die Fotos eines Einzelblatts in bündigen,
/// breitenfüllenden, **AR-harten** Zeilen an — Fläche nach Gewicht (weich),
/// Reihenfolge weich.
#[must_use]
pub fn arrange_page(photos: &[Photo], settings: &Settings, page_index: u16) -> Vec<PlacedPhoto> {
    layout_page(photos, settings, page_index)
}

pub use crate::kernel::layout::usable_rect;

/// Nur für die L1-Tests: Kosten der Zeilen- und der Spaltenvariante für
/// exakt dieselbe Foto-Menge (gleiche Bewertungsfunktion wie `solve_rect`).
#[cfg(test)]
pub(crate) fn variant_scores(photos: &[Photo], settings: &Settings, usable: Rect) -> (f64, f64) {
    let ordered = order_by_weight(photos, settings);
    let geo = Geometry::new(&ordered, settings);
    let rows = solve_geometry(&geo, usable).score;
    let transposed = Rect::new(usable.y, usable.x, usable.h, usable.w);
    let columns = solve_geometry(&geo.transposed(), transposed).score;
    (rows, columns)
}
