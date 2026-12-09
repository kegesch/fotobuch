# fotobuch

Sektionsbasierter Fotobuch-Generator in Rust, der **dm/CEWE `.mcfx`-Projektdateien** schreibt.

Sektionen → Bilder von der Platte → Reihenfolge → Seitenanzahl → Gewicht
(`Groß / Mittel / Klein / Sehr klein`) → automatische Anordnung mit
nicht-destruktivem `<cutout>`-Crop-Viewport → Preview → `.mcfx` für dm Fotowelt.
Ob die Datei sich dort öffnen und bestellen lässt, ist **nicht agent-prüfbar** (L3 offen).

> **Status:** M−1 bis M4 implementiert. L0 (fmt/clippy/test/deny), L1-Goldens und
> L2-Export-Roundtrip sind grün. **L3 ist offen:** `validation/probe_result.toml`
> muss von einem Menschen in dm Fotowelt 8.1.3 gefüllt werden; das L2-Orakel
> (`cewe2pdf` + `pdfinfo`) ist installiert und mit einem Upstream-Fixture gesmoket.
> Daher gilt: *Headless validiert (L0–L2), GUI-Öffnen in dm ausstehend.*
> Details: [`PLAN.md`](PLAN.md) Kapitel 7.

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
(z. B. `http://umbrel.local:2283`, ohne `/api`; ohne Schema wird `http://`
angenommen) und einen API-Key eintragen. Danach „Alben laden" → Album wählen →
„Album öffnen". Die Ablage lädt zunächst **nur kleine Vorschaubilder** für
alle Bilder des Albums — schnell und speicherschonend. **Erst beim Ablegen in
eine Sektion** wird das Original nachgeladen; die Datei wird dabei am selben
Pfad atomar ersetzt, damit `*.foto.json` und der `.mcfx`-Export unverändert
gültig bleiben. Während des Ladens zeigt die Statuszeile `n/m Vorschaubilder
geladen …`; vier Threads laden parallel.

**HEIC/HEIF/RAW/AVIF** erscheinen jetzt ebenfalls: Immich liefert dafür bereits
ein vollständiges, nicht beschnittenes JPEG (`thumbnail?size=preview`, auf der
Testinstanz **1440×1920** bzw. **1920×1440**). Das ist die serverseitige
„HEIC → JPG"-Konvertierung — **kein** lokaler Decoder, **keine** neue
C-Dependency. Für sehr große Rahmen kann diese Auflösung eine
dm-Auflösungswarnung bedeuten (**L4 / menschliche Abnahme**); eine echte
Konvertierung in voller Auflösung wäre ein eigener Beschluss. Videos bleiben
außen vor.

**Der API-Key braucht zwingend `album.read`, `asset.read` und
`asset.download`.** Ohne `asset.download` antwortet Immich beim Original-Download
mit `403 Missing required permission: asset.download` — die App zeigt das dann
als klare Fehlermeldung an (verifiziert gegen Immich 3.4.2).

- **Sortierung:** Bilder erscheinen **immer aufsteigend nach Aufnahmedatum,
  ältestes zuerst**. Grundlage ist `fileCreatedAt` — dasselbe Feld, nach dem
  Immich das Album selbst sortiert (verifiziert gegen 3.4.2: `order=desc`
  entspricht exakt `fileCreatedAt` absteigend). `localDateTime` wird nur als
  Fallback genutzt, `createdAt` (Upload-Zeitpunkt) gar nicht, außer wenn beide
  fehlen. Gleichstände werden deterministisch per Asset-ID aufgelöst. Die
  Album-Einstellung `order` in Immich spielt für die App keine Rolle.
- **Immich v3:** `GET /api/albums/{id}` liefert seit v3 kein `assets`-Feld mehr;
  die App nutzt paginiert `POST /api/search/metadata` mit `albumIds` und hält
  den Inline-Pfad für v2 als Fallback vor.
- **Bilderzahl:** `assetCount` zählt auch Videos und weicht daher leicht ab.
  Beispiel (verifiziert 2026-12-08, Album „JGA", `assetCount=286`):
  **279 Bild-Assets + 8 Videos**, davon 167 HEIC und 112 JPEG. Seit dem
  Lazy-Loading erscheinen **alle 279** in der Ablage (früher nur die 112
  JPEG). Die Vorschaubilder brauchten im Test 6,6 MB / ~6 s statt ~271 MB
  für die Originale; zwei Drops waren in ~250 ms materialisiert.
- Zugangsdaten liegen **im Klartext** in `%APPDATA%\fotobuch\immich.json`
  (bzw. `XDG_CONFIG_HOME`), **nie** im `*.foto.json`. Die Datei ist wie ein
  Passwort zu behandeln.
- Der Cache (`%LOCALAPPDATA%\fotobuch\immich` bzw. `XDG_CACHE_HOME`) **nicht
  löschen**, solange gespeicherte Projekte Pfade dorthin enthalten — das
  `*.foto.json` speichert wie bei lokalen Ordnern nur Pfade, keine Bildkopien.
- Als Original nachgeladen werden JPEG/PNG/WebP/GIF/BMP/TIFF; HEIC/HEIF/
  RAW/AVIF nutzen Immichs JPEG-Preview als Finalbild. HTTPS nutzt den
  OS-Trust-Store: bei selbstsigniertem Zertifikat `http://` verwenden oder
  die CA im OS installieren.
- Proxy-Umgebungsvariablen werden ignoriert; es gibt keine dauernde
  Synchronisation (bewusst ein Snapshot pro Öffnen). Sehr große Alben
  (z. B. 800+ Fotos) brauchen entsprechend lange, zeigen aber Fortschritt.

## Lizenz

MIT OR Apache-2.0. **AGPL/GPL-Code wird bewusst nicht übernommen** — `EddyXorb/fotobuch`
(AGPL-3.0) und `bash0/cewe2pdf` (GPL-3.0) dienen nur als Idee bzw. externes Werkzeug;
`deny.toml` sperrt entsprechende Dependencies ab.
