# SETUP.md — Toolchain

> Ergänzt [`PLAN.md`](../PLAN.md) Kapitel 0 und [`VALIDATION.md`](VALIDATION.md) L0.

## 0. Verifizierter Stand dieser Maschine (2026-12-09)

> **Toolchain-Drift gegenüber 2026-11-30:** Der Default wurde auf die
> **MSVC**-Toolchain umgestellt; MinGW/`gcc.exe` und das gnu-Target werden
> nicht mehr benötigt. `scripts/l0.ps1` prüft deshalb nur noch bei einer aktiv
> umgestellten `*-windows-gnu`-Toolchain zusätzlich `gcc.exe`.

| Komponente | Version / Pfad | Status |
|---|---|---|
| Rust | **1.93.0**, `stable-x86_64-pc-windows-msvc` (Default), rustfmt + clippy | ✅ installiert |
| Linker | MSVC (`link.exe` / `rust-lld`); kein MinGW nötig | ✅ `cargo test` linkt sauber |
| GNU-Toolchain / MinGW-WinLibs | `stable-x86_64-pc-windows-gnu` / `gcc.exe` | ⚠️ nicht (mehr) Default, nicht mehr installiert |
| `cargo-deny` | **0.21.0** (gepinnt, siehe §3) in `~/.cargo/bin/` | ✅ installiert |
| `just` | — | ❌ nicht installiert (optional, Komfort) |
| Python | **3.12.1** in `C:\tools\cewe2pdf\.venv` (global zusätzlich 3.13.3 per Scoop) | ✅ installiert |
| `cewe2pdf` | **1.1 / build 288** (`60001a8`) in `C:\tools\cewe2pdf` | ✅ installiert, Upstream-Fixture gesmoket |
| GTK3 / Cairo | **3.24.31**, `C:\Program Files\GTK3-Runtime Win64\bin` | ✅ installiert, User-PATH ergänzt |
| Poppler / `pdfinfo` | **26.09.0** per Winget | ✅ installiert, 28-Seiten-PDF gelesen |
| dm-Template | — | ❌ menschlich anzulegen (ab M3a) |

**Warum MSVC:** Auf dieser Maschine ist inzwischen die MSVC-Toolchain Default;
`cargo build`/`cargo test` linken damit ohne `gcc.exe`. Früher (2026-11-30) war
kein `link.exe` vorhanden, weshalb `mingw-winlibs` (~106 MB) + das gnu-Target
verwendet wurden — das ist nicht mehr nötig. Ein normales neues Terminal findet
alles über den User-PATH; die **Agent-Shell hat ein gecachtes PATH**, deshalb
gibt es `scripts/l0.ps1`.

```powershell
powershell -NoProfile -File scripts/l0.ps1
# L0 fmt=0 clippy=0 test=0 deny=0  ->  L0 GRUEN
```

`rustfmt` und `clippy` mussten dabei einmal an die echte Toolchain-Version angepasst werden
(`unused = { level = "warn", priority = -1 }` wegen `clippy::lint_groups_priority`,
`#[allow(clippy::missing_const_for_fn)]` nur für das leere M−1-`main`) — die Regeln selbst
bleiben unverändert streng.

---

## 1. Rust (zwingend, vor M0)

```powershell
winget install --id Rustlang.Rustup -e --accept-package-agreements --accept-source-agreements --silent
# Neue Shell oeffnen:
rustc --version          # >= 1.85.0
cargo --version
rustfmt --version
cargo clippy --version
```

Rust stable, Edition 2021, MSRV `1.85.0` (festgeschrieben in `Cargo.toml` und `clippy.toml`).
**Kein Nightly** — alle `rustfmt`/Clippy-Optionen sind bewusst stable-only.

## 2. Linker (Windows)

**Default seit 2026-12-03: MSVC.** Die Toolchain `stable-x86_64-pc-windows-msvc`
linkt über `link.exe` / `rust-lld`; es muss kein MinGW installiert werden.

```powershell
rustup default stable-x86_64-pc-windows-msvc
rustc -vV                    # host: x86_64-pc-windows-msvc
cargo test --all-targets     # Link muss ohne gcc.exe funktionieren
```

**Alternative (nur wenn bewusst auf GNU umgestellt wird):** Ohne Visual Studio /
Windows SDK fehlt `link.exe`; dann `mingw-winlibs` + gnu-Target verwenden.
`scripts/l0.ps1` erkennt eine aktive `*-windows-gnu`-Toolchain und prüft in
diesem Fall zusätzlich `gcc.exe`.

```powershell
scoop install mingw-winlibs
$env:PATH = "$HOME\.cargo\bin;$HOME\scoop\apps\mingw-winlibs\current\bin;$HOME\scoop\shims;$env:PATH"
rustup toolchain install stable-x86_64-pc-windows-gnu --profile minimal --component rustfmt --component clippy
rustup default stable-x86_64-pc-windows-gnu
gcc --version
rustup show          # active toolchain: stable-x86_64-pc-windows-gnu
```

**Linux (seit M5, Immich-Quelle):** `ureq` nutzt dort OpenSSL statt SChannel.
Für `cargo build` / L0 werden die OpenSSL-Entwicklungsheader (`libssl-dev`
bzw. `openssl-devel`) und `pkg-config` benötigt. Auf Windows (SChannel) ist
nichts Zusätzliches nötig.

## 3. `cargo-deny` (L0-Lizenzcheck)

```powershell
# Variante A: vorkompiliert (schnell; ohne MSRV-Huerde)
# https://github.com/EmbarkStudios/cargo-deny/releases -> *-x86_64-pc-windows-msvc.tar.gz
# SHA256 gegen .sha256-Asset pruefen, cargo-deny.exe nach ~/.cargo/bin/ kopieren

# Variante B: aus Quellen — VERSION AN DIE RUSTC-VERSION ANPASSEN.
# cargo-deny 0.22.x verlangt rustc >= 1.95; mit rustc 1.93 bleibt 0.21.0:
cargo install cargo-deny --version 0.21.0 --locked

cargo deny --version
```

**MSRV-Falle:** Ein nacktes `cargo install cargo-deny --locked` zieht die neueste
Version (0.22.3) und bricht mit *„requires rustc 1.95.0 or newer"* ab. Immer
`--version` passend zum aktiven `rustc --version` pinnen oder das
vorkompilierte Release-Binary nehmen. `deny.toml` ist ab 0.14 getestet;
`cargo deny check` ist bei Versionswechsel die Autorität.

Wenn nicht installiert: im Task-Report `cargo deny check: nicht verfügbar` vermerken. Die
Lizenz-Allowlist greift zusätzlich im CI-Job `licenses`. Hinweis: `deny.toml` setzt
`unused-allowed-license = "allow"`, solange das Projekt noch keine Dependencies hat.

## 4. `just` (optional, Komfort)

```powershell
winget install --id Casey.Just -e
just --version
# just check  ==  die vier Cargo-Kommandos
# just l0     ==  powershell -NoProfile -File scripts/l0.ps1
```

Ohne `just` einfach `scripts/l0.ps1` oder die vier Cargo-Kommandos direkt ausführen.

## 5. Python + `cewe2pdf` (L2-Oracle)

**Verifizierter Stand 2026-12-09:** Python 3.12.1-Venv, `cewe2pdf` 1.1/build 288,
GTK3 3.24.31 und Poppler 26.09.0 sind installiert. Der globale Python-3.13-Scoop-Build
bleibt unverändert; das Oracle nutzt ausschließlich die isolierte 3.12-Venv.

Reproduktion auf einem frischen Windows-System:

```powershell
winget install --id Python.Python.3.12 -e --accept-package-agreements --accept-source-agreements
py -3.12 --version

New-Item -ItemType Directory -Force C:\tools | Out-Null
git clone https://github.com/bash0/cewe2pdf.git C:\tools\cewe2pdf
py -3.12 -m venv C:\tools\cewe2pdf\.venv
& C:\tools\cewe2pdf\.venv\Scripts\python.exe -m pip install --upgrade pip
& C:\tools\cewe2pdf\.venv\Scripts\python.exe -m pip install -r C:\tools\cewe2pdf\requirements-pinned.txt

winget install --id tschoonj.GTKForWindows -e --silent --accept-package-agreements --accept-source-agreements
winget install --id oschwartz10612.Poppler -e --silent --accept-package-agreements --accept-source-agreements

$gtkBin = 'C:\Program Files\GTK3-Runtime Win64\bin'
$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if ($userPath -notlike "*$gtkBin*") {
    [Environment]::SetEnvironmentVariable('Path', "$userPath;$gtkBin", 'User')
}
```

Der GTK3-Installer legt Cairo unter `C:\Program Files\GTK3-Runtime Win64\bin` ab.
Dieses Verzeichnis ist im **User-PATH** eingetragen; ein neues Terminal übernimmt es automatisch.
In einer bereits geöffneten Shell kann der Pfad explizit gesetzt werden:

```powershell
$env:PATH = "C:\Program Files\GTK3-Runtime Win64\bin;$env:PATH"
& C:\tools\cewe2pdf\.venv\Scripts\python.exe C:\tools\cewe2pdf\cewe2pdf.py --version
```

Aufruf für ein Buch und den zweiten unabhängigen Reader:

```powershell
& C:\tools\cewe2pdf\.venv\Scripts\python.exe C:\tools\cewe2pdf\cewe2pdf.py buch.mcfx
pdfinfo buch.pdf

Push-Location C:\tools\cewe2pdf
& C:\tools\cewe2pdf\.venv\Scripts\python.exe -m utilities.mcfxextract.mcfxextract buch.mcfx -o .\unpacked
Pop-Location
```

`mcfxextract` muss als Modul aus der Repository-Wurzel gestartet werden; der direkte
Aufruf der `.py`-Datei findet den Upstream-Importpfad `infrastructure` nicht.

`cewe2pdf` ist **GPL-3.0** und wird **ausschließlich als externer Prozess** aufgerufen — niemals
als Crate-Dependency, niemals Code kopieren (`deny.toml` sperrt GPL/AGPL ab).

## 6. dm-Template (ab M3a, menschlich)

Einmalig in **dm Fotowelt 8.1.3** ein leeres Buch im Zielprodukt/-format anlegen und als
`.mcfx` speichern. Pfad in den App-Settings setzen. Templates liegen lokal unter `templates/`
und sind in `.gitignore` — sie werden **nie eingecheckt** (dm-spezifischer Artikelkatalog).

## 7. Verifikation — L0 muss echt grün sein

```powershell
powershell -NoProfile -File scripts/l0.ps1
Write-Output "exit=$LASTEXITCODE"
```

**`L0 GRUEN` / exit 0** ⇒ M−1 abgeschlossen, M0 darf beginnen. Jeder andere Wert (oder
„Befehl nicht gefunden") ⇒ Setup unvollständig, im Report als `nicht verfügbar` führen.

## 8. Reihenfolge der Meilenstein-Abhängigkeiten

```
docs/SETUP.md (Rust + Linker + cargo-deny gruen)   <-- hier: erledigt
   └── M−1: scripts/l0.ps1 -> L0 GRUEN              <-- hier: erledigt
         └── M0 Walking Skeleton
               └── M1 Layout + Preview (L1 Golden)
                     └── M2 Pagination
                           └── M3a Template-Probe (L3, braucht dm + Template)
                                 └── M3b Export (L2 + Oracle, braucht Python/cewe2pdf)
                                       └── M4 Politur
```
