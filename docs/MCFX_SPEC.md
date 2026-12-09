# MCFX_SPEC.md — Reverse-engineerte Format-Annahmen

> **Quelle der Wahrheit für alle CEWE-/dm-Formatlogik.** Jede Code-Zeile, die eine dieser
> Annahmen umsetzt, trägt `// SPEC-XX: …`. Confidence: `verified` (mehrere unabhängige Quellen
> / eigener Test), `reported` (eine Quelle), `inferred` (Schlussfolgerung).
>
> **Alles mit `reported`/`inferred` MUSS durch die L3-Probe (`M3a`) bestätigt werden**, bevor
> Export-Code darauf baut. Neue Erkenntnis ⇒ zuerst diese Datei ändern (Quelle + Datum), dann Code.
>
> Stand: 2026-12-09 (SPEC-19 um den verschiebbaren Crop-Mittelpunkt ergänzt).
> Die dm-Software ist `dm Fotowelt 8.1.3` (CEWE FOTOWELT Rebranding).

---

## Herkunft / Kontext

| | |
|---|---|
| Betreiber | `foto.dm.de` = CEWE FOTOWELT mit dm-Branding (Microsoft Store: Herausgeber CEWE; Linux-Paket lädt `setup_dm_Foto_by_CEWE.tgz`) |
| Version | 8.1.3 ([AUR](https://aur.archlinux.org/packages/dm-fotowelt), zuletzt aktualisiert 2026-07) |
| Keyaccount | dm hat einen **eigenen** Artikelkatalog (`…/Data/1320-de_DE/hps/…`). Deshalb: Template immer **aus der dm-Software** erzeugen, nie ein Pixum/CEWE-Projekt blind übernehmen |
| Vorgänger | `.mcf` (XML + `<Name>_mcf-Dateien`) bis ~7.2; `.mcfx` **ab 7.3** ([CEWE FAQ](https://cewe-fotoservice.at/service/faq.html)); `.xmcf` = macOS-Bundle |
| Bestellung | Bleibt in der dm-Software (Auftragsprüfung). Unsere App liefert nur die Datei. Kein CLI/Headless-Modus bekannt → siehe `docs/VALIDATION.md` |

---

## Container

| ID | Annahme | Confidence | Quelle |
|---|---|---|---|
| **SPEC-01** | `.mcfx` ist eine **plain SQLite-Datenbank** | `verified` | [cewe2pdf #119](https://github.com/bash0/cewe2pdf/issues/119), [stfnk/Cewe2pdf](https://github.com/stfnk/Cewe2pdf), [Knol 2026](https://www.kasperknol.com/local-ai-photo-book/), storyprism |
| **SPEC-02** | `PRAGMA application_id = 0x43455745` (ASCII „CEWE") | `reported` | storyprism README |
| **SPEC-03** | Schema: `CREATE TABLE Files(Filename TEXT PRIMARY KEY, Data BLOB, LastModified INTEGER);` — **eine** Tabelle | `verified` | cewe2pdf #119 (`.schema` Ausgabe), stfnk/Cewe2pdf |
| **SPEC-04** | Rows: `data.mcf` (XML), `folderid.xml` (Projekt-Ordner-UUID = XML-`folderID`), und **jedes Foto als eigene BLOB-Zeile** | `reported` | storyprism README |
| **SPEC-13** | CEWE paddet `data.mcf` mit `0xFB` auf 4-MB-Blöcke und hält eine leere `data.mcf~`-Backup-Zeile vor. **Optional** — ungepaddete Proben öffneten identisch; CEWE ergänzt es beim nächsten Speichern selbst | `reported` | storyprism README |
| **SPEC-14** | Keine bekannte Signatur, Prüfsumme oder Verschlüsselung. Deshalb funktioniert programmatisches Injizieren | `reported` | Knol 2026 („opened on the first try"), storyprism („generated probes the real software opened") |

## XML (`data.mcf`)

| ID | Annahme | Confidence | Quelle |
|---|---|---|---|
| **SPEC-05** | Root `<fotobook>` mit `art_id`, `productname`, URL-kodiertem `article_name`, `folderID`, `version`, `imagedir`; `<articleConfig normalpages totalpages>` | `verified` | storyprism, [cewe2pdf MCF-Feldinventar](https://github.com/bash0/cewe2pdf/blob/master/documents/CodexAnalysis/MCF_FIELD_INVENTORY.md) |
| **SPEC-06** | Reihenfolge der `page`-Elemente: `fullcover` (Rück+Front) → `spine` → `fullcover` → `emptypage` (Innenseite vorn) → `normalpage 1..N` → `emptypage` | `reported` | storyprism README |
| **SPEC-07** | Alle Areas einer Doppelseite liegen auf dem **linken/geraden `pagenr`-Datensatz**; der ungerade Datensatz bleibt leer. „areas for an odd album page can be stored in the preceding even-page record" | `reported` | cewe2pdf MCF-Feldinventar + `PROJECT_CONTEXT.md`, storyprism |
| **SPEC-08** | Bei gebundenen Büchern: Seite 1 = einzelne **rechte** Seite, letzte Seite = einzelne **linke**, Spreads dazwischen `(2,3), (4,5), …`. Der eröffnende `emptypage`-Datensatz kann bereits Seite 1 tragen. **Produktspezifisch → L3-Probe zwingend** | `inferred` | storyprism + cewe2pdf `PROJECT_CONTEXT.md` |
| **SPEC-09** | `bundlesize` jedes `page`-Elements = **ganze Doppelseite**. Beim Cover muss der Wert **ganzzahlig** gerundet sein — ein fraktionaler Wert lässt CEWE das Cover verwerfen und später in der Auftragsprüfung crashen (`CWRegionMath::detectInnerPageRect`) | `reported` | storyprism README |
| **SPEC-10** | `totalpages = Innenseiten + 5`. Gültige Seitenzahlen bei den dokumentierten Hardcover-Matt-Büchern: **26–202 in 4er-Schritten**; Rückenbreite = `base_width + ⌊(pages − 26)/16⌋ × block_width`. Werte stammen aus `products-<n>.xml` der Installation → **aus dem Template lesen, nicht hartcodieren** | `reported` | storyprism README |
| **SPEC-11** | Geometrie in **0,1 mm** (10 Einheiten/mm), Ursprung oben-links der beschnittenen Seite; Beschnitt 3 mm innen / 10 mm Cover. `<area areatype="imagearea">` → `<position left top width height rotation zposition>` (RotationGrad um den Flächenmittelpunkt), `<image filename="safecontainer:/…"><cutout left top scale/></image>`, `scale` = 0,1 mm pro Pixel | `verified` | storyprism, Knol 2026 (4100×2700 units = 410×270 mm), cewe2pdf-Feldinventar |
| **SPEC-12** | Bildreferenzen nutzen das Schema `safecontainer:/<Row-Name>` und zeigen auf eine BLOB-Zeile in `Files`. Der Name muss exakt matchen | `reported` | storyprism, Knol 2026 |
| **SPEC-19** | `<cutout left top width height scale>` beschreibt das **sichtbare Teilrechteck** des Quellbilds in Pixeln: `left`/`top` = Offset, `width`/`height` = Ausschnittsgröße, `scale` = 0,1 mm pro Ausschnitts-Pixel. Ein vom Vollbild abweichender Ausschnitt ist **nicht-destruktiv** (BLOB bleibt vollständig) und in der dm-GUI verschiebbar. **Nutzeränderung 2026-12-09:** Die Preview speichert einen normalisierten Bildmittelpunkt (`0..1`) pro Foto und setzt damit `left`/`top`; Größe und Seitenverhältnis des Cutouts bleiben unverändert. **Produktspezifisch → L3-Probe zwingend; bis dahin nur L0–L2 headless geprüft, kein „dm-kompatibel"-Claim** | `inferred` | storyprism README, cewe2pdf MCF-Feldinventar, eigenes `minimal.data.mcf.xml`; Beschluss 2026-12-02, ergänzt 2026-12-09 |

## Nicht im Scope, aber dokumentiert (damit niemand sie „zufällig" einbaut)

| ID | Annahme | Warum relevant |
|---|---|---|
| **SPEC-15** | Texte sind Qt-Rich-Text-HTML; CEWE druckt nur Fonts seiner `fonts-mac.xml`-„good"-Liste und substituiert andere mit Warnung | Wir erzeugen **keine** Texte ⇒ kein Font-Handling nötig |
| **SPEC-16** | Transparenz hat **kein** XML-Attribut; CEWE backt sie in eine RGBA-PNG-Zeile (mind. 150 dpi, sonst Druckauflösungswarnung) | Wir erzeugen **keine** Transparenz ⇒ Template-Hintergrund bleibt weiß |
| **SPEC-17** | Mit einer neueren Softwareversion gespeicherte Projekte lassen sich nicht in älteren Versionen öffnen | Generator muss auf die installierte dm-Version gepinnt werden; `dm_version` in `probe_result.toml` |
| **SPEC-18** | `cewe2pdf` dokumentiert ~206 XML- + 62 HTML/CSS-Felder; selbst dort: „based on reverse-engineering and guessing … no official specifications" | Erwartungshaltung: unser Scope ist bewusst minimal |

---

## Export-Strategie (Preserve-and-Replace)

1. `rusqlite` öffnet die **dm-Vorlage**, liest `data.mcf` + `folderid.xml`.
2. `xmltree` parst `data.mcf` in ein DOM. **Alle Nicht-`page`-Knoten bleiben unverändert**
   (Hashvergleich in L2, SPEC-05/09).
3. `page_mapper.rs` bildet unsere N **Einzelblätter** auf CEWE-Seitenknoten ab (SPEC-06/07/08),
   klont den ersten `normalpage` als Prototyp und setzt `pagenr`/Koordinaten sowie den
   nicht-destruktiven `<cutout>`-Ausschnitt (SPEC-10/11/19).
4. Bilder werden als BLOB-Zeilen geschrieben, `data.mcf` zurückgeschrieben, `application_id`
   gesetzt (SPEC-02), neue `.mcfx` gespeichert.
5. Padding/Backup (SPEC-13) überlassen wir CEWE.

**Nie tun:** Template-Produktfelder neu berechnen, Cover/Spine antasten, `bundlesize` fraktional
machen, ein Fremd-Retailer-Projekt als Vorlage nehmen.

---

## Quellen

- [bash0/cewe2pdf](https://github.com/bash0/cewe2pdf) — README, `PROJECT_CONTEXT.md`, `MCF_FIELD_INVENTORY.md`, `mcfx.py`
- [cewe2pdf Issue #119 — `.mcfx` = SQLite](https://github.com/bash0/cewe2pdf/issues/119)
- [stfnk/Cewe2pdf](https://github.com/stfnk/Cewe2pdf) — `.mcfx`-Schema, `Data`/`Filename`/`LastModified`
- [coolmast/storyprism — „CEWE project format"](https://github.com/coolmast/storyprism#cewe-project-format) *(ohne Lizenz: nur lesen, nichts übernehmen)*
- [Kasper Knol, 17.11.2026 — programmatisch `.mcfx` schreiben](https://www.kasperknol.com/local-ai-photo-book/)
- [CEWE FAQ — MCFX ab Version 7.3](https://cewe-fotoservice.at/service/faq.html)
- [AUR `dm-fotowelt` 8.1.3](https://aur.archlinux.org/packages/dm-fotowelt)
- [dm FAQ — kein PDF-Upload für CEWE Fotobuch](https://foto.dm.de/service/faq.html)
