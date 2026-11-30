//! L3-Vertrag: vergleicht `probe_expected.toml` mit der **vom Menschen**
//! ausgefüllten `probe_result.toml`. Fehlt letztere, ist das Ergebnis explizit
//! „ausstehend" — niemals „bestanden" (AGENTS.md §7).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{fs, path::Path};

use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct Expected {
    probe: ExpectedProbe,
    #[serde(default)]
    pages: Vec<ExpectedPage>,
}

#[derive(Debug, Deserialize)]
struct ExpectedProbe {
    page_count: u16,
    carrier_rule: String,
    normalpages_expected: u16,
    totalpages_expected: u16,
}

#[derive(Debug, Deserialize)]
struct ExpectedPage {
    index: u16,
    seen_on: String,
}

#[derive(Debug, Deserialize)]
struct ResultFile {
    meta: Meta,
    #[serde(default)]
    observed: Vec<Observed>,
}

#[derive(Debug, Deserialize)]
struct Meta {
    dm_version: String,
    date: String,
    opened: bool,
    carrier_confirmed: bool,
}

#[derive(Debug, Deserialize)]
struct Observed {
    page: u16,
    seen_on: String,
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn l3_contract_is_consistent_when_observation_exists() {
    let expected: Expected = toml::from_str(
        &fs::read_to_string(root().join("validation/probe_expected.toml"))
            .expect("Erwartung eingecheckt"),
    )
    .expect("Erwartung ist gültiges TOML");
    assert_eq!(
        expected.probe.page_count,
        u16::try_from(expected.pages.len()).unwrap()
    );
    assert_ne!(expected.probe.carrier_rule, "");
    assert_eq!(
        expected.probe.totalpages_expected,
        expected.probe.normalpages_expected + 5,
        "SPEC-10: totalpages = Innenseiten + 5"
    );

    let result_path = root().join("validation/probe_result.toml");
    if !result_path.exists() {
        eprintln!(
            "L3 ausstehend: validation/probe_result.toml fehlt. \
             Erlaubte Aussage: 'Headless validiert (L0–L2), GUI-Öffnen in dm ausstehend'."
        );
        return;
    }

    let result: ResultFile =
        toml::from_str(&fs::read_to_string(&result_path).expect("Beobachtung lesbar"))
            .expect("Beobachtung ist gültiges TOML");
    assert!(
        result.meta.opened,
        "probe_result.toml: opened muss true sein"
    );
    assert!(
        result.meta.carrier_confirmed,
        "probe_result.toml: carrier_confirmed muss true sein"
    );
    assert!(!result.meta.dm_version.is_empty(), "dm_version fehlt");
    assert!(!result.meta.date.is_empty(), "date fehlt");

    for page in &expected.pages {
        let observed = result
            .observed
            .iter()
            .find(|entry| entry.page == page.index)
            .unwrap_or_else(|| panic!("Seite {} wurde nicht beobachtet", page.index));
        assert_eq!(
            observed.seen_on, page.seen_on,
            "Seite {} falsch zugeordnet",
            page.index
        );
    }
}
