//! M3a: Kalibrierungsbuch + Erwartung erzeugen. Öffnet nie die dm-App.

use std::path::PathBuf;

fn main() {
    let root = match std::env::current_dir() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("Arbeitsverzeichnis nicht lesbar: {error}");
            std::process::exit(1);
        }
    };
    match fotobuch::slices::export_cewe::probe::run(&PathBuf::from(&root)) {
        Ok(paths) => {
            for path in paths {
                println!("{}", path.display());
            }
            println!("L3 ausstehend: Mensch muss validation/probe_result.toml in dm Fotowelt 8.1.3 füllen.");
        }
        Err(error) => {
            eprintln!("Probe fehlgeschlagen: {error}");
            std::process::exit(1);
        }
    }
}
