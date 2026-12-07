# fotobuch

Sektionsbasierter Fotobuch-Generator in Rust, der **dm/CEWE `.mcfx`-Projektdateien** schreibt.

Sektionen → Bilder von der Platte → Reihenfolge → Seitenanzahl → Gewicht
(`Groß / Mittel / Klein / Sehr klein`) → automatische Anordnung mit
nicht-destruktivem `<cutout>`-Crop-Viewport → Preview → `.mcfx` für dm Fotowelt.
Ob die Datei sich dort öffnen und bestellen lässt, ist **nicht agent-prüfbar** (L3 offen).

> **Status:** M−1 bis M4 implementiert. L0 (fmt/clippy/test/deny), L1-Goldens und
> L2-Export-Roundtrip sind grün. **L3 ist offen:** `validation/probe_result.toml`
> muss von einem Menschen in dm Fotowelt 8.1.3 gefüllt werden; das L2-Orakel
> (`cewe2pdf`) ist hier nicht verfügbar. Daher gilt nur: *Headless validiert
> (L0–L2), GUI-Öffnen in dm ausstehend.* Details: [`PLAN.md`](PLAN.md) Kapitel 7.

## Einstieg für Menschen

| | |
|---|---|
| [`PLAN.md`](PLAN.md) | Gesamtplan — **Kapitel 0 = Setup, Linter, Validierung** steht bewusst zuerst |
| [`AGENTS.md`](AGENTS.md) | Verbindliche Regeln für Agenten (Scope, VSA, Definition of Done) |
| [`docs/VALIDATION.md`](docs/VALIDATION.md) | Wie ein Task validiert wird (L0–L4, Orakel, Probe) |
| [`docs/MCFX_SPEC.md`](docs/MCFX_SPEC.md) | Reverse-engineerte `.mcfx`-Annahmen mit `SPEC-XX`-IDs und Quellen |

## Setup prüfen

```powershell
powershell -NoProfile -File scripts/l0.ps1
# -> L0 fmt=0 clippy=0 test=0 deny=0 / "L0 GRUEN"
```

Das Skript setzt das PATH selbst (Rust + MinGW + cargo-deny) und bricht ab, falls ein Werkzeug
fehlt. Äquivalent in einem normalen Terminal:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo deny check
```

Oder `just check` / `just ci` / `just l0`. **Jeder Task** muss diese L0-Checks bestehen;
taskspezifische Checks (L1 Layout, L2 `.mcfx`, L3 Template-Probe) siehe `docs/VALIDATION.md`.
Toolchain-Stand und Installationsschritte: [`docs/SETUP.md`](docs/SETUP.md).

## Wichtige Einschränkung

`dm Fotowelt` / `CEWE FOTOWELT` hat **keinen CLI-/Headless-Modus**. „Öffnet die dm-App das
Projekt?" ist daher für einen Agenten nicht direkt prüfbar. Ersatz: `cewe2pdf` als unabhängiger
Headless-Reader (L2) plus eine Kalibrierungs-Probe mit eingecheckter Beweisdatei (L3).
Details: [`docs/VALIDATION.md`](docs/VALIDATION.md).

## Immich-Album als Bildquelle (M5)

In der linken Leiste steht neben „Ordner öffnen…" der aufklappbare Bereich
**„Immich-Album öffnen"**. Dort einmalig die Basis-URL der eigenen Instanz
(z. B. `https://immich.example.com`, ohne `/api`) und einen API-Key mit
`album.read`, `asset.read`, `asset.download` eintragen und speichern. Danach
„Alben laden" → Album wählen → „Album öffnen". Die Originale werden **einmalig**
in einen lokalen Cache geladen und erscheinen in derselben Bilder-Ablage wie ein
lokaler Ordner; von dort per Drag & Drop in die Sektionen ziehen.

- Zugangsdaten liegen **im Klartext** in `%APPDATA%\fotobuch\immich.json`
  (bzw. `XDG_CONFIG_HOME`), **nie** im `*.foto.json`. Die Datei ist wie ein
  Passwort zu behandeln.
- Der Cache (`%LOCALAPPDATA%\fotobuch\immich` bzw. `XDG_CACHE_HOME`) **nicht
  löschen**, solange gespeicherte Projekte Pfade dorthin enthalten — das
  `*.foto.json` speichert wie bei lokalen Ordnern nur Pfade, keine Bildkopien.
- Unterstützt werden JPEG/PNG/WebP/GIF/BMP/TIFF; Videos, HEIC und RAW werden
  übersprungen. HTTPS nutzt den OS-Trust-Store (eigene CA möglich).
- Proxy-Umgebungsvariablen werden ignoriert; es gibt keine dauernde
  Synchronisation (bewusst ein Snapshot pro Öffnen).

## Lizenz

MIT OR Apache-2.0. **AGPL/GPL-Code wird bewusst nicht übernommen** — `EddyXorb/fotobuch`
(AGPL-3.0) und `bash0/cewe2pdf` (GPL-3.0) dienen nur als Idee bzw. externes Werkzeug;
`deny.toml` sperrt entsprechende Dependencies ab.
