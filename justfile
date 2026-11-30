# fotobuch - Task-Runner (Komfort).
# Jedes Rezept steht zusaetzlich als nacktes Cargo-Kommando in PLAN.md §0.1 / §0.4,
# damit ein Agent ohne `just` nicht blockiert.
# Falls `just` auf Windows kein `sh` findet: die vier Cargo-Zeilen direkt ausfuehren.

default: check

# Kanonisch in dieser Umgebung: setzt PATH selbst, bricht bei fehlenden Tools ab.
l0:
    powershell -NoProfile -File scripts/l0.ps1

# L0 - bei JEDEM Task. Entspricht: fmt --check, clippy -D warnings, test, deny.
check: fmt-check clippy test

ci: check deny

fmt:
    cargo fmt --all

fmt-check:
    cargo fmt --all -- --check

clippy:
    cargo clippy --all-targets --all-features -- -D warnings

test:
    cargo test --all-targets

deny:
    cargo deny check

# ---------------------------------------------------------------------------
# Taskspezifische Checks (nur ausfuehren, wenn der Slice existiert).
# ---------------------------------------------------------------------------

# L1: deterministischer Layout-Snapshot
layout-goldens:
    cargo test --test layout_goldens

# L2: exportierte .mcfx gegen Spec + Template pruefen
validate-mcfx buch vorlage:
    cargo run --bin mcfx-check -- {{buch}} {{vorlage}}

# L2: Roundtrip + Snapshot
export-roundtrip:
    cargo test --test export_roundtrip

# M3a: Kalibrierungsbuch + Erwartung erzeugen (oeffnet nie die dm-App)
probe:
    cargo run --bin probe

# L3: nur Konsistenz einer vom Menschen gefuellten Beobachtung
probe-consistency:
    cargo test --test probe_consistency

# L2-Orakel: bewusst NICHT als Rezept mit "gruen" verdrahtet. Python/cewe2pdf
# sind hier nicht verfuegbar -> im Report "nicht verfuegbar" führen.
# oracle:
#   python /pfad/zu/cewe2pdf/cewe2pdf.py validation/probe/kalibrierung.mcfx
#   pdfinfo validation/probe/kalibrierung.pdf | grep Pages
