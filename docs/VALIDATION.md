# Validierung — Wie ein Task „Done" wird

> Verbindlich für Agenten. Kurzfassung in [`AGENTS.md`](../AGENTS.md) §6, Kontext in
> [`PLAN.md`](../PLAN.md) Kapitel 0.

## Das Kernproblem

Die offensichtlichste Validierung — **„öffnet die dm Fotowelt / CEWE FOTOWELT unsere `.mcfx`?"** —
ist für einen Agenten **nicht direkt ausführbar**: Die Software ist eine reine GUI-Anwendung,
ein CLI-, Headless- oder `--validate`-Modus ist nicht bekannt. Es gibt keine API, keinen
Exit-Code, kein Logfile, das ein Agent abfragen könnte.

Deshalb dreistufiger Ersatz:

| Ebene | Was | Wer | Agent-zugänglich? |
|---|---|---|---|
| **L2-Oracle** | Ein *fremder, unabhängiger Parser* (`cewe2pdf`, `mcfxextract`) liest unsere `.mcfx` headless und erzeugt ein PDF | Agent | ✅ voll |
| **L2-Invarianten** | `mcfx-check` prüft die Datei gegen `docs/MCFX_SPEC.md` | Agent | ✅ voll |
| **L3-Probe** | Kalibrierungsbuch + maschinenlesbare Beobachtung aus der echten dm-App | Mensch füllt, **Agent wertet aus** | ⚠️ indirekt, aber beweispflichtig |
| **L4** | Druckqualität, Bestellung | Mensch | ❌ explizit ausgenommen |

**Ein Agent darf L3/L4 nie selbst „bestehen".** Die Beweisregel in §4 macht das technisch
überprüfbar.

---

## L0 — Basischecks (bei jedem Task)

**Kanonisch in dieser Umgebung** (setzt PATH selbst, bricht bei fehlenden Werkzeugen mit
Exit 2 ab):

```powershell
powershell -NoProfile -File scripts/l0.ps1
# -> "L0 fmt=0 clippy=0 test=0 deny=0" / "L0 GRUEN"   (verifiziert 2026-11-30)
```

Äquivalent in einem normalen Terminal:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo deny check
```

- Ohne `just`: obige vier Zeilen. Mit `just`: `just check`.
- `cargo deny check` nicht installiert ⇒ im Task-Report `nicht verfügbar` vermerken, **nicht**
  „bestanden".
- **Ganze Toolchain fehlt** (`cargo --version` schlägt fehl): L0 ist **`nicht verfügbar`**, kein
  Task ist Done, kein „grün" wird simuliert. Erst [`docs/SETUP.md`](SETUP.md) abarbeiten.
- `python` fehlt oder ist nur der Windows-Store-Stub ⇒ L2-Oracle `nicht verfügbar`.
- `cargo test` enthält `tests/slice_boundaries.rs`: scannt `src/slices/**/*.rs` und schlägt fehl
  bei `use crate::slices::<anderer_slice>::`.
- Alle vier müssen Exit 0 liefern. **Ein roter Check blockiert jeden Commit.**
- Der Slice `immich` testet HTTP gegen einen lokalen `TcpListener`-Mock
  (`src/slices/immich/tests.rs`): **kein** Zugriff auf eine echte Immich-Instanz
  in `cargo test`. Ob ein konkretes Album in der eigenen Instanz erreichbar ist
  und die API-Key-Rechte stimmen, ist **L4 / menschliche Abnahme** und wird nie
  als automatisiert „bestanden" gemeldet. Am 2026-12-07 wurde zusätzlich
  **einmalig manuell** gegen eine echte Immich-3.4.2-Instanz geprüft
  (Albenliste, Asset-Liste über `search/metadata`, 403-Pfad); am 2026-12-08
  folgte ein zweiter manueller Smoke-Test zu **Sortierung** und **Zählung**
  (Album `5896e237-…`, `assetCount=286` → 279 Bild-Assets, 167 HEIC + 112 JPEG,
  `AUFSTEIGEND=true`, erste Dateien `IMG_0211…IMG_0213`), sowie ein dritter
  Smoke-Test am selben Tag zum **Lazy Loading** (279/279 Vorschaubilder in
  5,9 s / 6,6 MB, 2 Drops in 251 ms, `DECODE_OK`, Finalbilder 1440×1920
  bzw. 1080×1616). Alle sind Smoke-Tests, keine automatisierten Checks, und
  ersetzen L4 nicht. Die Sortierlogik (RFC3339-Parser, `sort_assets_by_date`,
  Mock-Paginierung), das Nachladen (`Materializer` gegen lokalen Mock) und
  das Format-Raten im Thumbcache sind zusätzlich durch Unit-Tests gesichert.
  **Die Auflösung der HEIC-Preview-Finalbilder ist L4 / menschliche Abnahme**
  und wird nie als automatisiert „bestanden" gemeldet.

## L1 — Layout & Preview

Golden-Tests in `tests/layout_goldens.rs` mit **rein deterministischem Solver**
(vollständige Enumeration aller Zeilen- **und Spalten-Partitionen**, kein GA, kein
RNG, daher kein Seed nötig). Snapshots liegen in `validation/fixtures/` und sind
diffbar. Nach der
Layout-Reform 2026-12-06 wurden `layout_golden.json` und `minimal.data.mcf.xml`
bewusst neu erzeugt (nur Rahmenkoordinaten/Cutouts, keine Produktfelder).

Invarianten (pro `LayoutPlan`, als `assert!` im Test):

1. Keine zwei `PlacedPhoto.rect_mm` überlappen sich (ε = 1e-6).
2. Alle Rects liegen innerhalb der Seite abzüglich `margin_mm` (außen) bzw. `gutter_mm` (innen).
3. Gemessener Abstand zwischen benachbarten Rects ≥ `gap_mm − ε`.
4. **Kein Strecken + harte AR-Grenze (Beschluss 2026-12-06):** der über
   `cover_crop_uv` abgeleitete, sichtbare `<cutout>`-Ausschnitt hat dasselbe
   Seitenverhältnis wie das `rect` (± 1e-6) und liegt vollständig im Bild
   (UV in 0..1). Die Bilddaten bleiben unangetastet; das `rect` beschreibt den
   Rahmen und darf vom nativen Foto-Seitenverhältnis abweichen — aber **nur**
   innerhalb von `kernel::layout::frame_aspect_bounds_with_cap(a, cap)` mit
   `cap = Settings.max_aspect_factor` (Standard 1,5): kein
   Orientierungswechsel, höchstens `cap`× flacher/höher. **Manuell gezogene
   Rahmen** sind ausgenommen: dort gilt nur die Orientierungsregel
   (`manual_frame_aspect_bounds`), keine Crop-Kappe (siehe L1.14).
5. **Weiche Reihenfolge** (Beschluss 2026-12-03, ersetzt „Reihenfolge erhalten"):
   Stufe A liefert zusammenhängende Blöcke ⇒ die **Seitenzuordnung** folgt der Reihenfolge
   in `Section.photos` (Bild weit nach hinten schieben ⇒ andere Seite der Sektion), und
   jedes Foto wird genau einmal platziert. Innerhalb einer Seite ist die Reihenfolge der
   `photo_id`s **nach Gewicht fallend**; die Ursprungsreihenfolge wirkt nur als Tie-Break
   bei gleichen Gewichten. Feines Verschieben innerhalb einer Seite ändert die Größe nicht.
6. **Bündigkeit:** Fotos einer Zeile teilen `y`, Höhe und Start-`x`; Zeilen beginnen an der
   linken Nutzfläche. Alternativ (Beschluss 2026-12-13) teilen Fotos einer **Spalte**
   `x`, Breite und Start-`y`; Spalten beginnen am oberen Nutzflächenrand. Es gibt also
   durchgehende Zeilenlinien **oder** durchgehende Spaltenlinien statt versetzter
   Einzel-Slots. Der Solver wählt pro Seite deterministisch die Variante mit der
   geringeren Kostenbewertung. *Ausnahme:* Auf Bild-Blättern (M4, L1.13) beginnen die
   Bänder an ihrer Region, also auch rechts des mittigen Bildes — nicht zwingend an
   der linken Nutzfläche.
7. **Gewicht weich, AR hart** (Beschluss 2026-12-06, ersetzt „Gewicht vor
   Reihenfolge" vom 2026-12-03): `Settings.ratios` bleiben der Flächenschlüssel —
   Zeilenhöhe ∝ Gewichtssumme, Rahmenbreite ∝ Einzelgewicht —, werden aber von
   `frame_aspect_bounds` **gedeckelt**. Eine Änderung der `ratios` muss den Plan
   verändern; bei vergleichbaren Seitenverhältnissen dominiert ein „Groß"-Rahmen
   die kleineren. Die alte strikte Proportionalität „unabhängig vom nativen
   Seitenverhältnis" ist bewusst aufgehoben: sie erzwang invertierte, flache
   Rahmen. Auf fast quadratischen Blättern kann die Untergrenze `f ≥ 1` mehrere
   Querformatbilder derselben Zeile auf quadratische Rahmen festnageln — die
   kleinen Gewichte sind dann nicht weiter unterscheidbar (akzeptiert, L1.14).
   Zeilen und Spalten verwenden denselben Gewichtskostenterm (Spalte =
   transponierte Zeile), es gibt also keinen systematischen
   Gewichtsnachteil der Spalten.
8. Jede der `pages` Einzelblätter hat ≥ 1 Area (außer markierte Leerseiten aus dem Padding).
9. `sum(section.pages) == LayoutPlan.pages.len()`.
10. **Füllgrad:** Standard-Fixture ≥ 70 % je Seite, Screenshot-Regression ≥ 80 % je Seite,
    Golden-Mittelwert ≥ 70 %. Ein einzelnes Foto nutzt die **volle Breite** und
    **≥ 90 %** der Nutzfläche (kein `FILL`-Deckel): die harte AR-Grenze erlaubt auf
    einem fast quadratischen Blatt kein 178×190-mm-Querformat, daher bleibt ein
    schmaler Reststreifen (L1.10 angepasst 2026-12-06). Der Füllgrad ist die
    belegte **Rahmen**fläche; die Bilddaten bleiben vollständig.

Property-Tests (fest verdrahteter LCG-Seed, ab M2): zufällige Bildanzahlen/Gewichte/Pages ⇒
Invarianten halten.

### L1.11 — Doppelseiten & Streifen über die Falz (M4)

Zusätzliche, headless geprüfte Invarianten (`kernel/layout.rs`,
`slices/layout/tests.rs`, `slices/preview/tests.rs`, `tests/layout_goldens.rs`):

11. **Globale Paarung:** `spread_indices(n)` liefert `(None, 0)`, `(1,2)`,
    `(3,4)…` — Seite 1 allein **rechts**, Paarung auch über Sektionsgrenzen
    (`page_section_indices`). `PageLayout.page_index` ist die globale
    1-basierte Seitenzahl; links im Spread liegt eine gerade, rechts eine
    ungerade Seite (Gutter zeigt zur Falz). Ein sektionsübergreifender Spread
    erscheint in beiden beteiligten Sektionsblöcken, aber jeder Block zeichnet
    nur seine eigene Seitenhälfte (die fremde ist Platzhalter „andere Sektion“)
    — sonst würden Bilder und Widget-IDs doppelt gezeichnet
    (`section_block_draws_only_its_own_half_of_a_cross_section_spread`).
12. **Bild mittig über der Falz:** Für jedes `plan.spans` gilt
    `rect.x < W < rect.right()` und `0 ≤ rect ≤ 2W × H`; `spread_index` ist ein
    voller Spread. Die Falz liegt in der Bildmitte (`(x + right())/2 ≈ W`), die
    Breite folgt der nativen Aspect Ratio (**kein** Vollbreit-Zwang; nur
    Panoramen werden breiter). Geometrische Klemmen (`max_w`, `min_w`) werden
    anschließend zusätzlich auf `frame_aspect_bounds` geklemmt, damit auch der
    Streifen L1.14 einhält. Jedes Foto ist genau **einmal** platziert (Area
    **oder** Streifen). `Photo.span` überlebt den `*.foto.json`-Roundtrip; alte
    Dateien ohne Feld laden (`#[serde(default)]`).
13. **Kein Überlappen:** Die Areas der beiden Bild-Blätter liegen in bis zu
    drei Regionen je Blatt (Beschluss 2026-12-06): ein **äußerer Streifen über
    die volle Nutzhöhe** plus je ein kurzer Streifen **ober-/unterhalb nur im
    x-Bereich des Bildes** — keine breit-flachen Vollbreit-Regionen mehr
    (ersetzt die Aufteilung von 2026-12-04). Zuerst bekommt jede Region ein
    Foto (schwerstes in die größte), der Rest wird gewichtsdichte-balanciert
    verteilt; alle mit `gap_mm` Abstand. In Spread-Koordinaten (rechtes Blatt:
    `x + W`) überlappt **keine** Area das Bild-Rechteck (2D-Prüfung, nicht
    nur y-Bereich). Der Golden-Snapshot bleibt bytegleich
    (`skip_serializing_if` bei leerer `spans`).

### L1.14 — Harte AR-Grenze & adaptives Falzbild (Beschluss 2026-12-06)

14. **Rahmen-Seitenverhältnis:** Für **jedes** `PlacedPhoto.rect_mm` und jeden
    `SpanPlacement.rect_mm` gilt `frame_aspect_bounds_with_cap(source_aspect, cap)`
    aus `kernel/layout.rs` mit `cap = Settings.max_aspect_factor`: `a > 1 ⇒ w/h ≥ 1`
    (nie Hochkant), `a < 1 ⇒ w/h ≤ 1` (nie Querformat), `1.0` = Grenze, zusätzlich
    `a/cap ≤ w/h ≤ a·cap` auf **beiden** Seiten. **Standard 1,5** (`FRAME_ASPECT_CAP`)
    ⇒ sichtbarer Bildanteil ≥ `2/3` (Crop ≤ `1/3`). **Korrigiert 2026-12-06:** die
    Kappe galt vorher nur auf der von `1.0` weg zeigenden Seite;
    `frame_aspect_bounds(2.0)` erlaubte `f = 1.0` und damit 50 % Crop. Jetzt gilt sie
    auf **beiden** Seiten, geprüft in
    `kernel::layout::tests::cap_limits_crop_loss_to_one_third_for_every_aspect`
    und `aspect_cap_is_enforced_on_both_sides`. **Konfigurierbar 2026-12-13:** der
    Standard bleibt 1,5; `Settings.max_aspect_factor` ist auf `1.0 … 3.0`
    begrenzt, alte `*.foto.json` ohne Feld laden als 1,5. Bei `cap = 1` gilt
    `f = a` exakt (kein Crop), bei `cap = 3` maximal 2/3 Crop — die
    Orientierungsregel bleibt in jedem Fall hart. Geprüft außerdem in
    `assert_frame_aspects` (`slices/layout/tests.rs`), inkl. Property-Tests
    und Band-Seiten. Ein Hochkantbild wird **nie** zum flachen Querstreifen.
    **Manual-Ausnahme 2026-12-13 (ausdrückliche Nutzer-Freigabe):** Settings-Cap
    und Kappe gelten ausschließlich für automatisch platzierte Rahmen. Manuell
    mit den Griffen gezogene Rahmen nutzen `manual_frame_aspect_bounds`: nur die
    Orientierung bleibt hart, extrem flache/hohe Rahmen sind erlaubt (geprüft in
    `manual_frame_is_not_capped_by_the_auto_layout_setting`). Der `<cutout>`
    bleibt auch dort nicht-destruktiv. Beim Neuarrangieren anderer Fotos werden
    manuell gesetzte Rahmen nie verworfen — ein zu schmaler Auto-Rahmen darf
    keinen Total-Fallback auslösen
    (`resizing_one_manual_frame_keeps_all_other_manual_frames`).
15. **Adaptives Falzbild:** Die Streifenhöhe fällt monoton mit der Zahl der
    Restbilder auf dem Spread: 0 Restbilder ⇒ volle Nutzhöhe, ≥ 6 ⇒ 50 %
    (`1 − 0.5·min(1, N/6)`). Damit gibt es bei zu wenigen Bildern keine langen
    weißen Streifen oben/unten mehr. Geprüft in
    `band_grows_adaptively_with_the_number_of_surrounding_photos`.
16. **Gewicht bleibt Kostenterm:** Auch bei extrem gemischten Aspekten und auf
    Band-Seiten muss eine Änderung von `Settings.ratios` den `LayoutPlan`
    verändern (`extreme_aspects_never_invert_orientation`,
    `weight_ratios_change_the_layout`).

### L1.17 — Messbare Layout-Fitness (2026-12-06)

`slices/layout/metrics.rs` berechnet aus **einem** `LayoutPlan` + `Book` die
beiden Hauptziele als Zahlen (alle `0..1`, kleiner ist besser):

| Feld | Bedeutung |
|---|---|
| `free_ratio` | Anteil der Nutzfläche ohne Rahmen; nur nicht-leere Seiten, Falz-Streifen-Anteil zählt als belegt |
| `crop_loss_ratio` | `1 − uv.w·uv.h` pro Foto, also der vom `<cutout>` nicht gezeigte Bildanteil |
| `weighted_crop_loss_ratio` | dasselbe, gewichtet mit `Weight::ratio` |
| `max_crop_loss` | Ausreißer: stärkster Crop eines einzelnen Fotos |
| `weight_deviation` | Total-Variation Flächenanteil ↔ Gewichts-Ratio |
| `order_deviation` | Anteil invertierter Paare der groben Seitenzuordnung (L1.5) |

`fitness()` fasst sie gewichtet zu einem Skalar zusammen; `pareto_front()`
markiert nicht-dominierte `(frei, crop)`-Punkte. **Die Ziele sind gegenläufig** —
es gibt kein gemeinsames Minimum ohne Gewichtung, deshalb ein Sweep statt einer
einzelnen „Wahrheitszahl".

17. **Explizite Schranken** (`tests/layout_goldens.rs::golden_metrics_stay_within_explicit_bounds`):
    gemessener Stand **nach** `Full` mit nativer Querachse (2026-12-14):
    `frei = 0.1396`, `crop = 0.2072` (gewichtet `0.1667`), `max = 0.3333`,
    `fitness = 0.3234`. Vorher (Spaltenvariante, 2026-12-13):
    `0.0565 / 0.2737 / 0.2530 / 0.3333 / 0.3324`. Die freie Fläche ist
    bewusst **höher** — ein `Full`-Rahmen behält die native AR und lässt
    Weißraum —, dafür sinken Crop und Fitness deutlich. Der Snapshot wurde
    bewusst aktualisiert; es ist ein Trade-off, keine Verschlechterung aller
    Ziele. Obergrenzen: `frei ≤ 0.16`, gewichteter `crop ≤ 0.31`,
    `max ≤ 0.34`, `fitness ≤ 0.39`, `order_deviation ≤ 0.01`. Zusätzlich muss
    die aus `frame_aspect_bounds` berechnete Kappe **exakt** der dokumentierten
    `1 − 1/CAP` entsprechen (Golden läuft mit dem Standard-Cap 1,5; bei
    konfiguriertem `cap` gilt entsprechend `1 − 1/cap`, L1.14).
18. **Pareto-Sweep** (`pareto_sweep_shows_the_free_area_crop_tradeoff`): 28
    Konfigurationen über `gap_mm`, relative Größe, Blattbreite und Belegungsdichte
    liefern ≥ 2 nicht-dominierte Punkte (gemessen: 3). Die Ziele bleiben
    gegenläufig.
19. **Folgen der Kappen-Korrektur (bewusst akzeptiert, Golden neu erzeugt):**
    `validation/fixtures/layout_golden.json` wurde neu geschrieben.
    `minimal.data.mcf.xml` wurde ebenfalls neu geschrieben und blieb
    **gegenüber dem Arbeitsstand** bytegleich: das Export-Fixture enthält nur
    4:3-Bilder, deren `frame_aspect_bounds` von der Kappen-Korrektur nicht
    berührt werden (`lo = 1.0`, `hi = 2.0` vor und nach der Korrektur).
    Der `git diff` gegen `HEAD` zeigt dort die bereits vorhandenen,
    uncommiteten Änderungen der Layout-Reform 2026-12-06 — keine neuen.
    `slices/layout/solver.rs::band_geometry` musste die
    Klemm-Reihenfolge korrigieren: früher stand `.min(2·page_w)` **nach** dem
    AR-Clamp und drückte extreme Panoramen unter `lower`; jetzt wird zuerst
    die adaptive Höhe gestaucht, dann die Breite im Schnitt aus AR-Spanne
    und Geometrie gewählt. `no_small_photo_ever_outranks_a_large_one`
    ersetzt die strikte Mittel > Klein > Sehr-klein-Kette: auf Seite 2 des
    Golden belegen die AR-Untergrenzen von `g3`/`g4` exakt die Nettobreite,
    das Gewicht hat dort keinen Spielraum mehr (L1.7 „Gewicht weich").
    **Bekannt, offen:** dieses eine Fixture ist dadurch vollständig
    AR-festgenagelt — `Settings.ratios` verändert seinen Plan nicht mehr.
    L1.7 bleibt über `weight_ratios_change_the_layout` (anderes Fixture)
    grün. Gewicht hier wieder wirksam zu machen bräuchte Solver-Slack
    (etwas mehr Weiß) — eigener Task.

### L1.20 — Verschiebbarer Crop-Mittelpunkt (Beschluss 2026-12-09)

20. **Nur der Ausschnitt bewegt sich:** Ziehen ändert `Photo.crop_center`, nie
    `PlacedPhoto.rect_mm`/`SpanPlacement.rect_mm`, Gewicht, Pagination oder das
    Originalbild. `positioned_crop_uv` erhält die Cutout-Größe exakt und klemmt
    `left`/`top` so, dass der Ausschnitt vollständig im Quellbild bleibt. Der
    Crop-Verlust und damit die harte AR-Grenze bleiben unverändert.
21. **Persistenz und Contract:** Der Punkt ist Teil des Fotos in `*.foto.json`
    (Version 1, `#[serde(default)]` für alte Dateien) und überlebt Undo/Redo
    sowie Layout-Neuberechnungen. Preview und Export benutzen denselben
    normalisierten Mittelpunkt; der Export schreibt ihn nach SPEC-19 in die
    `<cutout>`-Offsets. Ein Export-Test prüft Offset, unveränderte
    Ausschnittsgröße und bytegleiche BLOB-Daten.
22. **Ein Undo-Schritt pro Zug:** Die Preview hält den Ziehzustand transient
    und sendet erst beim Loslassen ein Event. Klick ohne Ziehen wählt weiterhin
    das Foto aus; „Bildausschnitt zurücksetzen“ setzt `(0.5, 0.5)`.

### L1.21 — Auto-Modus (Beschluss 2026-12-09)

Der Slice `auto` erzeugt Sektionen aus der zuletzt geöffneten Quelle. Geprüft wird
ohne GUI und ohne echte Immich-Instanz:

23. **Quellenauswahl:** Nur Einträge der aktuellen Quelle werden verwendet;
    zusätzlich eingeblendete, bereits benutzte Projektbilder zählen nicht dazu.
    Pfad-Dedupe ist stabil, standardmäßig werden benutzte Bilder herausgefiltert.
24. **Datumsgruppierung:** Aufnahmetage sind aufsteigend geordnet, undatierte
    Bilder stehen am Ende. Kleine benachbarte Tage werden bis `min_photos`
    zusammengeführt, große Tage bei `max_photos` geteilt. Undatierte Bilder
    werden nicht mit datierten Tagen vermischt.
25. **Feste Bildanzahl:** chronologische Blöcke der Größe `max_photos`, der
    letzte Block darf kleiner sein. Die Reihenfolge bleibt innerhalb des Tages
    durch den Pfad deterministisch.
26. **Seiten und Namen:** `pages = ceil(Fotos / photos_per_page)`, geklemmt auf
    mindestens eine Seite. Datumsnamen verwenden `TT.MM.JJJJ` bzw. Datumsbereiche;
    geteilte gleichnamige Tage erhalten `(1/2)`, `(2/2)`.
27. **Import:** Der Auto-Modus benutzt denselben `photo_from_path`-Pfad wie der
    manuelle Import. Defekte Bilder werden übersprungen; es entstehen keine
    leeren Sektionen. Mindestens ein erfolgreiches Bild markiert das Buch dirty
    und fordert ein neues Layout an.
28. **Immich:** Vor dem Auto-Lauf werden alle ausgewählten Immich-Pfade
    materialisiert. Fehlgeschlagene Downloads werden ausgelassen; erfolgreiche
    Finalbilder ersetzen die Vorschauen am identischen Pfad. Der Lauf ist ein
    einzelner Undo-Schritt.

Die zugehörigen Tests liegen in `src/slices/auto/use_case.rs`,
`tests/auto_create.rs`, `src/slices/photos/tests.rs`,
`src/slices/photos/exif.rs` und `src/slices/immich/tests.rs`. Der tatsächliche
Download einer großen Album-Menge
und die Qualität der Immich-HEIC-Previews bleiben **L4 / menschliche Abnahme**.

### L1.22 — Manuelle Rahmen-Korrektur (Beschluss 2026-12-12)

Der Slice `frames` ergänzt das Auto-Layout um einzeln ziehbare Bildrahmen. Die
Prüfung ist headless; das tatsächliche Drag-Gefühl und die Griffgröße sind L4.

29. **Acht Griffe:** Ein ausgewähltes Foto zeigt Griffe an vier Seiten und vier
    Ecken. Seiten verändern nur Breite oder Höhe, Ecken skalieren proportional.
    Die gegenüberliegende Kante bleibt Anker; `resize_frame` klemmt auf die
    Nutzfläche und die harten AR-Grenzen (`kernel/layout.rs`).
30. **Kein Verlust / keine Überlappung:** Der Solver hält gültige manuelle Rahmen
    fest und ordnet die übrigen Fotos in den freien Regionen neu an. Abstände
    bleiben ≥ `gap_mm`; mehrere manuelle Rahmen werden auf Konflikte geprüft.
    Passt ein manueller Rahmen nicht mit allen anderen Fotos auf die Seite, fällt
    diese Seite vollständig auf das Auto-Layout zurück — kein Foto geht verloren.
31. **Crop bleibt nicht-destruktiv:** Ein neuer Rahmen ändert die Größe des
    `<cutout>`-Viewports; `positioned_crop_uv` bleibt die einzige Quelle. Der
    sichtbare Ausschnitt hat das Rahmen-Seitenverhältnis, die BLOB-Daten bleiben
    vollständig. Ziehen im Bild verschiebt weiterhin nur den Crop-Mittelpunkt.
32. **Persistenz / Undo:** `Photo.manual_frame` ist seiten- oder spread-lokal in
    Millimetern, folgt dem Foto bei einer anderen Auto-Paginierung und wird in
    `*.foto.json` gespeichert. Alte Projekte laden mit `None` (Format Version 1).
    Ein Drag ist ein Undo-Schritt; „Rahmen auf Auto-Layout zurücksetzen" entfernt
    nur den manuellen Rahmen. Ein Wechsel von „über die Falz spannen" verwirft
    einen inkompatiblen Seiten-Rahmen.
33. **Streifen:** Auch ein Foto über der Falz lässt sich ziehen; `fold_x` hält die
    Falz strikt innerhalb des Streifens. Normale Fotos auf einer Streifen-Seite
    können weiterhin manuelle Rahmen haben.
34. **Export:** `LayoutPlan` bleibt der einzige Vertrag. Der Export-Test
    `manual_frame_geometry_and_crop_reach_the_export_unchanged` prüft Position,
    Größe, Cutout und bytegleiche BLOBs. Die Golden-Snapshots bleiben unverändert.

### L1.23 — Tausch-Vorschlag (Beschluss 2026-12-13)

Die Reihenfolge bleibt unverändert; der Vorschlag ist passiv und wird erst nach
einem Badge-Klick angewendet. Headless geprüft, das Badge-Aussehen ist L4.

35. **Same-Section:** `suggest_swap` wählt Partner ausschließlich aus der
    Sektion der schlechtesten Seite (ohne manuelle Rahmen). Ein Test mit einer
    zweiten Sektion prüft, dass beide IDs zur vorgeschlagenen Sektion gehören.
36. **Echter Gewinn:** Der Kandidat wird nur vorgeschlagen, wenn der echte
    Solverlauf die Gesamtfüllung verbessert und die schlechteste Seite nicht
    verschlechtert; `gain > 0` und `< 100`. Deterministisch (zweimaliger Aufruf
    liefert denselben Vorschlag), ohne RNG/GA.
37. **Kein Blockieren:** Die Suche läuft in `std::thread` + `mpsc`; überholte
    Ergebnisse (Buchstand hat sich geändert) werden verworfen. `HintState.start`
    verhindert parallele Läufe.
38. **Ein Undo-Schritt:** `PhotosSwap` tauscht genau zwei Fotos derselben
    Sektion, markiert das Buch dirty, löst genau ein `RequestLayout` aus;
    unbekannte IDs ändern nichts. Der Tausch wird nicht in `*.foto.json`
    gespeichert (er ist einfach eine neue Reihenfolge).

### L1.24 — Relative Größen statt Gewichte (Beschluss 2026-12-14)

`PhotoSize` ersetzt `Weight`: Der Wert ist ein Anteil der **längeren Nutzachse
des Blatts** — bei einem Hochkantbild die Nutzhöhe, bei einem Querformatbild
die Nutzbreite. Headless geprüft in `kernel::model`, `slices::sizes` und
`slices::layout::tests`.

39. **Vier Stufen:** `Full = 1,0`, `ThreeQuarter = 0,75`, `Half = 0,5`,
    `Quarter = 0,25`. Die drei kleineren sind weiche Flächenschlüssel
    (`ratio = extent`), gedeckelt durch `frame_aspect_bounds_with_cap`.
    `Settings.ratios` und der Slice `weights` gibt es nicht mehr.
40. **`Full` ist hart:** der Rahmen spannt die volle Nutzhöhe (Hochkant)
    bzw. Nutzbreite (Quer), behält aber auf der anderen Achse die **native
    Aspect Ratio** (ausdrückliche Nutzer-Freigabe 2026-12-14, Präzisierung
    gegenüber dem ersten „Cover, Cap hart"-Entscheid). Dadurch bleibt echter
    Platz für weitere Bilder daneben; die Rahmen fließen um den festen Rahmen
    herum (kein Singleton-Zwang). Orientierungsregel und Cap bleiben hart,
    der `<cutout>` bleibt nicht-destruktiv und verschiebbar (SPEC-11/19).
    Kollidieren mehrere `Full`-Rahmen, werden die späteren deterministisch
    zurückgenommen — kein Foto geht verloren und keines wird in einen
    3×4-mm-Rest gequetscht. Seiten mit festen Rahmen sind von der Bündigkeits-
    invariant L1.6 ausgenommen (wie manuell gezogene Rahmen).
41. **Invarianten bleiben:** Für alle Seiten gelten weiterhin L1.1–L1.6
    (kein Überlappen, Ränder, `gap_mm`, AR-Kappe, Bündigkeit, weiche
    Reihenfolge). Die Golden-Fixtures `layout_golden.json` und
    `minimal.data.mcf.xml` wurden bewusst neu erzeugt; die expliziten
    Fitness-Schranken aus L1.17 bleiben eingehalten.
42. **Rückwärtslesbarkeit:** Alte `*.foto.json` mit `"weight": "Large" |
    "Medium" | "Small" | "Tiny"` laden über Serde-Aliase als `Full |
    ThreeQuarter | Half | Quarter`; neue Projekte schreiben `size` und
    bleiben ohne das Feld kompakt lesbar.

### L1.25 — Passiver Hinweis „Seite hinzufügen" (Beschluss 2026-12-14)

Wie der Tausch-Hinweis (L1.23) rein, deterministisch und passiv; das
Badge-Aussehen ist L4. Geprüft in `slices/layout/suggest.rs`,
`slices/layout/use_case.rs` und `kernel/state.rs`.

43. **Echter Solver-Vergleich:** Für jede Sektion mit Fotos und `pages < 250`
    wird ein vollständiger `solve` mit `pages + 1` gerechnet. Der Hinweis
    erscheint nur, wenn die freie Fläche **sinkt**, der gewichtete Crop-Verlust
    um höchstens 0,02 schlechter wird und die Gesamt-Fitness um mindestens 2 %
    steigt. Zwei Aufrufe liefern denselben Vorschlag (kein RNG/GA).
44. **Nicht destruktiv:** Ohne Klick bleibt `Section.pages` unverändert; der
    Hinweis ist nicht im `*.foto.json` gespeichert. `AppState::touch()` verwirft
    ihn bei jeder Buchänderung, der Worker verwirft überholte Ergebnisse per
    Buchstand-Vergleich.
45. **Ein Undo-Schritt:** Der Badge-Klick löst `SectionPagesChanged(id,
    pages + 1)` aus; die bestehende Slice-Logik klemmt auf `1 … 250` und
    markiert das Buch dirty. Genau ein Undo-Schritt stellt die alte Seitenzahl
    wieder her.

### L1.26 — Immich-Herkunft im Projekt (Beschluss 2026-12-15)

Portable Projekte mit Immich-Bildern; geprüft in
`slices/project/store.rs`, `slices/photos/tests.rs` und
`slices/immich/tests.rs` (HTTP nur gegen lokalen Mock, nie echte Instanz).

46. **Persistenz:** `Photo.immich` speichert `asset_id`, `needs_original` und
    `extension`, serialisiert aber `None` nicht. Alte `*.foto.json` laden mit
    `None`; Basis-URL und API-Key tauchen nie im Projekt-JSON auf.
47. **Nachladen auf anderem Rechner:** Beim `BookLoaded` prüft `main.rs`, ob
    ein Immich-Foto lokal fehlt, und lädt es über die lokale `immich.json` in
    `immich/assets/<asset-id>.<endung>` (atomar, Parent-Verzeichnis wird
    angelegt). Vorhandene Dateien bleiben unberührt; `/original` vs.
    Preview-JPEG folgt der gespeicherten Referenz.
48. **Pfad-Sicherheit und UI:** Asset-ID und Endung werden für den Cache-Pfad
    bereinigt (nur bekannte Bildendungen, kein `..`-Ausbruch). Während des
    Nachladens werden keine Fehler-Thumbnails für fehlende Immich-Pfade
    angefordert. Erfolgreiche Downloads aktualisieren `Photo.path` und
    Ablage-Eintrag, markieren das Buch dirty und erzeugen keinen Undo-Schritt;
    Fehler erscheinen in der Statuszeile.
49. **Neue Bilder:** Beim manuellen Ablegen, Schnelleinfügen und Auto-Modus
    erhalten Bilder der geöffneten Immich-Quelle ihre Referenz, damit ein
    späteres Speichern sie portabel macht.

## L2 — `.mcfx`-Export

### `cargo test --test export_roundtrip`

Erzeugt eine `.mcfx` aus einem Fixture-Buch, liest sie mit `rusqlite` zurück und prüft:

| # | Prüfung | SPEC |
|---|---|---|
| 1 | `PRAGMA integrity_check` → `ok` | SPEC-01 |
| 2 | `PRAGMA application_id` → `0x43455745` („CEWE") | SPEC-02 |
| 3 | Schema exakt `Files(Filename TEXT PRIMARY KEY, Data BLOB, LastModified INTEGER)` | SPEC-03 |
| 4 | Rows `data.mcf`, `folderid.xml` vorhanden; `data.mcf` parsebar; Root `<fotobook>` | SPEC-04 |
| 5 | `art_id`, `productname`, `article_name`, `folderID`, `articleConfig`, Cover/Spine-`bundlesize` **hashgleich zum Template** | SPEC-05 |
| 6 | `bundlesize` ganzzahlig | SPEC-09 |
| 7 | `normalpages == sum(section.pages)` nach Padding; `totalpages == normalpages + 5` | SPEC-10 |
| 8 | Reihenfolge der `page`-Elemente + `pagenr`-Sequenz | SPEC-06/07/08 |
| 9 | Koordinaten ≥ 0, ≤ Spread-Grenzen; `rotation="0"`; `zposition` monoton | SPEC-11 |
| 10 | Jeder `safecontainer:/…`-Verweis → existierende BLOB-Zeile → gültiges JPEG/PNG | SPEC-12 |
| 11 | `cutout.scale > 0`, keine `NaN`/`Inf`, `left`/`top` finite (signierte 0,1-mm-Offsets; Crop-Viewport bleibt nicht-destruktiv) | SPEC-11/19 |
| 12 | `data.mcf` Snapshot == `validation/fixtures/minimal.data.mcf.xml` | — |
| 13 | **Eingebettete Vorlage (SPEC-24):** Nach Löschen der externen `.mcfx` exportiert das Projekt standalone; `data.mcf` ist ungepaddet, `data.mcf~` fehlt im Projekt; eine Maßabweichung blockiert den Export. | SPEC-24 |

**Standalone-Projekt (SPEC-24):** Der Test
`selecting_a_template_embeds_a_compact_standalone_profile` hängt an der Vorlage
4 MiB Padding und eine 1-MiB-Backup-Zeile an, übernimmt sie per `TemplateChanged`,
löscht die Originaldatei und exportiert anschließend nur aus dem Projekt-JSON.
Geprüft werden: eingebettetes XML < 1 MB, keine `data.mcf~`-Zeile, übernommene
Seitenmaße, erfolgreicher `verify`-Lauf und das Entfernen der Vorlage ohne
Maßverlust. `export_blocks_when_project_dimensions_do_not_match_the_embedded_template`
sichert die harte Maßprüfung vor dem Export ab.

**Erste Buchseite (SPEC-23):** Checks 8–11 gelten für die normalen Seiten **und** das
öffnende `emptypage pagenr="0"`, das die Areas der ersten Buchseite trägt. Der
`normalpage pagenr="1"` bleibt leer.

**Streifen (M4):** Ein `SpanPlacement` wird als zusätzliche `<area>` auf den
**geraden Carrier** des Spreads gelegt (SPEC-08), in Spread-Koordinaten ohne
`x`-Offset. Die Checks 8–11 gelten unverändert (`left ≥ 0`, `left+width ≤
spread_w`, `cutout.scale > 0`, `zposition` monoton, vollständiger BLOB). Der
Test `slices/export_cewe::tests::spanning_photo_is_exported_across_the_fold`
prüft `left < W < left+width` und fährt `verify` auf die exportierte `.mcfx`.
Ohne Streifen bleibt der `data.mcf`-Snapshot unverändert.

### Externe Orakel (das „CEWE öffnet es" für Agenten)

```powershell
# 1) Unabhängiger Reader → PDF (headless, Exit-Code ist das Signal)
& C:\tools\cewe2pdf\.venv\Scripts\python.exe C:\tools\cewe2pdf\cewe2pdf.py buch.mcfx
# → Exit 0, buch.pdf existiert, Größe > 0

# 2) Seitenzahl plausibel?
pdfinfo buch.pdf | Select-String '^Pages:'   # oder: qpdf --show-npages buch.pdf
# → erwartete Anzahl Spreads/Einzelblätter (Toleranz laut Fixture)

# 3) Zweiter unabhängiger Reader aus demselben Projekt (Modulaufruf)
Push-Location C:\tools\cewe2pdf
& C:\tools\cewe2pdf\.venv\Scripts\python.exe -m utilities.mcfxextract.mcfxextract buch.mcfx -o .\unpacked
Pop-Location
# → data.mcf + alle Bilder vorhanden, Bilder bytegleich mit unseren Quellen

# 4) SQLite direkt
sqlite3 buch.mcfx "PRAGMA integrity_check; PRAGMA application_id; .schema Files"
```

**Wichtig:** `cewe2pdf` ist GPL-3.0. Es wird **ausschließlich als externer Prozess** aufgerufen,
nie als Crate-Dependency, nie wird Code kopiert. `deny.toml` bleibt damit sauber.
Wenn Python/Cairo/`cewe2pdf` fehlen: Report-Eintrag `oracle: nicht verfügbar` — **kein**
„bestanden".

### Was L2 ausdrücklich *nicht* beweist

Dass die dm-GUI das Projekt öffnet, dass die Seitenzuordnung stimmt, dass der Bestell-Upload
durchgeht. Dafür L3.

---

## L3 — Template-Probe (M3a)

### Artefakte

| Datei | Erzeugt von | Inhalt |
|---|---|---|
| `validation/probe/kalibrierung.mcfx` | Agent (`cargo run --bin probe`) | pro Einzelblatt ein Foto mit großer Nummer + linker/rechter Randmarker |
| `validation/probe_expected.toml` | Agent (eingecheckt) | erwartete `seen_on`-Zuordnung, Carrier-Regel, `normalpages` |
| `validation/probe_result.toml.template` | eingecheckt | leeres Schema |
| `validation/probe_result.toml` | **Mensch** | Beobachtung aus dm Fotowelt, eingecheckt als Beweis |

### Ablauf

1. Agent erzeugt Kalibrierungsbuch + `probe_expected.toml` und **öffnet nichts selbst**.
2. Mensch: dm Fotowelt 8.1.3 starten → `Meine Projekte` → `kalibrierung.mcfx` öffnen →
   für jede Seite notieren, ob die Nummer links, rechts oder gar nicht erscheint →
   **zusätzlich prüfen, ob der `<cutout>`-Ausschnitt wie erwartet sichtbar und im Bild
   verschiebbar ist (SPEC-19, `inferred`)** → `probe_result.toml` füllen (`dm_version`,
   `date`, `opened`, `carrier_confirmed`, `observed[]`).
3. Agent: `cargo test --test probe_consistency` vergleicht Erwartung ↔ Beobachtung.
4. Abweichung ⇒ `page_mapper.rs` korrigieren, Spec aktualisieren, **Probe wiederholen**.
   M3b bleibt bis dahin gesperrt.

### Harte Beweisregel

> Ein Task darf nur dann als „dm-kompatibel" / „öffnet in dm" markiert werden, wenn
> `validation/probe_result.toml` existiert, `opened = true`, `carrier_confirmed = true`,
> `dm_version` gesetzt ist **und** `probe_consistency` grün ist.
>
> Fehlt die Datei oder ist `opened = false`, ist die korrekte Formulierung:
> **„Headless validiert (L0–L2), GUI-Öffnen in dm ausstehend (L3)."**

---

## L4 — Menschliche Abnahme (nie automatisiert)

- Druckqualität / Schärfe / Farben
- Auflösungswarnungen der dm-Software
- Warenkorb, Bestell-Upload, Filialabholung
- Reklamation

Dürfen in keinem automatisierten „Done", keinem CI-Job und keinem Agenten-Report als „bestanden"
auftauchen.

---

## Task-Report-Pflicht

Jeder Task endet mit einem Block:

```
Validiert:
  powershell -NoProfile -File scripts/l0.ps1   exit 0  (L0 GRUEN)
    cargo fmt --all -- --check                    exit 0
    cargo clippy --all-targets --all-features -- -D warnings   exit 0
    cargo test --all-targets                     exit 0
    cargo deny check                             exit 0 | nicht verfügbar
  [taskspezifisch: L1 / L2 / Oracle / L3 ...]  exit … | nicht verfügbar
Offen: ...
```

Fehlt ein Pflichtcheck → Task ist **nicht Done**, egal wie fertig der Code wirkt.

---

## CI-Abbildung

`.github/workflows/ci.yml`:

- `lint-test`: L0 (`fmt`, `clippy -D warnings`, `test`, `cargo deny check`).
- `oracle`: optional, nur wenn `cewe2pdf`-Fixture vorhanden + Python/Cairo verfügbar.
  Fehlende Tools ⇒ Job `skipped` mit Begründung, nie `success` ohne Ausführung.
- `probe-contract`: prüft **Konsistenz** einer eingecheckten `probe_result.toml` gegen
  `probe_expected.toml`. CI öffnet nie eine GUI.
