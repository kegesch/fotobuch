# L0-Basischecks (PLAN.md §0.4 / docs/VALIDATION.md).
# Aufruf:  powershell -NoProfile -File scripts/l0.ps1
#
# Warum dieses Skript: Die Agent-Shell startet mit einem gecachten PATH, der
# nach einer Rust-/scoop-Installation nicht automatisch aktualisiert wird.
# Ein normales neues Terminal hat die User-PATH-Eintraege bereits; dieses
# Skript macht die Checks trotzdem in JEDEM Prozess deterministisch.
#
# Regel (AGENTS.md §7): Fehlt ein Werkzeug, wird "nicht verfuegbar" gemeldet
# und mit Exit != 0 abgebrochen - niemals "bestanden" simuliert.

$ErrorActionPreference = 'Continue'
$cargoBin = Join-Path $HOME '.cargo\bin'
$mingwBin = Join-Path $HOME 'scoop\apps\mingw-winlibs\current\bin'
$scoopShims = Join-Path $HOME 'scoop\shims'
$env:PATH = "$cargoBin;$mingwBin;$scoopShims;$env:PATH"

foreach ($tool in @('cargo.exe', 'gcc.exe', 'cargo-deny.exe')) {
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
