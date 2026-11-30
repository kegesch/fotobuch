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
# Ab M1 (Layout):     just layout-goldens   -> cargo test --test layout_goldens
# Ab M2 (Export):     just validate-mcfx    -> cargo run --bin mcfx-check
# Ab M3a (Probe):     just probe            -> cargo run --bin probe
#                     just probe-consistency-> cargo test --test probe_consistency
# Ab M3b (Oracle):    just oracle           -> cewe2pdf + pdfinfo/qpdf
# Werden bewusst erst angelegt, wenn der jeweilige Slice existiert. Ein Rezept,
# das auf ein nicht existierendes Binary zeigt, waere ein falsches "gruen".
# ---------------------------------------------------------------------------
