//! `lyricbridge-cli`: the command line only, as a console program.
//!
//! On Windows `lyricbridge.exe` is a GUI program, so shells do not wait for it and its output lands after the
//! prompt. This console build is what the installer puts on `PATH`. `lyricbridge-cli gui` opens the GUI.

use std::path::PathBuf;
use std::process::Command as Process;

use lyricbridge_cli::args::{Cli, Command};
use lyricbridge_cli::{CommandFactory, Parser};

fn main() {
    let cli = Cli::parse();
    match cli.command {
        None => {
            let _ = Cli::command().print_help();
            std::process::exit(2);
        }
        Some(Command::Gui) => std::process::exit(open_gui()),
        Some(_) => std::process::exit(lyricbridge_cli::run(cli)),
    }
}

/// Starts the GUI program installed next to this one (or one folder up, the installer's layout).
fn open_gui() -> i32 {
    let name = format!("lyricbridge{}", std::env::consts::EXE_SUFFIX);
    let here = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from));
    let candidates = here
        .iter()
        .flat_map(|d| [d.join(&name), d.join("..").join(&name)]);
    for exe in candidates.filter(|p| p.is_file()) {
        if Process::new(&exe)
            .args(std::env::args_os().skip(1))
            .spawn()
            .is_ok()
        {
            return 0;
        }
    }
    eprintln!("{name} not found next to lyricbridge-cli");
    1
}
