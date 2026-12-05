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

## L1 — Layout & Preview

Golden-Tests in `tests/layout_goldens.rs` mit **rein deterministischem Solver** (DP über
Zeilen-Partitionen; kein GA, kein RNG, daher kein Seed nötig). Snapshots liegen in
`validation/fixtures/` und sind diffbar.

Invarianten (pro `LayoutPlan`, als `assert!` im Test):

1. Keine zwei `PlacedPhoto.rect_mm` überlappen sich (ε = 1e-6).
2. Alle Rects liegen innerhalb der Seite abzüglich `margin_mm` (außen) bzw. `gutter_mm` (innen).
3. Gemessener Abstand zwischen benachbarten Rects ≥ `gap_mm − ε`.
4. **Kein Strecken:** der über `cover_crop_uv` abgeleitete, sichtbare `<cutout>`-Ausschnitt
   hat dasselbe Seitenverhältnis wie das `rect` (± 1e-6) und liegt vollständig im Bild
   (UV in 0..1). Die Bilddaten bleiben unangetastet; das `rect` beschreibt nur den Rahmen
   und **darf** vom nativen Foto-Seitenverhältnis abweichen (nicht-destruktiver Crop-Viewport).
5. **Weiche Reihenfolge** (Beschluss 2026-12-03, ersetzt „Reihenfolge erhalten"):
   Stufe A liefert zusammenhängende Blöcke ⇒ die **Seitenzuordnung** folgt der Reihenfolge
   in `Section.photos` (Bild weit nach hinten schieben ⇒ andere Seite der Sektion), und
   jedes Foto wird genau einmal platziert. Innerhalb einer Seite ist die Reihenfolge der
   `photo_id`s **nach Gewicht fallend**; die Ursprungsreihenfolge wirkt nur als Tie-Break
   bei gleichen Gewichten. Feines Verschieben innerhalb einer Seite ändert die Größe nicht.
6. **Bündigkeit:** Fotos einer Zeile teilen `y`, Höhe und Start-`x`; Zeilen beginnen an der
   linken Nutzfläche. Damit gibt es durchgehende Zeilenlinien statt versetzter Einzel-Slots.
   *Ausnahme:* Auf Bild-Blättern (M4, L1.13) beginnen Zeilen an ihrer Region, also auch
   rechts des mittigen Bildes — nicht zwingend an der linken Nutzfläche.
7. **Gewicht vor Reihenfolge** (Beschluss 2026-12-03, ersetzt L1.7 vom 2026-12-01):
   `Settings.ratios` sind der **primäre Flächenschlüssel**. **Pro Einzelblatt** ist die
   Rahmenfläche proportional zum Gewicht (`A_i = W_zeile · H_verfügbar · w_i / Σw`, bis auf
   den kleinen Lückenanteil der Zeile); eine Änderung der `ratios` muss den Plan verändern,
   und ein „Groß"-Rahmen muss größer sein als ein „Klein"-Rahmen derselben Seite —
   unabhängig vom nativen Seitenverhältnis. Ein Blatt mit nur einem Foto füllt es
   vollständig (L1.10), daher gilt die Proportionalität nicht über Seitengrenzen hinweg.
    Die frühere weiche Präferenz (nur Kostenterm) und die noch ältere harte
   ±20 %-Flächenbindung sind damit abgelöst: letztere erzwang 2026-12-01 ohne Crop-Viewport
   gleiche Flächen und versetzte, lückenhafte Layouts; mit dem nicht-destruktiven
   `<cutout>` (Stufe B) ist die Flächenproportionalität ohne Lücken/Strecken möglich.
8. Jede der `pages` Einzelblätter hat ≥ 1 Area (außer markierte Leerseiten aus dem Padding).
9. `sum(section.pages) == LayoutPlan.pages.len()`.
10. **Füllgrad:** Standard-Fixture ≥ 70 % je Seite, Screenshot-Regression ≥ 80 % je Seite,
    Golden-Mittelwert ≥ 70 %. Ein einzelnes Foto nutzt die **volle** Slot-Fläche (kein
    `FILL`-Deckel): Zeilenhöhe ∝ Gewichtssumme, Breite ∝ Einzelgewicht. Da der Crop-Viewport
    die Rahmen füllt, ist der Füllgrad die belegte **Rahmen**fläche; die Bilddaten selbst
    bleiben vollständig (kein destruktives Cropping).

Property-Tests (fest verdrahteter LCG-Seed, ab M2): zufällige Bildanzahlen/Gewichte/Pages ⇒
Invarianten halten.

### L1.11 — Doppelseiten & Streifen über die Falz (M4)

Zusätzliche, headless geprüfte Invarianten (`kernel/layout.rs`,
`slices/layout/tests.rs`, `slices/preview/tests.rs`, `tests/layout_goldens.rs`):

11. **Globale Paarung:** `spread_indices(n)` liefert `(None, 0)`, `(1,2)`,
    `(3,4)…` — Seite 1 allein **rechts**, Paarung auch über Sektionsgrenzen
    (`page_section_indices`). `PageLayout.page_index` ist die globale
    1-basierte Seitenzahl; links im Spread liegt eine gerade, rechts eine
    ungerade Seite (Gutter zeigt zur Falz).
12. **Bild mittig über der Falz:** Für jedes `plan.spans` gilt
    `rect.x < W < rect.right()` und `0 ≤ rect ≤ 2W × H`; `spread_index` ist ein
    voller Spread. Die Falz liegt in der Bildmitte (`(x + right())/2 ≈ W`), die
    Breite folgt der nativen Aspect Ratio (`rect.aspect()` ≈ Bild-AR, **kein**
    Vollbreit-Zwang; nur Panoramen werden breiter). Jedes Foto ist genau
    **einmal** platziert (Area **oder** Streifen). `Photo.span` überlebt den
    `*.foto.json`-Roundtrip; alte Dateien ohne Feld laden (`#[serde(default)]`).
13. **Kein Überlappen:** Die Areas der beiden Bild-Blätter liegen in bis zu
    drei Regionen je Blatt — oberhalb, unterhalb **und links/rechts neben**
    dem Bild (Nutzerbeschluss 2026-12-04; gewichtsdichte-balanciert verteilt)
    —, alle mit `gap_mm` Abstand. In Spread-Koordinaten (rechtes Blatt:
    `x + W`) überlappt **keine** Area das Bild-Rechteck (2D-Prüfung, nicht
    nur y-Bereich). Der Golden-Snapshot bleibt bytegleich
    (`skip_serializing_if` bei leerer `spans`).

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
| 11 | `cutout.scale > 0`, keine `NaN`/`Inf`, `width`/`height` > 0, `left`/`top` ≥ 0 (Crop-Viewport innerhalb des Bildes) | SPEC-11/19 |
| 12 | `data.mcf` Snapshot == `validation/fixtures/minimal.data.mcf.xml` | — |

**Streifen (M4):** Ein `SpanPlacement` wird als zusätzliche `<area>` auf den
**geraden Carrier** des Spreads gelegt (SPEC-08), in Spread-Koordinaten ohne
`x`-Offset. Die Checks 8–11 gelten unverändert (`left ≥ 0`, `left+width ≤
spread_w`, `cutout.scale > 0`, `zposition` monoton, vollständiger BLOB). Der
Test `slices/export_cewe::tests::spanning_photo_is_exported_across_the_fold`
prüft `left < W < left+width` und fährt `verify` auf die exportierte `.mcfx`.
Ohne Streifen bleibt der `data.mcf`-Snapshot unverändert.

### Externe Orakel (das „CEWE öffnet es" für Agenten)

```bash
# 1) Unabhängiger Reader → PDF (headless, Exit-Code ist das Signal)
python /pfad/zu/cewe2pdf/cewe2pdf.py buch.mcfx
# → Exit 0, buch.pdf existiert, Größe > 0

# 2) Seitenzahl plausibel?
pdfinfo buch.pdf | grep Pages          # oder: qpdf --show-npages buch.pdf
# → erwartete Anzahl Spreads/Einzelblätter (Toleranz laut Fixture)

# 3) Zweiter unabhängiger Reader aus demselben Projekt
python /pfad/zu/cewe2pdf/utilities/mcfxextract/mcfxextract.py buch.mcfx ./unpacked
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
