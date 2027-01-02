#![forbid(unsafe_code)]

//! SigmaOS-hwdb — udev hardware database CLI.
//!
//! Commands:
//!   lookup <hwdb-dir-or-file> <modalias>
//!   list <hwdb-dir-or-file>
//!
//! `<hwdb-dir-or-file>` is a `.hwdb` file or a directory of `*.hwdb`
//! files (e.g. `/usr/lib/udev/hwdb.d`).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sigmaos_hwdb::hwdb::Hwdb;

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("sigmaos-hwdb: {msg}");
    ExitCode::FAILURE
}

const USAGE: &str = "usage: sigmaos-hwdb <command> <hwdb-path> [modalias]\n\
         \n\
         commands:\n\
         \x20 lookup <path> <modalias>   print matching KEY=value properties\n\
         \x20 list <path>                list match patterns";

fn usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2);
}

fn help() -> ! {
    println!("{USAGE}");
    std::process::exit(0);
}

fn load(path: &Path) -> Result<Hwdb, String> {
    if path.is_dir() {
        Hwdb::load_dir(path).map_err(|e| e.to_string())
    } else {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        Hwdb::parse(&text).map_err(|e| e.to_string())
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        help();
    }
    let Some((cmd, rest)) = args.split_first() else {
        usage();
    };

    match cmd.as_str() {
        "lookup" => {
            let (Some(p), Some(modalias)) = (rest.first(), rest.get(1)) else {
                usage()
            };
            let db = match load(Path::new(p)) {
                Ok(d) => d,
                Err(e) => return fail(format!("cannot load {}: {e}", PathBuf::from(p).display())),
            };
            let props = db.lookup(modalias);
            if props.is_empty() {
                println!("# no match for {modalias}");
            }
            for (k, v) in props {
                println!("{k}={v}");
            }
            ExitCode::SUCCESS
        }
        "list" => {
            let Some(p) = rest.first() else { usage() };
            let db = match load(Path::new(p)) {
                Ok(d) => d,
                Err(e) => return fail(format!("cannot load {}: {e}", PathBuf::from(p).display())),
            };
            for e in &db.entries {
                println!("{}\t{}", e.pattern, e.properties.len());
            }
            println!("# {} entries", db.entries.len());
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}
