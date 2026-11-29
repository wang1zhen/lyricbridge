//! `lyricbridge`: without a command the graphical interface opens; with a command it runs on the terminal.

#![cfg_attr(all(windows, feature = "gui"), windows_subsystem = "windows")]

use lyricbridge_cli::Parser;
use lyricbridge_cli::args::Cli;
#[cfg(feature = "gui")]
use lyricbridge_cli::args::Command;

fn main() {
    #[cfg(all(windows, feature = "gui"))]
    attach_console();

    let cli = Cli::parse();
    #[cfg(feature = "gui")]
    if matches!(cli.command, None | Some(Command::Gui)) {
        lyricbridge_gui::run(lyricbridge_gui::Options {
            data_dir: cli.global.data_dir.clone(),
            lang: cli.global.lang.clone(),
        });
        return;
    }
    #[cfg(not(feature = "gui"))]
    if cli.command.is_none() {
        let _ = <Cli as lyricbridge_cli::CommandFactory>::command().print_help();
        std::process::exit(2);
    }
    std::process::exit(lyricbridge_cli::run(cli));
}

/// A GUI-subsystem program has no console; attach to the parent's so the command line still prints.
#[cfg(all(windows, feature = "gui"))]
fn attach_console() {
    unsafe extern "system" {
        fn AttachConsole(pid: u32) -> i32;
    }
    unsafe {
        AttachConsole(u32::MAX);
    }
}
