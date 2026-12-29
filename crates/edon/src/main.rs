use std::path::Path;
use std::process::exit;
use std::{env, fs};

use edon_core::{Engine, Host};
use url::Url;

const USAGE: &str = "\
A JavaScript runtime built on Servo

Usage: edon run <file.js> [args...]
       edon <file.js> [args...]

Options:
  -h, --help     Print this help
  -V, --version  Print the version";

fn main() {
    let mut args = env::args().skip(1).peekable();
    match args.peek().map(String::as_str) {
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return;
        }
        Some("-V" | "--version") => {
            println!("edon {}", edon_core::VERSION);
            return;
        }
        Some("run") => {
            args.next();
        }
        _ => {}
    }
    let Some(file) = args.next() else {
        eprintln!("{USAGE}");
        exit(2);
    };
    if file.starts_with('-') {
        eprintln!("error: unknown option {file}\n\n{USAGE}");
        exit(2);
    }

    let main_module = match resolve(&file) {
        Ok(url) => url,
        Err(error) => fail(&format!("cannot run {file}: {error}")),
    };
    match engine().run(Host::new(main_module, args.collect())) {
        // Exit at once instead of returning: the program may be blocked in the
        // call that ended it, and there is nothing worth tearing down.
        Ok(code) => exit(code),
        Err(error) => fail(&error.to_string()),
    }
}

/// The only place that names a concrete engine.
#[cfg(feature = "engine-servo")]
fn engine() -> Box<dyn Engine> {
    Box::new(edon_engine_servo::ServoEngine)
}

#[cfg(not(feature = "engine-servo"))]
compile_error!("edon needs an engine: enable the `engine-servo` feature");

fn resolve(file: &str) -> std::io::Result<Url> {
    let path = fs::canonicalize(Path::new(file))?;
    Ok(Url::from_file_path(path).expect("canonical paths are absolute"))
}

fn fail(message: &str) -> ! {
    eprintln!("error: {message}");
    exit(1);
}
