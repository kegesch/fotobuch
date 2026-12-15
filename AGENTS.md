# AGENTS.md — Verbindliche Arbeitsregeln für dieses Repo

> Lies zuerst [`PLAN.md`](PLAN.md) (Kapitel 0 = Setup & Validierung) und
> [`docs/VALIDATION.md`](docs/VALIDATION.md). Bei Widerspruch gilt: **dieses Dokument** >
> `PLAN.md` > Kommentare im Code.

> **Windows:** case-insensitive Dateisystem ⇒ es gibt **nur diese eine** `AGENTS.md`.
> Keine `agents.md` anlegen (Kollision).

---

## 1. Was hier gebaut wird

Eine schlanke **Rust-Desktop-App** (egui/eframe), die Fotobücher als **dm/CEWE `.mcfx`**
erzeugt. Ablauf: Sektionen anlegen → Bilder von der Platte wählen → Reihenfolge (Bilder und
Sektionen) → Seitenanzahl pro Sektion → relative Größe pro Bild (`Ganz / Dreiviertel / Halb / Viertel`, bezogen auf die Seitenmaße)
→ automatische Anordnung → Preview → `.mcfx`-Export.

Architektur: **Vertical Slice Architecture**. Entscheidungen: Einzelblatt als Seiteneinheit,
nur `.mcfx`, egui, neue App (MIT/Apache-2.0).

**Zusätzliche Bildquelle (Beschluss 2026-12-07, ausdrückliche Nutzer-Freigabe):** Neben
„Ordner öffnen…" kann ein Album aus einer selbst gehosteten **Immich**-Instanz per REST
(`x-api-key`) geöffnet werden. **`main.rs` übergibt das Cache-Verzeichnis an
`photos::use_case::open_folder`.** Damit bleiben Layout-Modell, EXIF, Thumbnails,
Drag & Drop und der `.mcfx`-BLOB-Export **unverändert** (kein neues Layout-Modell,
keine Bilddaten im Projekt-JSON); `Photo.immich` kam am 2026-12-15 als optionale
Herkunftsreferenz hinzu. Zugangsdaten liegen in einer eigenen
Config-Datei, **nie** im Buchprojekt. Es wird nur die dokumentierte REST-API benutzt —
**kein** Immich-Code und keine Immich-Dependency (AGPL-3.0, siehe §8).

**Lazy Loading (Beschluss 2026-12-08, ausdrückliche Nutzer-Freigabe):** Abweichend
vom ursprünglichen „Originale einmalig laden" lädt der Slice beim Öffnen **nur
kleine Vorschaubilder** (`GET /api/assets/{id}/thumbnail?size=thumbnail`) für
**alle** Bild-Assets in die Ablage. Erst **beim Ablegen in eine Sektion** stößt
`main.rs` den `Materializer` an: er lädt `/original` (bzw. bei HEIC/HEIF/RAW/AVIF
`thumbnail?size=preview`, also das bereits serverseitig konvertierte JPEG) und
ersetzt die Datei **atomar am identischen Pfad** (`.part` + `fs::rename`). Der Drop
wird erst danach als `PhotosAdd` in die Queue gegeben, damit `image_dimensions`,
EXIF und der `.mcfx`-BLOB immer die vollen Bytes sehen. Bereits materialisierte
Dateien werden beim erneuten Öffnen **nie** wieder durch Vorschauen überschrieben.
Videos bleiben außen vor; HEIC/RAW/AVIF erscheinen jetzt **mit** (als JPEG-Preview,
hier 1440×1920 bzw. 1920×1440) — Qualitätsabwägung für große Rahmen ist **L4 /
menschliche Abnahme**, eine echte Volldekodierung bräuchte eine neue C-Dependency
und ist ein eigener Beschluss. `photos::thumbcache::decode_thumbnail` rät das
Bildformat aus den Magic Bytes (`with_guessed_format`), weil Vorschau-Bytes
vorübergehend unter der Endung des Finalbilds liegen.
Seit Immich **v3** kommt die Asset-Liste aus `POST /api/search/metadata`
(`assets` wurde aus `AlbumResponseDto` entfernt); `main.rs` muss während
laufender Worker-Aufträge `ctx.request_repaint()` anfordern, sonst bleibt
die GUI im Wartezustand und das Ergebnis wird nie abgeholt.
**Sortierung (Beschluss 2026-12-08):** Immich-Alben werden **immer aufsteigend
nach Aufnahmedatum, ältestes zuerst** in die Ablage übernommen — und zwar nach
`fileCreatedAt`, demselben Feld wie Immichs eigene Albumsortierung (nicht
`localDateTime`, dessen pro-Asset-Zeitzonen-Offsets die Reihenfolge
verschieben; nicht `createdAt`, das nur der Upload-Zeitpunkt ist). Die
Album-Einstellung `order` des Servers wird bewusst ignoriert. Videos bleiben
außen vor; HEIC/RAW/AVIF werden **nicht** mehr übersprungen (siehe Lazy
Loading). Die Statuszeile muss `n von m` und Fehler/Gründe benennen.

**Auto-Modus (Beschluss 2026-12-09, ausdrückliche Nutzer-Freigabe):** Der Button
„Auto-Modus" erzeugt Sektionen aus der zuletzt geöffneten Ordner- oder
Immich-Quelle. Standard ist die hybride Gruppierung nach Aufnahmedatum (kleine
benachbarte Tage zusammenführen, große Tage teilen), alternativ feste
Bildanzahl. Standardmäßig werden nur unbenutzte Bilder verwendet und neue
Sektionen angehängt; Seitenzahlen werden aus „Fotos pro Seite" berechnet. Bei
Immich müssen die Finalbilder vor dem Sektionsaufbau materialisiert werden —
Vorschaubilder dürfen nicht in Sektionen oder Export landen. Der komplette Lauf
ist ein Undo-Schritt. Siehe `docs/VALIDATION.md` L1.21.

**Standalone-Projekt (Beschluss 2026-12-12, ausdrückliche Nutzer-Freigabe):**
Die `*.foto.json` bleibt ohne externe dm-Vorlage lad- und bearbeitbar. Beim
Übernehmen einer Vorlage werden die für den Export benötigten Daten kompakt
eingebettet: ungepaddetes `data.mcf`-XML plus alle `Files`-Zeilen außer der
optionalen Backup-Zeile `data.mcf~` (SPEC-24). Der Export rekonstruiert die
`.mcfx` daraus und benötigt die Originaldatei nicht mehr; der Vorlagenpfad ist
nur ein Herkunftsmarker. „Vorlage entfernen“ behält die Seitenmaße und schaltet
sie wieder manuell. Alte Projekte ohne `embedded_template` laden weiterhin.

**Immich-Herkunft im Projekt (Beschluss 2026-12-15, ausdrückliche
Nutzer-Freigabe):** `Photo.immich: Option<ImmichRef>` speichert für Bilder aus
Immich die stabile Asset-ID, ob `/original` oder das konvertierte Preview-JPEG
geladen wird, und die Cache-Endung — **nie** Basis-URL oder API-Key (die bleiben
in der lokalen `immich.json`). Alte `*.foto.json` laden mit `None` und bleiben
ohne das Feld kompakt. Beim Öffnen eines Projekts auf einem anderen Rechner
lädt `main.rs` fehlende Immich-Dateien über die dort konfigurierte Instanz in
einen deterministischen Cache-Pfad (`immich/assets/<asset-id>.<ext>`) nach und
zieht `Photo.path` per `Event::PhotoPathUpdated` nach (kein Undo-Schritt, aber
dirty). Vorhandene lokale Dateien werden nie angefasst. Details:
`docs/VALIDATION.md` L1.26.

**Relative Größen + Seiten-Hinweis (Beschluss 2026-12-14, ausdrückliche
Nutzer-Freigabe):** `PhotoSize` ersetzt `Weight`; `Full` ist eine harte
Constraint über die volle Nutzhöhe (Hochkant) bzw. -breite (Quer) bei
**nativer** anderer Achse, sodass weitere Bilder daneben Platz finden. Zusätzlich zeigt die Sektionsleiste passiv an, wenn eine
zusätzliche Seite die Gesamt-Fitness messbar verbessert (`suggest_page`,
Hintergrundthread, `PageHint` im `AppState` ohne Persistenz). Der Badge-Klick
ist ein Undo-Schritt, ohne Klick bleibt die Seitenzahl unverändert. Details:
`docs/VALIDATION.md` L1.24 / L1.25.

## 2. Harte Verben — NIEMALS tun

- ❌ **Kein Strecken und kein destruktives Cropping.** Fotos werden nie verzerrt und die
  Bilddaten nie beschnitten: jedes Foto bleibt als **vollständige BLOB-Zeile** in der `.mcfx`.
  Um den Slot zu füllen, setzt der Export einen zentrierten, nicht-destruktiven
  `<cutout>`-Viewport (SPEC-11/SPEC-19), den man in dm Fotowelt später verschieben kann.
  Das Rahmen-Rechteck darf deshalb vom nativen Bild-Seitenverhältnis abweichen; der
  sichtbare Ausschnitt behält das Rahmen-Verhältnis (keine Verzerrung).
  *(Geändert 2026-12-02 nach ausdrücklicher Nutzer-Freigabe; zuvor „kein Cropping".)*
- ❌ **Kein Orientierungswechsel** (Beschluss 2026-12-06, ausdrückliche
  Nutzer-Freigabe; Crop-Limit konfigurierbar und Manual-Ausnahme 2026-12-13,
  jeweils ausdrückliche Nutzer-Freigabe). Die Orientierung ist für **alle**
  Rahmen hart: ein Hochkantbild (`a < 1`) bekommt **nie** einen
  Querformat-Rahmen (`w/h ≤ 1`), ein Querformatbild (`a > 1`) **nie** einen
  Hochkant-Rahmen (`w/h ≥ 1`); `1.0` (quadratisch) ist die Grenze.
  Für das **Auto-Layout** gilt zusätzlich `a/cap ≤ w/h ≤ a·cap` auf **beiden**
  Seiten (`kernel::layout::frame_aspect_bounds_with_cap`, einzige Quelle der
  Wahrheit hier). `cap = Settings.max_aspect_factor` (Standard
  `FRAME_ASPECT_CAP = 1.5` ⇒ max. ~1/3 Crop; einstellbar 1,0 … 3,0, ungültige
  Werte auf 1,0 bzw. den Standard geklemmt). `frame_aspect_bounds(a)` bleibt
  der Standard-Aufruf mit `FRAME_ASPECT_CAP` für Aufrufer ohne Settings.
  Für **manuell gezogene Rahmen** gilt bewusst **keine Crop-Kappe**, nur die
  Orientierungsregel (`kernel::layout::manual_frame_aspect_bounds`): der
  Nutzer darf extrem flach/hoch ziehen. Die ältere Aussage „Rahmen-Rechteck
  darf beliebig vom nativen Seitenverhältnis abweichen" bleibt damit für
  **manuelle Rahmen** in Kraft, für das Auto-Layout aufgehoben. Der
  `<cutout>` bleibt in beiden Fällen nicht-destruktiv und verschiebbar;
  `PhotoSize` wirkt im Auto-Layout als Flächenschlüssel nur **weich** innerhalb
  dieser Grenzen (ersetzt die strikte „Fläche ∝ Gewicht, unabhängig vom
  Seitenverhältnis" von 2026-12-03). `PhotoSize::Full` ist zusätzlich eine **fixe Constraint**:
  volle Nutzhöhe bei Hochkant, volle Nutzbreite bei Quer, die andere Achse
  bleibt **nativ** (kein Cover) — dadurch bleibt Platz für weitere Bilder.
  Die harte Kappe gilt unverändert. Siehe `docs/VALIDATION.md` L1.14 / L1.24.
- ❌ Keine Texte, Überschriften, Hintergründe, Cliparts, Rahmen, Schatten, Masken,
  TextArt oder alternative Layout-Modi.
- ❌ Kein `.mcf` / `.xmcf`-Legacy-Export, kein PDF-Export, keine QLayout-Interop.
- ❌ **Cover-, Spine- und `bundlesize`-Geometrie des Templates nicht anfassen.** `bundlesize`
  bleibt ganzzahlig und hashgleich zum Template.
- ❌ **Keinen Code aus `EddyXorb/fotobuch` (AGPL-3.0) oder `coolmast/storyprism` (keine Lizenz)
  kopieren oder als Dependency einbinden.** Ideen/Paper (Fan 2012) und QLayout (MIT) sind okay;
  beides wird in Rust neu implementiert. `deny.toml` sperrt AGPL/GPL zusätzlich ab.
- ❌ Keine `unsafe`-Blöcke, kein `unwrap()`/`expect()`/`panic!()`/`dbg!()` im Nicht-Test-Code.
- ❌ Keine neuen Abhängigkeiten „auf Vorrat". Nur Slice für Slice, und davor `cargo deny check`.
- ❌ Keine Nightly-Features oder nightly-only `rustfmt`-Optionen.
- ❌ Nicht raten, wenn `docs/MCFX_SPEC.md` widerspricht: erst Spec + Probe korrigieren.

## 3. Architektur-Regeln (VSA)

```
src/main.rs        Composition Root: eframe-App, Slice-Registry, Event-Bus
src/kernel/        NUR: Domain-Typen, Units, Ids, Event-Typen, AppState
src/slices/<name>/ ui.rs · use_case.rs · store.rs · mod.rs · tests/
```

1. `kernel/` **minimal** halten. Jeder neue Typ dort braucht eine Begründung im PR.
2. Ein Slice besitzt **seine eigene UI + Logik + Persistenz + Tests**. Kein globaler
   `services/`, `repositories/`, `controllers/`-Layer.
3. **Keine direkten Imports zwischen Slices.** `use crate::slices::other::…` ist verboten und
   wird von `tests/slice_boundaries.rs` erkannt. Kommunikation nur über `kernel`-Events und
   den gemeinsamen `AppState`.
4. Keine globale `utils/`. Thumbnails gehören zu `photos/` bzw. `preview/`, XML-Hilfen zu
   `export_cewe/`.
5. `LayoutPlan` ist der **einzige Vertrag**: `layout` erzeugt ihn, `preview` und `export_cewe`
   lesen ihn. Nie ein zweites, „ähnliches" Layout-Modell bauen.
6. Events werden in `main.rs` aus einer `VecDeque` gedraint. Kein Async-Framework; nur
   `std::thread` + `mpsc` für Thumbnails/GA.

## 4. Einheiten & Code-Disziplin

- **Domain rechnet in mm (`f64`)**. Die Umrechnung `× 10` in 0,1-mm-CEWE-Einheiten passiert
  **ausschließlich** in `slices/export_cewe/page_mapper.rs`.
- Float-Vergleiche immer mit ε (`clippy::float_cmp = warn`).
- Relative `PhotoSize` statt Gewichte (Beschluss 2026-12-14, ausdrückliche Nutzer-Freigabe): `Full 1,0 / ThreeQuarter 0,75 / Half 0,5 / Quarter 0,25` als Anteil der **längeren Nutzachse des Blatts** — Hochkant = Nutzhöhe, Quer = Nutzbreite. Die drei kleineren Stufen wirken als **weicher** Flächenschlüssel, gedeckelt durch `frame_aspect_bounds_with_cap`. `Full` ist eine **fixe Constraint** (volle Achse, andere Achse nativ ohne Cover, harte Kappe bleibt); andere Fotos fließen darum herum. Bei Kollision wird der spätere Constraint deterministisch zurückgenommen. Alte `*.foto.json` laden die Gewichtsnamen über Serde-Aliase. `Settings.ratios` entfällt. Siehe `docs/VALIDATION.md` L1.24.
- **Auto-Layout (Beschluss 2026-12-13, ausdrückliche Nutzer-Freigabe):** Stufe B prüft pro Rechteck **Zeilen- und Spalten-Partitionen** mit derselben Kostenfunktion und wählt deterministisch die bessere (kein RNG, kein GA). Der `max_aspect_factor` betrifft **nur** das Auto-Layout; manuell gezogene Rahmen haben keine Crop-Kappe und werden beim Neuarrangieren anderer Fotos nie verworfen (ein schmaler Auto-Rahmen darf keinen Total-Fallback auslösen). Spalten sind das transponierte Dual: gemeinsame Breite, Höhen wassergefüllt innerhalb der AR-Grenzen, `gap_mm` in beiden Achsen. Bündigkeit heißt jetzt: durchgehende Zeilenlinien **oder** durchgehende Spaltenlinien (L1.6). Orientierung, AR-Cap und nicht-destruktiver `<cutout>` bleiben unverändert.
- `gutter_mm` (Innenrand zur Falz) ist ein eigener Wert, nicht identisch mit `margin_mm`.
- **Doppelseiten (SPEC-08):** `kernel::layout::spread_indices` ist die einzige Quelle der Wahrheit
  für die Paarung. **Seite 1 ist eine einzelne rechte Seite**, danach `(2,3), (4,5), …`; die
  Paarung ist **global** über alle Sektionen (auch über Grenzen hinweg). `PageLayout.page_index`
  ist die globale 1-basierte Seitenzahl — Gutter-Seite und Export-Carrier folgen daraus, nie
  eine sektions-lokale Zählung. Ein `Photo.span`-Bild liegt in Spread-Koordinaten
  (`0 … 2·page_width_mm`), **auf der Falz zentriert** mit Breite aus der nativen Aspect Ratio
  (kein Vollbreit-Zwang) und geht über die Falz bei `page_width_mm`. **Seine Höhe wächst adaptiv**,
  wenn auf dem Spread wenige Restbilder sind (bis zur vollen Nutzhöhe, Beschluss 2026-12-06):
  keine langen weißen Streifen oben/unten mehr. Die übrigen Fotos liegen in Regionen **rund um**
  das Bild — aber nicht mehr in breit-flachen Vollbreit-Streifen (die ein Hochkantbild zum
  Querstreifen machten), sondern in einem äußeren Streifen über die volle Nutzhöhe plus kurzen
  Streifen ober-/unterhalb nur im x-Bereich des Bildes. Alle Rahmen halten
  `frame_aspect_bounds` ein.
- Jede reverse-engineerte Format-Annahme bekommt `// SPEC-07: …` mit Verweis auf
  `docs/MCFX_SPEC.md`. Ohne SPEC-Kommentar keine Format-Logik.
- Rust stable, Edition 2021, MSRV 1.85.0. Formatierung via `cargo fmt` (Unix-LF, siehe
  `.gitattributes`).
- Test-Ausnahme für `unwrap`/`expect`/`panic` ausschließlich über
  `#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]` im
  Crate-Root.

## 5. Format-Arbeit

`docs/MCFX_SPEC.md` ist die Quelle der Wahrheit für alles, was CEWE betrifft. Jede Annahme dort
hat eine ID (`SPEC-01` …), eine Quelle und einen Confidence-Grad
(`verified` / `reported` / `inferred`).

- `reported`/`inferred` ⇒ **muss** durch die L3-Probe (`M3a`) bestätigt werden, bevor Export-Code
  darauf baut.
- Neue Erkenntnis ⇒ zuerst `docs/MCFX_SPEC.md` aktualisieren (mit Quelle + Datum), dann Code.
- Das dm-Template (`*.mcfx`) ist eine **lokale Nutzerdatei** und wird nie eingecheckt.

## 6. Definition of Done — Validierung

Ausführlich in [`docs/VALIDATION.md`](docs/VALIDATION.md). Kurzfassung:

### L0 — bei JEDEM Task (immer selbst ausführen)
```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo deny check        # falls nicht installiert: explizit als "nicht verfügbar" vermerken
```
(`just check` = dasselbe.) `cargo test` enthält den VSA-Grenzen-Test.

**Commit-Pflicht:** Nach erfolgreicher Validierung werden die zum Task gehörenden
Änderungen **immer ohne weitere Rückfrage committet**. Bei roten oder nicht
verfügbaren Pflichtchecks wird nicht committet. Die Commit-Message nennt die exakt
ausgeführten Validierungs-Kommandos inkl. Exit-Codes.

**Fehlende Toolchain:** Wenn `cargo --version` (oder `python` für das L2-Oracle) fehlschlägt,
ist L0 **`nicht verfügbar`** und **kein Task darf als Done markiert werden**. Melde das explizit,
installiere nichts ohne Rückfrage und simuliere niemals ein grünes Ergebnis.
Installationsschritte: [`docs/SETUP.md`](docs/SETUP.md).

**Kanonischer L0-Befehl in dieser Umgebung:**
```powershell
powershell -NoProfile -File scripts/l0.ps1
```
Die Agent-Shell startet mit einem **gecachten PATH**; `cargo`/`rustfmt`/`cargo-clippy`/
`cargo-deny` sind im User-PATH, aber nicht automatisch im Prozess-PATH. Das Skript setzt
ihn selbst und meldet `L0 GRUEN` oder bricht mit Exit ≠ 0 ab. Der Werkzeug-Preflight
richtet sich nach der **aktiven** Toolchain: nur bei `*-windows-gnu` wird zusätzlich
`gcc.exe` verlangt (MSVC braucht keinen MinGW-Linker). Die vier nackten Cargo-Kommandos
funktionieren in einem normalen neuen Terminal ebenfalls.

**Stand 2026-12-03:** Rust 1.93.0 (`stable-x86_64-pc-windows-msvc`, Default),
`cargo-deny` 0.21.0 (gepinnt: 0.22.x verlangt rustc ≥ 1.95) installiert
→ `L0 GRUEN` (verifiziert 2026-12-03: `fmt=0 clippy=0 test=0 deny=0`, Exit 0).
**L2-Oracle installiert (2026-12-09):** Python 3.12.1-Venv unter
`C:\tools\cewe2pdf\.venv`, `cewe2pdf` 1.1/build 288, GTK3 3.24.31 und Poppler
(`pdfinfo`) 26.09.0. Smoke-Test mit Upstream-`.mcfx`: PDF mit 28 Seiten,
`cewe2pdf`/`mcfxextract`/`pdfinfo` jeweils Exit 0. Das beweist **nicht** die
dm-Kompatibilität eines Projektexports; L3 bleibt offen.
(Drift gegenüber 2026-11-30: gnu-Target + MinGW-WinLibs sind nicht mehr Default;
Details in [`docs/SETUP.md`](docs/SETUP.md) §0.)

### L1 — Layout/Preview-Tasks
Golden-Tests mit festem Seed, Invarianten: keine Überlappung, Rects innerhalb
`margin_mm`/`gutter_mm`, Abstände ≥ `gap_mm − ε`, **kein Strecken** (Cutout-Ausschnitt hat das
Rahmen-Seitenverhältnis, Bilddaten vollständig), **Größe vor Reihenfolge**
(Beschluss 2026-12-03): Gewichtsflächen within tolerance, Reihenfolge nur noch
**weich** (grob: Seitenzuordnung via zusammenhängende Blöcke; fein: Tie-Break
innerhalb gleicher Gewichte). Siehe `docs/VALIDATION.md` L1.5 / L1.7.

### L2 — Export-Tasks
`cargo test --test export_roundtrip` + `mcfx-check`: Schema, `application_id`,
`data.mcf`/`folderid.xml`, **Hashgleichheit der Produktfelder mit dem Template**,
ganzzahliges `bundlesize`, `normalpages`/`totalpages`, `pagenr`-Sequenz, Koordinaten,
`safecontainer`-Verweise → BLOBs → gültige JPEG/PNG, XML-Snapshot.

**Externes Orakel** (headless, agent-ausführbar): `cewe2pdf.py buch.mcfx` muss mit Exit 0 ein PDF
erzeugen, `pdfinfo`/`qpdf --show-npages` muss eine plausible Seitenzahl liefern; `mcfxextract`
dient als zweiter unabhängiger Reader. `cewe2pdf` ist **nur ein externer Prozess**, keine
Dependency (GPL-3.0 bleibt damit außen vor).

### L3 — Template-Probe (M3a)
Agent erzeugt `validation/probe/kalibrierung.mcfx` + `probe_expected.toml`. Ein Mensch öffnet es
in dm Fotowelt 8.1.3 und füllt `validation/probe_result.toml`. Agent fährt
`cargo test --test probe_consistency`.

### L4 — nicht agent-prüfbar
Druckqualität, Farben, dm-Auflösungswarnungen, Bestell-Upload, Reklamation → „menschliche
Abnahme", **nie** in ein automatisiertes „Done" aufnehmen.

## 7. Anti-Halluzinations-Regeln (sehr wichtig)

1. **Die dm/CEWE-App hat keinen bekannten CLI-/Headless-/`--validate`-Modus.** Du kannst sie
   nicht selbst öffnen. Behaupte niemals „dm öffnet das Projekt", „bei dm validiert" oder
   „bestellbar", es sei denn `validation/probe_result.toml` existiert mit `opened = true` **und**
   `carrier_confirmed = true` und `cargo test --test probe_consistency` ist grün.
2. Ein fehlendes Oracle (`cewe2pdf` / `pdfinfo` nicht installiert) wird als
   **„nicht verfügbar"** protokolliert — **niemals** als „bestanden" simuliert oder übergangen.
3. Kein Task gilt als Done, solange ein Pflichtcheck fehlt. „Sieht gut aus" ist kein Check.
4. Jeder Task/Commit/PR nennt die **exakt ausgeführten Kommandos inkl. Exit-Codes**.
5. Bei unklarer Format-Lage: **Probe bauen**, nicht raten. Unsicherheit explizit benennen.

## 8. Abhängigkeiten & Lizenzen

- Vor jeder neuen Dependency: `cargo deny check` (Lizenzen, Advisories, Sources).
- `deny.toml` erlaubt **kein** AGPL/GPL. Neue Lizenz ⇒ `deny.toml` ändern **und** im PR begründen.
- Begründete Ergänzungen (Stand 2026-11-30, M0/M3): `BSL-1.0` (Boost, via
  `arboard`/`clipboard-win` für egui), `OFL-1.1` + `Ubuntu-font-1.0`
  (`epaint_default_fonts`, Standard-Schriften), `NCSA` (`libfuzzer-sys` als
  transitives Dev-ResultSet). Alle vier sind permissiv; AGPL/GPL bleiben gesperrt.
  Zusätzlich wurde `eframe` ohne das `accesskit`-Feature gebaut, weil es auf Linux
  ein `zbus_xml` mit veralteter, von RUSTSEC gemeldeter `quick-xml` zieht.
- **Ignorierte Advisories (Stand 2026-12-03):** Mit dem aktuellen RustSec-Index meldet
  `cargo deny check` fünf `unmaintained`-Advisories (keine Schwachstellen) in rein
  transitiven GUI-Abhängigkeiten (`paste`, `ttf-parser`, `zvariant`, `zbus_names`,
  `zvariant_derive`; alle „No safe upgrade is available!"). Sie stehen **einzeln mit
  Begründung** in `deny.toml` → `[advisories].ignore`, nicht als pauschales Abschalten.
  Bei jedem Dependency-Update Liste prüfen und obsolet gewordene Einträge entfernen.
  Ein Major-Upgrade von egui/rfd/zbus bleibt ein eigener Task.
- **Begründete Ergänzung (2026-12-07, Slice `immich`):** `ureq` 3 (MIT/Apache-2.0),
  `default-features = false`, Feature `native-tls`. Begründung: blocking HTTP-Client
  **ohne Async-Framework** (§3.6), TLS über den OS-Trust-Store (Windows: SChannel,
  Linux: OpenSSL) — wichtig für selbst gehostete Instanzen mit eigener CA; vermeidet
  den `aws-lc-rs`/`cmake`-C-Build der `rustls`-Variante. Vor dem Hinzufügen lief
  `cargo deny check`; einzige neue Lizenz ist **`CDLA-Permissive-2.0`**
  (`webpki-root-certs`, permissive Linux-Foundation-Lizenz, **kein** Copyleft,
  **kein** AGPL/GPL), einzeln in `deny.toml` gelistet. `ureq` liest bewusst **keine**
  Proxy-Env-Variablen (direkte Verbindung zur eigenen Instanz, deterministische Tests).
  Die REST-API von Immich (AGPL-3.0) wird nur **von außen** angesprochen — analog zum
  externen `cewe2pdf`-Orakel, also ohne AGPL-Code oder -Dependency im Repo.
- Templates, `*.foto.json`, generierte `.mcfx`/PDFs und `target/` sind in `.gitignore`.

## 9. Meilenstein-Regeln

| Milestone | Erst erlaubt, wenn |
|---|---|
| M0 | M−1-Setup `just check` grün |
| M1 | M0 JSON-Roundtrip-Test grün |
| M2 | M1 Golden-Tests grün |
| M3a | M2 komplett; eigenes Kalibrierungsbuch erzeugbar |
| **M3b** | **L3-Probe bestanden** — sonst KEIN Export-Code, der „dm-kompatibel" behauptet |
| M4 | M3b `mcfx-check` + Oracle grün |

Arbeite **einen Slice zu Ende**, bevor du den nächsten beginnst. Jeder Meilenstein ist ein
lauffähiger Vertical Slice (UI → Domain → Persistenz/Export), kein halbes Fundament.

## 10. Kommunikation

- Antworte auf Deutsch.
- Nenne Dateipfade immer relativ zum Repo-Root.
- Bei Abweichungen von diesem Dokument: erst nachfragen, nicht „pragmatisch" umgehen.
