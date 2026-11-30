//! L2-Prüfer: `mcfx-check <buch.mcfx> [vorlage.mcfx]`.

use std::{env, path::PathBuf, process};

use fotobuch::slices::export_cewe::verify;

fn main() {
    let mut args = env::args().skip(1);
    let Some(file) = args.next() else {
        eprintln!("Aufruf: mcfx-check <buch.mcfx> [vorlage.mcfx]");
        process::exit(2);
    };
    let template = args.next().map(PathBuf::from);
    let report = match verify::verify(&PathBuf::from(file), template.as_deref()) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("mcfx-check: {error}");
            process::exit(1);
        }
    };
    for (name, ok, detail) in &report.checks {
        println!("[{}] {name}: {detail}", if *ok { "OK" } else { "FEHLER" });
    }
    if report.is_ok() {
        println!("mcfx-check: grün");
    } else {
        for issue in report.issues() {
            eprintln!("{issue}");
        }
        process::exit(1);
    }
}
