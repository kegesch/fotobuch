//! VSA als testbare Regel (PLAN.md §0.2): Ein Slice darf niemals Interna eines
//! anderen Slices importieren. Kommunikation nur über `kernel`-Events/AppState.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
};

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn own_slice(file: &Path, slices_root: &Path) -> String {
    let relative = file
        .strip_prefix(slices_root)
        .expect("Pfad liegt unter slices/");
    relative
        .components()
        .next()
        .expect("Datei liegt direkt in einem Slice-Ordner")
        .as_os_str()
        .to_string_lossy()
        .into_owned()
}

#[test]
fn no_cross_slice_imports() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let slices_root = root.join("src").join("slices");
    let mut files = Vec::new();
    collect_rs_files(&slices_root, &mut files);
    assert!(!files.is_empty(), "Es muessen Slice-Dateien vorhanden sein");

    let mut violations = Vec::new();
    for file in files {
        let source = fs::read_to_string(&file).expect("Slice-Quelltext lesbar");
        let mine = own_slice(&file, &slices_root);
        for line in source.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("use crate::slices::") {
                let imported = rest.split([':', '{', ' ', '\n']).next().unwrap_or_default();
                if !imported.is_empty() && imported != mine {
                    violations.push(format!(
                        "{}: importiert fremden Slice '{}' (eigener Slice: '{}')",
                        file.display(),
                        imported,
                        mine
                    ));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "VSA-Grenze verletzt:\n{}",
        violations.join("\n")
    );
}

#[test]
fn every_slice_has_mod_rs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let slices_root = root.join("src").join("slices");
    let mut queue = VecDeque::from([slices_root]);
    while let Some(dir) = queue.pop_front() {
        for entry in fs::read_dir(&dir)
            .expect("Slice-Verzeichnis lesbar")
            .flatten()
        {
            let path = entry.path();
            if path.is_dir() {
                assert!(
                    path.join("mod.rs").exists(),
                    "Slice-Ordner {} hat kein mod.rs",
                    path.display()
                );
                queue.push_back(path);
            }
        }
    }
}
