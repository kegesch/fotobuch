# L0-Basischecks (PLAN.md §0.4 / docs/VALIDATION.md).
# Aufruf:  powershell -NoProfile -File scripts/l0.ps1
#
# Warum dieses Skript: Die Agent-Shell startet mit einem gecachten PATH, der
# nach einer Rust-/scoop-Installation nicht automatisch aktualisiert wird.
# Ein normales neues Terminal hat die User-PATH-Eintraege bereits; dieses
# Skript macht die Checks trotzdem in JEDEM Prozess deterministisch.
#
# Toolchain-Stand 2026-12-03: Default ist stable-x86_64-pc-windows-msvc,
# d.h. es wird KEIN MinGW-Linker (gcc.exe) benoetigt. Wird bewusst wieder auf
# eine *-windows-gnu-Toolchain umgestellt, prueft das Skript gcc.exe zusaetzlich
# (siehe unten). Die Pruefung wird also an die aktive Toolchain angepasst, nicht
# aufgeweicht: ein fehlendes Werkzeug bleibt ein harter Abbruch.
#
# Regel (AGENTS.md §7): Fehlt ein Werkzeug, wird "nicht verfuegbar" gemeldet
# und mit Exit != 0 abgebrochen - niemals "bestanden" simuliert.

$ErrorActionPreference = 'Continue'
$cargoBin = Join-Path $HOME '.cargo\bin'
$scoopShims = Join-Path $HOME 'scoop\shims'
$env:PATH = "$cargoBin;$scoopShims;$env:PATH"

$tools = @('cargo.exe', 'rustfmt.exe', 'cargo-clippy.exe', 'cargo-deny.exe')
$activeToolchain = (& rustup show active-toolchain 2>$null)
if ($activeToolchain -match 'windows-gnu') {
    $mingwBin = Join-Path $HOME 'scoop\apps\mingw-winlibs\current\bin'
    $env:PATH = "$mingwBin;$env:PATH"
    $tools += 'gcc.exe'
}

foreach ($tool in $tools) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        Write-Output "L0 NICHT VERFUEGBAR: $tool fehlt (siehe docs/SETUP.md)"
        exit 2
    }
}

$repo = Split-Path -Parent $PSScriptRoot
Push-Location $repo
try {
    cargo fmt --all -- --check;                                $fmt = $LASTEXITCODE
    cargo clippy --all-targets --all-features -- -D warnings;  $clippy = $LASTEXITCODE
    cargo test --all-targets;                                  $test = $LASTEXITCODE
    cargo deny check;                                          $deny = $LASTEXITCODE

    Write-Output "L0 fmt=$fmt clippy=$clippy test=$test deny=$deny"
    if (($fmt -ne 0) -or ($clippy -ne 0) -or ($test -ne 0) -or ($deny -ne 0)) {
        Write-Output 'L0 ROT'
        exit 1
    }
    Write-Output 'L0 GRUEN'
    exit 0
} finally {
    Pop-Location
}
