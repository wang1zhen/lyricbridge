//! LyricBridge command line interface.

pub mod args;
pub mod output;
pub mod run;

use args::{Cli, Command};
pub use clap::{CommandFactory, Parser};
use lyricbridge_core::i18n::error_message;

/// Sets up logging for the command line (stderr; `RUST_LOG` overrides).
pub fn init_logging(verbose: u8, quiet: bool) {
    let level = if quiet {
        "error"
    } else {
        match verbose {
            0 => "warn",
            1 => "info",
            _ => "debug",
        }
    };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new(format!(
            "lyricbridge_core={level},lyricbridge_providers={level},lyricbridge_cli={level}"
        ))
    });
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(false)
        .try_init();
}

/// Runs a parsed command line (a command must be present) and returns the process exit code.
pub fn run(cli: Cli) -> i32 {
    let Some(command) = cli.command else {
        eprintln!("no command given; see --help");
        return run::exit::USAGE;
    };
    init_logging(cli.global.verbose, cli.global.quiet);
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let g = cli.global;
    let result = rt.block_on(async {
        let engine = run::open_engine(&g)?;
        match command {
            Command::Get(a) => run::get(engine, &g, a).await,
            Command::Search(a) => run::search(engine, &g, a).await,
            Command::Link(a) => run::link(engine, &g, a).await,
            Command::Convert(a) => run::convert(engine, a),
            Command::Local(a) => run::local(engine, &g, a).await,
            Command::Login(c) => run::login(engine, &g, c).await,
            Command::Providers => run::providers(engine, &g),
            Command::Config(c) => run::config(engine, c),
            Command::Cache(c) => run::cache(engine, &g, c),
            Command::Gui => {
                eprintln!("this build has no graphical interface (build with the `gui` feature)");
                Ok(run::exit::USAGE)
            }
        }
    });
    match result {
        Ok(code) => code,
        Err(e) => {
            let msg = e
                .downcast_ref::<lyricbridge_core::Error>()
                .map(error_message)
                .unwrap_or_else(|| format!("{e:#}"));
            eprintln!("error: {msg}");
            run::exit_code_for(&e)
        }
    }
}
