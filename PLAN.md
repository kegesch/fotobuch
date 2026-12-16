# fotobuch — Plan v1

> Eine schlanke Rust-Desktop-App, die Fotobücher als **dm/CEWE `.mcfx`-Projektdatei** erzeugt.
> Sektionen → Bilder → relative Größen → automatische Anordnung → Preview → Export.
> Keine Texte, keine Dekoration, keine alternativen Layouts; Bilder werden
> nicht-destruktiv per `<cutout>`-Viewport in ihre Rahmen eingepasst.

**Status:** M−1 bis M4 **implementiert** (VSA-Slices, Layout/Preview, Pagination,
`.mcfx`-Export, Undo/Redo, L1-Goldens + L2-Roundtrip grün). **Nicht abgeschlossen:**
L3 — `validation/probe_result.toml` muss von einem Menschen in dm Fotowelt 8.1.3
gefüllt werden. Ohne diese Datei gilt ausschließlich:
*„Headless validiert (L0–L2), GUI-Öffnen in dm ausstehend.“* Das L2-Orakel
(`cewe2pdf` + `pdfinfo`) ist seit 2026-12-09 installiert und mit einem
Upstream-Fixture gesmoket; das ist kein Nachweis für einen dm-kompatiblen Export.

**Neu (2026-12-03, M4+): Doppelseiten & Falz-Streifen.** Zwei Seiten gehören
immer zusammen: die Vorschau zeigt das ganze Buch als **globale** Folge von
Doppelseiten mit sichtbarer Falz — auch über Sektionsgrenzen hinweg, **Seite 1
beginnt rechts** (einzelne rechte Seite). Fotos können optional als „über die
Seitenmitte spannend" markiert werden (`Photo.span`); der Solver legt sie als
Streifen über die Falz (`LayoutPlan.spans`), die übrigen Fotos füllen den Platz
rundherum (oben, unten, links/rechts daneben). Details in Kapitel 3c.

**Neu (2026-12-06, Layout-Reform):** Harte **Seitenverhältnis-Regel** für alle
Rahmen (`kernel::layout::frame_aspect_bounds`): kein Orientierungswechsel, Crop
höchstens 1,5× über das native Maß. `PhotoSize` bleibt Flächenschlüssel, wirkt aber
**weich** innerhalb dieser Grenzen. Das mittige Falzbild **wächst adaptiv**, wenn
wenige Restbilder da sind (bis zur vollen Nutzhöhe), und die Regionen drumherum
sind nicht mehr breit-flach. Details in Kapitel 3 / 3c und `docs/VALIDATION.md`
L1.14. Betroffene Goldens (`layout_golden.json`, `minimal.data.mcf.xml`) wurden
bewusst neu erzeugt.

**Neu (2026-12-07, M5 — Immich-Quelle):** Als **zusätzliche** Option zu
„Ordner öffnen…" kann ein Album aus einer selbst gehosteten Immich-Instanz
geöffnet werden (ausdrückliche Nutzer-Freigabe für die Scope-Erweiterung).
Neuer Slice `src/slices/immich/` mit `ui.rs · client.rs · use_case.rs ·
store.rs · mod.rs · tests.rs`. Ablauf: Basis-URL + API-Key in eigener
Config-Datei → `GET /api/albums` → Album wählen → `GET /api/albums/{id}` →
Bild-Assets (`type == "IMAGE"`, unterstützte MIME-Typen) per
`GET /api/assets/{id}/original` **einmalig** in einen lokalen Snapshot-Cache →
`main.rs` ruft `photos::use_case::open_folder` auf das Verzeichnis. **Keine**
Änderung an `Photo`, am `*.foto.json`, an EXIF/Thumbnails/DnD oder am
`.mcfx`-Export. Details: [`AGENTS.md`](AGENTS.md) §1/§8.

**Korrektur 2026-12-07 (echter Test gegen Immich 3.4.2):** v3 hat `assets`
aus `AlbumResponseDto` entfernt ([Migrationsguide](https://immich.app/blog/v3-migration));
die Asset-Liste kommt paginiert aus `POST /api/search/metadata` mit `albumIds`
(Inline-Antwort bleibt v2-Fallback). Außerdem fordert die Composition Root
während laufender Aufträge `ctx.request_repaint()` an — eframe geht sonst in
den Wartezustand und das Worker-Ergebnis wird nie abgeholt (endloser Spinner).
Downloads laufen mit 4 Threads und melden `n/m`-Fortschritt; HTTP 401/403
werden als Hinweis auf fehlende API-Key-Rechte übersetzt.

**Korrektur 2026-12-08 (Sortierung + Zählung, echter Test gegen 3.4.2):** Die
Suchantwort folgt der Album-Einstellung `order` (`desc` ⇒ neuestes zuerst).
Die App sortiert jetzt abschließend selbst **aufsteigend nach `fileCreatedAt`**
(ältestes zuerst) — verifiziert, dass Immich genau dieses Feld für die
Albumreihenfolge nutzt (`localDateTime` weicht wegen gemischter Zeitzonen-
Offsets ab). Gleichstände werden per Asset-ID deterministisch aufgelöst.
Gleichzeitig meldet die Statuszeile `n von m Bild-Assets` und weist
übersprungene Formate separat aus: im Testalbum `5896e237-…` („JGA",
`assetCount=286`) sind es 279 Bild-Assets + 8 Videos, davon 167 HEIC und
112 JPEG ⇒ damals genau 112 Bilder in der Ablage.

**Neu (2026-12-09): Auto-Modus.** Über „Auto-Modus" in der Kopfzeile werden aus
der zuletzt geöffneten Bildquelle Sektionen erzeugt. Standard ist eine hybride
Gruppierung nach **Aufnahmedatum**: kleine benachbarte Tage werden bis zur
Mindestgröße zusammengeführt, große Tage bei der maximalen Sektionsgröße
geteilt. Alternativ gibt es chronologische Blöcke mit fester Bildanzahl. Die
Seitenzahl wird aus „Fotos pro Seite" berechnet; standardmäßig werden nur noch
nicht benutzte Bilder verwendet und neue Sektionen angehängt. Ordner liefern
den Tag aus EXIF (`DateTimeOriginal`/`DateTimeDigitized`/`DateTime`), Immich aus
`localDateTime` mit Fallback auf `fileCreatedAt`. Bei Immich werden die
Finalbilder **vor** dem Sektionsaufbau atomar nachgeladen, damit keine
Vorschaubilder in den Export gelangen. Der komplette Lauf ist ein Undo-Schritt.
Details: [`docs/VALIDATION.md`](docs/VALIDATION.md) L1.21.

**Neu (2026-12-09): Crop-Mittelpunkt verschieben.** In der Doppelseiten-Vorschau
lässt sich jedes bildgefüllte Foto mit gedrückter Maustaste innerhalb seines
Rahmens ziehen. Der dadurch bestimmte Bildmittelpunkt wird pro Foto in der
Projektdatei gespeichert, bleibt über Neuberechnungen hinweg erhalten und setzt
im Export nur die `<cutout>`-Offsets (SPEC-19). Rahmen, Originalbilddatei und
BLOB bleiben unverändert; „Bildausschnitt zurücksetzen“ stellt die Mitte wieder
her. Die Projektdatei bleibt Version 1 — alte Dateien laden mit zentriertem
Standardwert.

**Neu (2026-12-12): Standalone-Projekt mit eingebetteter Vorlage.** Die
`*.foto.json` bleibt ohne externe dm-Vorlage lad- und bearbeitbar. Beim
Übernehmen einer Vorlage werden die für den Export benötigten Daten kompakt
eingebettet: ungepaddetes `data.mcf`-XML plus alle `Files`-Zeilen außer der
optionalen Backup-Zeile `data.mcf~` (SPEC-24). Padding und Backup bleiben
draußen, Cover/Spine/Produktfelder bleiben erhalten. Der Export rekonstruiert
die `.mcfx` daraus und benötigt die Originaldatei nicht mehr; der Pfad ist nur
ein Herkunftsmarker. „Vorlage entfernen“ behält die Seitenmaße und schaltet sie
wieder manuell. Details: `docs/VALIDATION.md` L2, SPEC-24.

**Neu (2026-12-12): Manuelle Rahmen-Korrektur.** Zusätzlich zum Auto-Layout
läs sich jedes ausgewählte Foto an acht blauen Griffen ziehen: Seiten verändern
Breite oder Höhe, Ecken skalieren proportional. Die harten AR-Grenzen, Ränder
und Abstände bleiben erhalten; die übrigen Fotos werden automatisch um den
manuellen Rahmen herum neu angeordnet. Der Crop bleibt ein nicht-destruktiver
`<cutout>`-Viewport. Der Rahmen wird pro Foto seiten-/spread-lokal in mm
gespeichert, folgt dem Foto bei späterer Auto-Paginierung und ist ein Undo-Schritt.
In den Bildoptionen lässt er sich auf Auto-Layout zurücksetzen. Wenn nicht mehr
genug Platz für alle Fotos bleibt, verwendet die betroffene Seite weiterhin das
Auto-Layout. Details: [`docs/VALIDATION.md`](docs/VALIDATION.md) L1.22.

**Neu (2026-12-13, ausdrückliche Nutzer-Freigabe): Tausch-Vorschlag statt
automatischer Umordnung.** Der Nutzer möchte die chronologische Reihenfolge
nicht verändern, aber erfahren, wenn ein Tausch **innerhalb derselben Sektion**
die Seitenfüllung verbessert. `layout::suggest::suggest_swap` ist eine reine,
deterministische Funktion: Sie betrachtet die schlechteste Seite ohne manuelle
Rahmen, probt Täusche mit anders orientierten Fotos derselben Sektion und
vergleicht echte Solver-Läufe. Die Suche läuft in einem `std::thread` (kein
Async-Framework), überholte Ergebnisse werden verworfen. Das Ergebnis liegt als
`SwapHint` im `AppState` (kein Persistenzformat, neuer Kernel-Typ mit dieser
Begründung). In der Vorschau trägt das betroffene Foto ein kleines blaues Badge
oben rechts; Hover nennt den Partner und den Füllgradgewinn, ein Klick sendet
`PhotosSwap` als **einen** Undo-Schritt. Die Reihenfolge bleibt bis zum Klick
unverändert (L1.5); der Solver selbst ändert sich nicht, es gibt keine neuen
Goldens. Details: [`docs/VALIDATION.md`](docs/VALIDATION.md) L1.23.

**Neu (2026-12-14, ausdrückliche Nutzer-Freigabe): Relative Größen statt
Gewichte.** Die Größenangabe pro Foto ist kein weicher Flächenschlüssel mehr,
sondern ein Anteil der **Seitenmaße**, getrennt nach Bildorientierung: Hochkant
bezieht sich auf die Nutzhöhe, Quer auf die Nutzbreite. `Full` (1,0) ist eine
**fixe Constraint** — das Bild geht über die volle Achse, die andere Achse
bleibt bei **nativer Aspect Ratio** (ausdrückliche Nutzer-Freigabe 2026-12-14,
Präzisierung des ersten „Cover"-Entscheids), damit daneben Platz für weitere
Bilder entsteht. Die harte AR-Kappe bleibt unverändert, der `<cutout>` bleibt
nicht-destruktiv. Die kleineren Stufen `ThreeQuarter` (0,75), `Half` (0,5) und
`Quarter` (0,25) bleiben weiche Flächenschlüssel. Die übrigen Fotos fließen um
die festen Rahmen herum; kollidieren mehrere `Full`-Rahmen, wird der spätere
Constraint deterministisch zurückgenommen (kein Foto-Verlust, kein Quetschen). `Weight`/`Settings.ratios` und der Slice `weights` entfallen;
alte `*.foto.json` laden die Gewichtsnamen über Serde-Aliase (`Large` → `Full`
usw.). Der Slice `sizes` besitzt UI, Logik und Tests. Details:
`docs/VALIDATION.md` L1.24.

**Neu (2026-12-14, ausdrückliche Nutzer-Freigabe): passiver Hinweis „Seite
hinzufügen".** Neben dem Tausch-Hinweis berechnet `layout::suggest::suggest_page`
für jede Sektion einen echten Solver-Lauf mit `pages + 1`. Nur wenn Weißfläche
sinkt, der Crop nicht nennenswert schlechter wird und die Gesamt-Fitness um
mindestens 2 % steigt, erscheint an der Sektion ein Badge (`+ Seite? (+x %)`).
Der Klick fügt genau eine Seite ein (ein Undo-Schritt); ohne Klick bleibt
`Section.pages` unverändert. Die Suche läuft wie der Tausch-Hinweis in einem
`std::thread` + `mpsc`, überholte Ergebnisse werden verworfen. Das Ergebnis
liegt als `PageHint` im `AppState` (kein Persistenzformat). Details:
`docs/VALIDATION.md` L1.25.

**Korrektur 2026-12-08, zweiter Teil (Lazy Loading, ausdrückliche
Nutzer-Freigabe):** Der Nutzer möchte in der Sidebar **immer Previews** und
den Download erst **beim Drop in die Sektion**; für HEIC „download + jpg
convert". Umgesetzt: `load_previews` lädt für **alle** 279 Bild-Assets nur
`thumbnail?size=thumbnail` (WebP, ~250 px) in `cache_root()/previews/…`; der
neue `Materializer` lädt beim Drop `/original` bzw. für HEIC/RAW/AVIF
`thumbnail?size=preview` (das serverseitig konvertierte JPEG) und ersetzt die
Datei per `.part` + `fs::rename` **am identischen Pfad**. `main.rs` verzögert
`PhotosAdd` bis zum Ergebnis, damit Maße/EXIF/`.mcfx`-BLOB immer die vollen
Bytes sehen; bereits materialisierte Dateien werden beim erneuten Öffnen
nicht überschrieben. `photos::thumbcache::decode_thumbnail` rät das Format
aus Magic Bytes, weil Vorschau-Bytes temporär unter der Finalendung liegen.
Echter Smoke-Test: 279/279 Vorschaubilder in 5,9 s / 6,6 MB, 2 Drops in
251 ms, `DECODE_OK`, `AUFSTEIGEND=true`. **Alle 279** statt 112 sichtbar.
HEIC-Finalbilder sind 1440×1920 JPEG — Qualität für große Rahmen bleibt L4.

**Neu (2026-12-12): Persistenter Thumbnail-Cache.** Der `photos`-Slice speichert
fertige 256-px-Thumbnails zusätzlich zum RAM-Cache im OS-Cache-Verzeichnis
(`%LOCALAPPDATA%\fotobuch\thumbnails` bzw. `$XDG_CACHE_HOME/fotobuch/thumbnails`).
Der Schlüssel enthält kanonischen Pfad, Dateilänge und Änderungszeit; veränderte
Originale erhalten dadurch automatisch ein neues Thumbnail. Defekte Cache-Einträge
werden ignoriert und aus dem Original neu erzeugt. Dadurch müssen beim Öffnen eines
Projekts nach einem Programmneustart nur noch unbekannte Bilder dekodiert werden.

---

# 0. Setup & Arbeitsregeln — *vor* dem ersten Feature-Code

## 0.1 Toolchain

| | |
|---|---|
| Sprache | Rust **stable**, Edition 2021, MSRV `1.85.0` (in `clippy.toml` festgeschrieben) |
| Plattform | Windows (`win32`) primär; **alle Checks müssen plattformunabhängig** sein |
| Pfad | `~/workspace/fotobuch` → `C:\Users\mail\workspace\fotobuch` |
| Task-Runner | `justfile` (Komfort). **Jeder Befehl ist zusätzlich als nacktes `cargo`-Kommando dokumentiert**, damit ein Agent ohne `just` nicht blockiert |
| Nightly | **Verboten.** Alle `rustfmt`/Clippy-Optionen müssen auf stable funktionieren (deshalb keine `imports_granularity`/`group_imports`) |
| Externe Tools | `cargo-deny`, optional `cewe2pdf` + `pdfinfo`/`qpdf` als Validierungs-Orakel (siehe 0.4) |

> ✅ **Toolchain-Status (2026-12-03, verifiziert):** Installiert sind Rust **1.93.0** als
> `stable-x86_64-pc-windows-msvc` (Default, rustfmt + clippy; kein MinGW-Linker nötig) und
> **cargo-deny 0.21.0** (gepinnt, weil 0.22.x rustc ≥ 1.95 verlangt). Kanonischer L0-Lauf
> `powershell -NoProfile -File scripts/l0.ps1` → `L0 fmt=0 clippy=0 test=0 deny=0` /
> `L0 GRUEN` (verifiziert 2026-12-03, Exit 0).
> Details und Installationsbefehle für andere Maschinen: [`docs/SETUP.md`](docs/SETUP.md).
>
> ⚠️ **Drift gegenüber 2026-11-30:** damals war `stable-x86_64-pc-windows-gnu` + MinGW-WinLibs
> 16.2 Default. `scripts/l0.ps1` erkennt die aktive Toolchain und verlangt `gcc.exe` nur noch
> bei `*-windows-gnu`.
>
> ✅ **L2-Oracle (2026-12-09):** Python **3.12.1** in
> `C:\tools\cewe2pdf\.venv`, `cewe2pdf` **1.1 / build 288** (`60001a8`),
> GTK3 **3.24.31** und Poppler **26.09.0** (`pdfinfo`) installiert.
> Smoke-Test: `.mcfx` → PDF mit **28 Seiten**, Exit 0; `mcfxextract` Exit 0.
> Das Oracle bleibt ein externer GPL-Prozess und wird nicht Teil des Rust-Builds.
>
> **Allgemeine Regel bleibt:** Fehlt irgendein Werkzeug, gilt `nicht verfügbar`, kein Task ist
> Done, und kein Agent darf ein grünes Ergebnis simulieren. `scripts/l0.ps1` setzt das PATH
> selbst (die Agent-Shell startet mit einem gecachten PATH) und bricht mit Exit 2 ab, wenn ein
> Werkzeug fehlt.

## 0.2 Linter-Regeln (verbindlich)

| Datei | Zweck |
|---|---|
| `Cargo.toml` → `[workspace.lints]` | Zentrale Lint-Policy, gilt für alle Mitglieder |
| `rustfmt.toml` | Formatierung, nur stable-Optionen, `newline_style = "Unix"` |
| `.gitattributes` | Erzwingt LF, damit `cargo fmt --check` auf Windows nicht wegen CRLF scheitert |
| `clippy.toml` | `msrv`, `doc-valid-idents` (CEWE, MCF, MCFX, XML, SQLite, DPI, EXIF, …), `too-many-arguments-threshold` |
| `deny.toml` | `cargo-deny`: **Lizenz-Allowlist ohne AGPL/GPL**, Advisories, Bans, Sources |
| `tests/slice_boundaries.rs` | **VSA als testbare Regel**: Quelltext-Scan verbietet `use crate::slices::<anderer_slice>::…` |
| `.editorconfig` | Einrückung, UTF-8, Trim-Trailing-Whitespace |

**Kernregeln in `Cargo.toml`:**

- `unsafe_code = "forbid"` — wir parsen fremde Binärdaten, aber nie mit `unsafe`.
- `clippy::all / pedantic / nursery = warn` mit `priority = -1`, damit Einzelregeln überschreiben können.
- **`deny`**: `unwrap_used`, `expect_used`, `panic`, `dbg_macro`, `unimplemented`.
  Einzige Ausnahme im Crate-Root: `#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]`.
- `rust::unused = warn`, `rust::missing_debug_implementations = warn`.
- Kuratierte `allow`s mit Begründung (`module_name_repetitions`, `similar_names`,
  `struct_field_names`, `too_many_lines`, `missing_errors_doc`, `missing_panics_doc`) — verhindert
  Lint-Lärm in Slice-Modulen und Solver-Funktionen, ohne die Substanz aufzuweichen.
- `clippy::float_cmp = warn` — wir rechnen in `f64`-Millimetern, also immer mit ε vergleichen.
- CI fährt `cargo clippy --all-targets --all-features -- -D warnings`.

**Lizenz-Allowlist (`deny.toml`)**: `MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`,
`ISC`, `Zlib`, `CC0-1.0`, `Unicode-3.0`, `Unicode-DFS-2016`, `MIT-0`.
**AGPL-3.0 und GPL-3.0 sind bewusst ausgeschlossen.** Grund: `EddyXorb/fotobuch` ist AGPL und
`cewe2pdf` ist GPL — beide dürfen wir nur *als Idee* bzw. *als externes Kommandozeilenwerkzeug*
nutzen, niemals als Dependency oder kopierten Code. Die Allowlist macht einen versehentlichen
Eintrag sofort zum Build-Fehler. Neue Dependency mit neuer Lizenz ⇒ `deny.toml` ändern + in
`AGENTS.md` begründen.

**`// SPEC:`-Pflicht:** Jede Zeile, die eine reverse-engineerte CEWE-Annahme codiert, trägt
`// SPEC-07: …` mit Verweis auf `docs/MCFX_SPEC.md`. Raten ist verboten; widerspricht ein Befund
der Spec, wird zuerst die Spec + eine Probe korrigiert, nie der Code „passend gemacht".

## 0.3 `AGENTS.md` — Vorgaben

Die ausführliche, verbindliche Fassung liegt in [`AGENTS.md`](AGENTS.md). Sie enthält:

1. **Scope & harte Verben** (kein Strecken, kein destruktives Cropping — nur `<cutout>`-Viewport, keine Texte, keine Cover-Geometrie anfassen, kein `.mcf`-Legacy-Export, keine AGPL-Code-Übernahme).
2. **VSA-Regeln**: `kernel/` minimal halten; Slices besitzen UI + Logik + Daten + Tests; Kommunikation nur über `kernel`-Events; keine Querschnitts-`utils/`.
3. **Einheiten-Disziplin**: Domain rechnet in **mm (`f64`)**; `× 10` → 0,1-mm-CEWE-Einheiten **ausschließlich** in `slices/export_cewe/page_mapper.rs`.
4. **`LayoutPlan` als einziger Vertrag**: Preview und Export lesen dasselbe Objekt.
5. **Definition of Done** = die Validierungsstufen aus 0.4, inkl. Anti-Halluzinations-Regel.
6. **Format-Arbeit**: `// SPEC:`-Kommentare, `docs/MCFX_SPEC.md` als Quelle der Wahrheit.
7. **Abhängigkeiten**: erst `cargo deny check`, dann committen.
8. **Commit/PR**: muss die exakt ausgeführten Validierungs-Kommandos nennen.

> **Windows-Hinweis:** Das Dateisystem ist case-insensitive. Es gibt **nur eine** `AGENTS.md`,
> keine zusätzliche `agents.md` (sonst Kollision). Der kanonische Name ist `AGENTS.md`.

## 0.4 Validierung — Definition of Done

> **Wichtige Feststellung zum Beispiel „schauen ob die dm/CEWE-App das Format öffnet":**
> `dm Fotowelt` / `CEWE FOTOWELT` hat **keinen bekannten CLI-, Headless- oder `--validate`-Modus**.
> Diese Prüfung ist für einen Agenten **nicht direkt ausführbar**. Wir ersetzen sie durch
> **(a)** zwei headless, agent-ausführbare Drittanbieter-Orakel und **(b)** ein maschinenlesbares
> Human-in-the-Loop-Artefakt mit harter Beweisregel. Ein Agent darf **niemals** behaupten, die
> dm-App habe ein Projekt geöffnet, ohne dieses Artefakt.

### L0 — Bei **jedem** Task, immer, vom Agenten selbst ausführbar

```powershell
powershell -NoProfile -File scripts/l0.ps1     # kanonisch: setzt PATH selbst, Exit 0/1/2
```

Äquivalent in einem normalen Terminal:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo deny check                 # wenn installiert, sonst als "nicht verfügbar" vermerken
```

`just check` / `just l0` fassen das zusammen. `cargo test` enthält
`tests/slice_boundaries.rs` (VSA-Grenzen), sobald M0 ihn anlegt. Ein fehlendes Werkzeug ⇒
`nicht verfügbar` + Exit ≠ 0, **nie** „bestanden".

### L1 — Layout-Tasks (`slices/layout`, `slices/preview`)

Reine Invarianten, vollständig headless prüfbar:

- Golden-Tests: fester RNG-Seed ⇒ byte-identischer `LayoutPlan` gegen `validation/fixtures/`.
- Keine Überlappung, alle Rects innerhalb `margin_mm` / `gutter_mm`, Abstände ≥ `gap_mm − ε`.
- Kein Strecken: sichtbarer `<cutout>`-Ausschnitt hat das Rahmen-Seitenverhältnis, Bilddaten bleiben vollständig; **weiche Reihenfolge** (Beschluss 2026-12-03: grobe Seitenzuordnung, Tie-Break bei gleichen Gewichten — Größe hat Vorrang).
- **Flächenverhältnis pro Foto innerhalb Toleranz seiner `PhotoSize`** (primärer Flächenschlüssel, pro Einzelblatt); `Full` zusätzlich als harte Constraint auf der vollen Nutzachse.
- Jede der `pages` Einzelblätter gefüllt (außer explizit gepaddete Leerseiten).

### L2 — Export-Tasks (`slices/export_cewe`) — **agent-ausführbar**

`cargo test --test export_roundtrip` + ein `mcfx-check`-Binärprogramm prüfen die erzeugte `.mcfx`:

| # | Prüfung |
|---|---|
| 1 | `PRAGMA integrity_check` = `ok`, `application_id = 0x43455745` („CEWE") |
| 2 | Schema exakt `Files(Filename TEXT PRIMARY KEY, Data BLOB, LastModified INTEGER)` |
| 3 | `data.mcf` + `folderid.xml` vorhanden, `data.mcf` parsebar, Root `<fotobook>` |
| 4 | `art_id`, `productname`, `article_name`, `folderID`, `articleConfig`, Cover/Spine-`bundlesize` **hashgleich mit dem Template** (nichts am Produkt verbogen) |
| 5 | `bundlesize` ganzzahlig (sonst verwirft CEWE das Cover / crasht in der Auftragsprüfung) |
| 6 | `normalpages == sum(section.pages)` nach Padding; `totalpages == normalpages + 5` |
| 7 | Reihenfolge + `pagenr`-Sequenz der `page`-Elemente entspricht `docs/MCFX_SPEC.md` |
| 8 | Koordinaten ≥ 0 und innerhalb der Spread-Grenzen, `rotation="0"`, `zposition` monoton |
| 9 | Jeder `safecontainer:/…`-Verweis existiert als BLOB-Zeile **und** ist gültiges JPEG/PNG |
| 10 | `cutout.scale > 0`, keine `NaN`/`Inf`, `width`/`height` > 0, `left`/`top` ≥ 0 (Crop-Viewport) |
| 11 | XML-Snapshot gegen `validation/fixtures/minimal.data.mcf.xml` |

**Unabhängige Orakel (das ist die agent-ausführbare Entsprechung von „CEWE öffnet es"):**

```powershell
# cewe2pdf liest .mcfx headless und rendert ein PDF. Nur externes Werkzeug, KEINE Dependency.
& C:\tools\cewe2pdf\.venv\Scripts\python.exe C:\tools\cewe2pdf\cewe2pdf.py buch.mcfx
pdfinfo buch.pdf          # oder: qpdf --show-npages buch.pdf
# zweiter, unabhängiger Reader aus demselben Repo (als Modul starten):
Push-Location C:\tools\cewe2pdf
& C:\tools\cewe2pdf\.venv\Scripts\python.exe -m utilities.mcfxextract.mcfxextract buch.mcfx -o .\unpacked
Pop-Location
```

Exit-Code 0 + plausible Seitenzahl = ein **fremder Parser akzeptiert unser Format**. `cewe2pdf` ist
GPL-3.0, wird aber nur als Prozess aufgerufen — `deny.toml` bleibt sauber. Das Oracle ist in CI
ein optionaler Job (Python + Cairo nötig) und wird als „nicht verfügbar" protokolliert, wenn es
fehlt — **nie** als „bestanden" simuliert.

### L3 — Template-Probe (`M3a`), Human-in-the-Loop **mit Beweisdatei**

Weil die dm-App selbst nicht headless prüfbar ist, erzeugt der Agent ein Kalibrierungsbuch:

- `validation/probe/kalibrierung.mcfx`: pro Einzelblatt ein Foto mit großer Nummer + Randmarker.
- `validation/probe_expected.toml`: maschinenlesbare Erwartung (welche Nummer auf linker/rechter Spread-Hälfte landen muss, Carrier-Regel, Seitenzahl).
- Mensch öffnet die Datei in **dm Fotowelt 8.1.3** und füllt `validation/probe_result.toml` (Vorlage: `validation/probe_result.toml.template`) mit `dm_version`, `date`, `opened`, `observed[]`.
- Agent fährt `cargo test --test probe_consistency` → Erwartung vs. Beobachtung. Abweichung = **M3b blockiert**.
- **Harte Regel:** Ohne vorhandenes `probe_result.toml` mit `opened = true` und `carrier_confirmed = true` darf kein Export-Task als „dm-kompatibel" markiert werden.

Damit ist die GUI-Prüfung für den Agenten *indirekt* zugänglich: er kann das Artefakt erzeugen,
einlesen, vergleichen und bei Abweichung gezielt korrigieren — er kann sie nur nicht selbst
ausführen.

### L4 — Explizit **nicht** agent-prüfbar

Druckqualität, Farbwiedergabe, Auflösungswarnungen in der dm-App, Warenkorb/Bestell-Upload,
Reklamation. Diese Punkte werden in `AGENTS.md` als „menschliche Abnahme" geführt und dürfen in
keinem automatisierten „Done" auftauchen.

## 0.5 Task-Validierungs-Matrix

| Task-Typ | Pflichtchecks | Abschluss-Artefakt |
|---|---|---|
| Setup / Refactor / Config | L0 | `just check` Output im Commit |
| Neuer Slice (UI + Persistenz) | L0 + `slice_boundaries` | L0-Output |
| `sections` / `photos` / `sizes` | L0 + Roundtrip `*.foto.json` | L0-Output + Serialisierungs-Test |
| `layout` / `preview` | L0 + **L1** | Golden-Snapshot (diffbar) |
| `export_cewe` | L0 + **L2** + Oracle | `mcfx-check`-Report + Oracle-Log |
| `page_mapper` (Einzelblatt→Spread) | L0 + L2 + **L3** | `probe_result.toml` mit `opened = true` |
| Meilenstein abgeschlossen | alle obigen + `just ci` | Meilenstein-Checkbox in Kapitel 7 |

**Jeder Task endet mit:** den exakt ausgeführten Kommandos (inkl. Exit-Codes). Fehlt ein
Pflichtcheck, ist der Task nicht „Done" — unabhängig davon, ob der Code „aussieht als ob".

## 0.6 CI

`.github/workflows/ci.yml` spiegelt L0 (`fmt`, `clippy -D warnings`, `test`, `cargo deny check`).
Der Oracle-Job läuft nur, wenn Python + `cewe2pdf` verfügbar sind; der `probe_contract`-Job
prüft **Konsistenz** einer eingecheckten `probe_result.toml`, nicht die dm-App selbst. CI öffnet
nie eine GUI und behauptet nie, etwas bei dm validiert zu haben.

---

# 1. Festgelegte Entscheidungen

| Punkt | Entscheid | Konsequenz |
|---|---|---|
| Basis | **Neue App, VSA** | Eigener Rust-Solver, eigenes Projektmodell, Lizenz MIT/Apache-2.0 (keine AGPL-Altlast) |
| Seite | **Einzelblatt** | Layout-Einheit = 1 bedruckte Seite; **Export muss Spreads paarweise zusammensetzen** ⚠️ |
| GUI | **egui / eframe** + `rfd` | Immediate Mode, Drag&Drop, freier Preview-Canvas |
| Export | **Nur `.mcfx`** | Ein Slice weniger; QLayout-Interop entfällt (wir übernehmen nur die Idee) |

**Herkunft der Ideen:** Gewichte pro Foto (5★→5.0 / 4★→3.0 / sonst→1.0) und Slicing-Tree-GA
stammen von [QLayout](https://github.com/vincedarley/cewe-layout) (MIT) bzw. Fan/Jian 2012
(Paper, gemeinfrei). Exakte Lückenberechnung & DP-Seitenaufteilung sind von
[`EddyXorb/fotobuch`](https://github.com/EddyXorb/fotobuch) (AGPL) inspiriert, werden aber **neu
implementiert**. Die `.mcfx`-Spezifikation stammt aus der Recherche zu
[storyprism](https://github.com/coolmast/storyprism) (ohne Lizenz → nur lesen),
[cewe2pdf](https://github.com/bash0/cewe2pdf) und
[Knol 2026](https://www.kasperknol.com/local-ai-photo-book/).

---

# 2. Domänenmodell

```rust
// kernel/ — bewusst SEHR klein
struct Book     { template: Option<PathBuf>, settings: Settings, sections: Vec<Section> }
struct Section  { id, name: String, pages: u16, photos: Vec<Photo> }  // pages = EINZELBLÄTTER
struct Photo    { id, path: PathBuf, px: (u32, u32), exif_rot: u16, size: PhotoSize, span: bool }
enum  PhotoSize { Full, ThreeQuarter, Half, Quarter } // Anteil 1.0 / 0.75 / 0.5 / 0.25 der Nutzachse
struct Settings { gap_mm, margin_mm, gutter_mm, min_slot_mm }

struct LayoutPlan { pages: Vec<PageLayout>, spans: Vec<SpanPlacement> }
struct PageLayout { section_id, page_index: u16, areas: Vec<PlacedPhoto> }  // page_index = GLOBAL 1-basiert
struct PlacedPhoto{ photo_id, rect_mm: Rect }        // Rahmen; Ausschnitt via cover_crop_uv (SPEC-11/19)
struct SpanPlacement { photo_id, section_id, spread_index, rect_mm }  // rect_mm in SPREAD-Koordinaten (0..2W)
```

`LayoutPlan` ist der **einzige Vertrag** zwischen `layout`, `preview` und `export_cewe`.

Projektdatei `*.foto.json` — leichtgewichtig, **keine Bildkopien** (Pfade + `mtime`-Hash):

```json
{
  "version": 1,
  "template": "C:/.../dm_vorlage.mcfx",
  "settings": { "gap_mm": 4.0, "margin_mm": 10.0, "gutter_mm": 12.0 },
  "sections": [
    { "id": "s1", "name": "Italien 2026", "pages": 6,
      "photos": [ { "path": "C:/Bilder/IMG_001.jpg", "size": "Full" } ] }
  ]
}
```

---

# 3. Layout-Engine

- **Stufe A — DP:** verteilt Fotos einer Sektion als zusammenhängende Blöcke auf ihre `pages`
  Einzelblätter. Die Blöcke erhalten die Reihenfolge als **grobe** Seitenzuordnung
  (ein Bild weit nach hinten schieben ⇒ andere Seite). Ziel: Balance der **Größensumme**
  pro Seite („Groß" braucht mehr Flächenbudget als „Klein"), dazu maximal belegte
  Foto-Fläche (Füllgrad, identisch zu Stufe B berechnet), Strafe für leere Seiten,
  1–8 Fotos/Seite, `min_slot_mm`. **Keine** Balance der Fotoanzahl mehr — Beschluss
  2026-12-03 (Größe vor Reihenfolge).
- **Stufe B — bündige, AR-harte Zeilen** („Justified Rows", ein Zeilen-major-
  Slicing-Tree nach Fan 2012 / `QLayout`, reformiert 2026-12-06): die Nutzfläche wird
  in Zeilen zerlegt; alle Rahmen einer Zeile teilen **Höhe und Ober-/Unterkante**,
  zwischen Fotos und Zeilen liegt exakt `gap_mm`. **Harte Grenze zuerst:** für jeden
  Rahmen gilt `frame_aspect_bounds(a)` — kein Orientierungswechsel, höchstens 1,5×
  flacher/höher als das native Bild (AGENTS.md §2). **Dann Größe:** Zeilenhöhe ∝
  Größensumme der Zeile, Rahmenbreite ∝ Größe des einzelnen Fotos; die Breiten
  werden per Wasserfüllung (λ-Bisektion) auf `[h·lo_i, h·hi_i]` geklemmt, damit die
  Zeile ihre Breite exakt füllt **und** die AR-Grenze hält. Ein Blatt mit nur einem
  Foto nutzt die volle Breite und so viel Höhe, wie die Grenze zulässt (≥ 90 %,
  L1.10 angepasst). Innerhalb einer Seite wird **stabil nach Größe absteigend**
  sortiert: Reihenfolge bleibt nur als Tie-Break bei gleichen Größen (weich).
  `cover_crop_uv` (SPEC-11/19) setzt den zentrierten, **nicht-destruktiven**
  `<cutout>`-Ausschnitt. **Kein Strecken**, kein Mittelbalken; die Bilddaten bleiben
  vollständig in der BLOB-Zeile.
- Die Partition wird **vollständig enumeriert** (alle zusammenhängenden
  Zeilen-Zerlegungen, ≤ 2⁷ = 128 Fälle bei ≤ 8 Fotos) und auf den **endgültigen**,
  per Wasserfüllung bestimmten Zeilenhöhen bewertet: minimiert werden Crop-Abweichung,
  Abweichung der Breite von der Größe, Weißanteil und Abweichung der Zeilenhöhe vom
  Größenziel. Deterministisch, **kein GA/RNG**, reproduzierbare Golden-Tests.
  **Beschluss 2026-12-06:** Die strikte „Fläche ∝ Gewicht, unabhängig vom nativen
  Seitenverhältnis" (2026-12-03) ist abgelöst — sie erzwang genau die invertierten,
  flachen Rahmen aus dem Nutzerbefund. Gewicht bleibt sichtbar, wird aber von den
  AR-Grenzen gedeckelt. Siehe `docs/VALIDATION.md` L1.7 / L1.14.
- Debounce 80 ms über `PhotosAdded | SizeSet | SizeBulkSet | PageCountChanged | SectionsReordered | GapChanged`.

## 3c — Doppelseiten & Streifen über die Falz (M4)

Die Seitenzählung ist **global** (1-basiert über alle Sektionen), nicht
sektions-lokal: nur so zeigt der Gutter in einem Spread `(2k, 2k+1)` auf beiden
Hälften zur Falz. `kernel::layout::spread_indices(n)` ist die **einzige Quelle
der Wahrheit** für die Paarung — Seite 1 = einzelne **rechte** Seite, danach
`(2,3), (4,5), …`, eine verbleibende letzte Seite allein links. Die Paarung
gilt über Sektionsgrenzen hinweg (Nutzerbeschluss 2026-12-03); `preview`,
`solve` und `export_cewe` lesen dieselbe Funktion (kein zweites Modell).

- **Vorschau:** einheitliche, globale Folge von Doppelseiten mit Rahmen,
  sichtbarer Falzlinie, Seitenzahlen + Sektionsnamen je Blatt. In einem
  Sektionsblock wird ein sektionsübergreifender Spread nur mit der **eigenen**
  Seitenhälfte gezeichnet; die fremde Hälfte erscheint als Platzhalter
  („andere Sektion“), damit Bilder und Interaktions-IDs nicht doppelt
  vorkommen. Kompakte Sektions-Editierleiste (Kopf, Drag&Drop, `+ Sektion`)
  bleibt separat.
- **`Photo.span`:** optionales Flag (per `#[serde(default)]` rückwärtslesbar),
  gesetzt über `Event::SpanSet` im `spans`-Slice (Toggle in den Bildoptionen).
- **Solver:** markierte Fotos werden **einem** vollen Spread zugeordnet
  (bevorzugt ein Spread innerhalb derselben Sektion, sonst sektionsübergreifend;
  Überschuss wird normal einsortiert). Das Bild liegt **mittig über der Falz**
  in **Spread-Koordinaten**: Breite = `Höhe × native Aspect Ratio` (ein 4:3-Foto
  bleibt 4:3, ein Panorama wird breiter), horizontal auf `x = W` zentriert,
  vertikal zentriert; Breite zwischen `W/4` und der Spread-Nutzbreite.
  **Kein Vollbreit-Zwang.** Die Höhe ist **adaptiv** (Beschluss 2026-12-06):
  `1 − 0.5·min(1, Restbilder/6)` der Nutzhöhe — ohne Restbilder füllt das Bild
  die ganze Nutzhöhe, mit ≥ 6 Restbildern bleibt es bei 50 %. So verschwinden die
  langen weißen Streifen oben/unten, statt das Bild klein zu lassen. Die zwei
  Blätter behalten ihre übrigen Fotos; pro Blatt entstehen **keine breit-flachen
  Vollbreit-Regionen** mehr, sondern ein äußerer Streifen über die volle Nutzhöhe
  sowie je ein kurzer Streifen ober-/unterhalb **nur im x-Bereich des Bildes**.
  Zuerst bekommt jede Region ein Foto (schwerstes in die größte), der Rest wird
  gewichtsdichte-balanciert verteilt; `layout_in_rect` ordnet AR-hart und
  gewichtsproportional an (kein Überlappen, `gap_mm` Abstand zum Bild).
- **Export:** der Streifen liegt als `<area>` auf dem **geraden Carrier** des
  Spreads (SPEC-08: alle Areas einer Doppelseite auf dem geraden `pagenr`),
  in Spread-Koordinaten ohne `x`-Offset — dieselbe nicht-destruktive
  `<cutout>`-Logik (SPEC-11/19), BLOB bleibt vollständig. L2-Checks
  (Koordinaten ≤ Spread-Grenzen, `zposition` monoton) bleiben gültig.

---

# 4. Vertical Slice Architecture

```
src/
├ main.rs              # Composition Root: eframe + Slice-Registry + Event-Bus (VecDeque<Event>)
├ kernel/              # NUR Domain-Typen, Units, Ids, Events, AppState
└ slices/
   ├ project/          # new / open / save / autosave → *.foto.json
   ├ sections/         # anlegen, umbenennen, Drag&Drop-Reorder, Spinner „Seiten"
   ├ photos/           # rfd-Dialog, Dedupe, EXIF, Thumbnails, Bild-Reorder
   ├ sizes/            # 4-Wege-Größenwahl, Bulk-Set
   ├ layout/           # solver.rs (pure, keine IO) · use_case.rs · goldens/
   ├ preview/          # canvas.rs · thumbcache.rs · ui.rs
   ├ export_cewe/      # s. Kapitel 5
   └ settings/         # gap, margin, gutter, Crop-Limit, Template-Pfad
```

**Event-Fluss:**

```
photos/sections/sizes/settings ── Events ──▶ layout (Debounce)
                                                  │ LayoutReady{ LayoutPlan }
                                      ┌───────────┴───────────┐
                                      ▼                       ▼
                                  preview (redraw)      export_cewe (bei Klick)
```

Regeln: kein Slice importiert Interna eines anderen; nur `kernel` + Events. Keine globale
`utils/`. Querschnittliches (Thumbnails) liegt im Slice, der es braucht. Verletzungen werden von
`tests/slice_boundaries.rs` erkannt.

**Preview:** einheitliche, **globale** Doppelseiten-Vorschau (siehe 3c): je Spread
zwei weiße Blätter nebeneinander mit sichtbarer Falz, Rahmen, Seitenzahlen und
Sektionsnamen; Streifen werden über die Falz gelegt. Gelayoutet wird pro
Einzelblatt, 256-px-Thumbnails im LRU-Cache aus Hintergrundthread, Zoom.
Bewusst **kein** Buch-Rendering: keine Schriften im Layout, kein Beschnitt, kein CMYK.

---

# 5. Export-Slice: Einzelblatt → CEWE-Spread

CEWE speichert **nicht** „eine Seite = ein Knoten mit eigenen Areas". Aus der Recherche:

- Alle Areas einer Doppelseite liegen auf dem **linken/geraden `pagenr`-Datensatz**; der
  ungerade bleibt leer.
- `bundlesize` jedes `page`-Elements ist die **ganze Doppelseite** → Spread-Koordinatensystem.
- Bei gebundenen Büchern: Seite 1 = einzelne rechte Seite, letzte Seite = einzelne linke,
  Spreads dazwischen `(2,3), (4,5), …`; der eröffnende `emptypage`-Datensatz kann Seite 1 tragen.
- **Produktspezifisch und undokumentiert** → zwingend L3-Probe.

```
slices/export_cewe/
├ ui.rs            # „dm-Vorlage laden…", „Exportieren", Log
├ template.rs      # rusqlite öffnen, data.mcf + folderid.xml lesen,
│                  # art_id/productname/article_name/articleConfig/folderID bewahren
├ page_mapper.rs   # ⬅️ N Einzelblätter → CEWE-Seitenknoten
├ data_mcf.rs      # xmltree-DOM: nur page-Knoten ersetzen, Rest preserven
├ mcfx.rs          # BLOBs, application_id, zurückschreiben
└ probe.rs         # ⬅️ Kalibrierungsbuch für L3
```

**`page_mapper.rs` — Regel (per Probe verifizieren):**

| Unsere Seite | Ziel | x-Offset |
|---|---|---|
| 1 | `emptypage`-Carrier / `normalpage pagenr=1` | `W … 2W` (rechte Hälfte) |
| 2, 4, 6 … | Carrier `normalpage pagenr=2,4,6…` | `0 … W` (linke Hälfte) |
| 3, 5, 7 … | **derselbe** Carrier wie Vorgänger | `W … 2W` |
| letzte | `normalpage pagenr=N` | `0 … W` |

`W` wird aus dem Template abgeleitet (`bundlesize / 2`), nicht hartcodiert. Koordinaten `mm × 10`.

**Seitenzahl:** Template hat feste `normalpages`. Bei Abweichung `articleConfig` anpassen, ersten
`normalpage`-Knoten als Prototyp klonen und N-mal mit korrektem `pagenr` einsetzen, Rest mit
Leerseiten auf nächsten gültigen Katalogwert padden (dokumentierte Hardcover: 26–202 in
4er-Schritten, `totalpages = Innenseiten + 5`). Cover-`bundlesize` unangetastet lassen.

**Bild-Areas:** `<area areatype="imagearea">` mit `<position left top width height rotation="0"
zposition="n">`, `<image filename="safecontainer:/<id>.jpg"><cutout left top width height scale/></image>`,
`scale` in 0,1 mm/px. `left/top/width/height` beschreiben das sichtbare Teilrechteck des
Quellbilds (SPEC-19): nicht-destruktiver Crop-Viewport, in dm verschiebbar; die BLOB-Zeile
enthält weiterhin das vollständige Bild. Template-Hintergrund bleibt weiß.

**Template-Pflicht:** einmalig in der dm-Software ein leeres Buch im Zielprodukt anlegen. Damit
erben wir den dm-spezifischen Artikelkatalog (eigener Keyaccount); ein Pixum-Projekt blind zu
öffnen ist riskant. Templates sind lokal und **werden nicht eingecheckt** (`.gitignore`).
Die **Bestellung bleibt in der dm-Software** — unsere App liefert nur die Datei.

---

# 6. Crates

| Zweck | Crate |
|---|---|
| GUI + Dateidialog | `eframe` / `egui`, `rfd` |
| `.mcfx` | `rusqlite` (bundled) |
| `data.mcf` | `xmltree` (preserve-and-replace, nicht neu generieren) |
| Bilder | `image`, `exif` |
| Immich-Quelle (M5) | `ureq` (blocking, `native-tls`) |
| Parallel | `rayon` + `mpsc` |
| Projekt / Fehler | `serde` + `serde_json`, `anyhow` / `thiserror` |

Dependencies werden **Slice für Slice** hinzugefügt — nie im Voraus. Vor jedem Hinzufügen:
`cargo deny check`.

---

# 7. Meilensteine

| # | Slice | Liefert | Validierung | Stand |
|---|---|---|---|---|
| **M−1** | Setup | Bau- und lintbares Gerüst, `AGENTS.md`, Configs, `docs/` | L0 | ✅ L0 grün |
| **M0** | Walking Skeleton | Fenster, Projekt speichern/laden, Sektionen, Fotos, Reihenfolge, Gewichte | L0 + JSON-Roundtrip | ✅ umgesetzt, Tests grün |
| **M1** | **Layout + Preview, 1 Einzelblatt** | Solver, weiße Lücken, Live-Feedback | L0 + **L1** | ✅ umgesetzt, L1 grün |
| **M2** | Pagination | DP über `pages` Einzelblätter, Mehrseiten-Preview, Warn-Badges | L0 + L1 | ✅ umgesetzt, L1 grün |
| **M3a** | **Template-Probe** | Kalibrierungs-`.mcfx` + `probe_expected.toml` erzeugt | L0 + **L3** | ⚠️ Artefakte da; `probe_result.toml` fehlt (Mensch) |
| **M3b** | CEWE-Export | 1 Foto → `.mcfx` → Vollbuch; Preserve-and-Replace | L0 + **L2** + Oracle | ⚠️ L2 grün; Oracle `nicht verfügbar`; L3 offen ⇒ **nicht „dm-kompatibel"** |
| **M4** | Politur | Settings (inkl. `gutter_mm`), Thumbcache, DPI-Warnungen, Undo/Redo | L0 | ✅ umgesetzt, L0 grün |
| **M4+** | Doppelseiten & Streifen | Globale Spread-Paarung (Seite 1 rechts), einheitliche Vorschau, `Photo.span` → `LayoutPlan.spans`, Streifen-Export | L0 + L1 + L2 | ✅ umgesetzt, L0/L1/L2 grün |
| **M5** | **Immich-Quelle** | Album live per REST öffnen, Snapshot-Cache, eigene Config-Datei, v3-Suche + v2-Fallback, Repaint/Fortschritt, lokaler HTTP-Mock als Test | L0 | ✅ umgesetzt + gegen Immich 3.4.2 geprüft (Beschluss 2026-12-07) |

M3a ist die direkte Konsequenz aus „Einzelblatt + nur `.mcfx`": ohne `.mcf`-Zwischenschritt und
ohne QLayout fehlt uns jede zweite Instanz für die Seitenzuordnung — also bauen wir sie uns selbst.
Ein halber Tag, verhindert aber den Klassiker „alle Bilder kleben auf der linken Seite".

---

# 8. Angenommen / Nicht im Scope

- Kein Strecken, kein destruktives Cropping (nur `<cutout>`-Viewport), keine Texte, keine Hintergründe, keine Cliparts, keine alternativen Layout-Modi.
- Ein festes dm-Produkt-Template für v1.
- `Sehr klein` darf ~2 cm klein werden; `min_slot_mm` verhindert Unsinn.
- **Nicht im Scope:** `.mcf`/`.xmcf`-Legacy-Export, PDF-Export, QLayout-Interop, Mehrere Produkte,
  Undo-History bis M4, **dm-Bestell-API**. Die **Immich-REST-API als Bildquelle** ist seit
  2026-12-07 bewusst **im Scope** (M5); sie ist keine Bestell-API und berührt den Export nicht.
- Ebenfalls nicht im Scope (M5): dauernde Synchronisation, Proxy-Konfiguration, Videos/HEIC/RAW
  und das Speichern von Bildbytes im `*.foto.json`.

---

# 9. Quellen

- [dm FAQ — kein PDF-Upload für CEWE Fotobuch](https://foto.dm.de/service/faq.html)
- [AUR `dm-fotowelt` 8.1.3](https://aur.archlinux.org/packages/dm-fotowelt) · [CEWE FAQ: mcfx ab 7.3](https://cewe-fotoservice.at/service/faq.html)
- [bash0/cewe2pdf](https://github.com/bash0/cewe2pdf) · [#119 `.mcfx`-Schema](https://github.com/bash0/cewe2pdf/issues/119) · [MCF-Feldinventar](https://github.com/bash0/cewe2pdf/blob/master/documents/CodexAnalysis/MCF_FIELD_INVENTORY.md)
- [vincedarley/cewe-layout (MIT)](https://github.com/vincedarley/cewe-layout)
- [coolmast/storyprism — CEWE project format](https://github.com/coolmast/storyprism#cewe-project-format) *(ohne Lizenz, nur Referenz)*
- [Kasper Knol — programmatisch `.mcfx` schreiben](https://www.kasperknol.com/local-ai-photo-book/)
- [EddyXorb/fotobuch (AGPL-3.0)](https://github.com/EddyXorb/fotobuch)
- [CHIP — CEWE-Handelspartner wechseln](https://www.chip.de/ratgeber/software/cewe-handelspartner-wechseln-geht-das_5f962cce-ac86-4a45-b758-fe29205c4f84.html)
