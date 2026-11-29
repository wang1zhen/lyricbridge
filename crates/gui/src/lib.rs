//! LyricBridge desktop interface: GPUI with a Material Design 3 design system.

mod app;
mod assets;
mod md;
mod pages;
mod runtime;
#[cfg(feature = "screenshots")]
#[doc(hidden)]
pub mod screenshots;
mod state;
mod widgets;

use std::path::PathBuf;

use gpui::{App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use lyricbridge_core::settings::{self, AppPaths};
use lyricbridge_core::{Engine, i18n};

/// Options from the command line.
#[derive(Default)]
pub struct Options {
    pub data_dir: Option<PathBuf>,
    pub lang: Option<String>,
}

fn init_logging(
    paths: &AppPaths,
    enabled: bool,
) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::prelude::*;
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new(
            "warn,lyricbridge_core=info,lyricbridge_providers=info,lyricbridge_gui=info",
        )
    });
    let stderr = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_target(false);
    if enabled && std::fs::create_dir_all(&paths.log_dir).is_ok() {
        let appender = tracing_appender::rolling::daily(&paths.log_dir, "lyricbridge.log");
        let (writer, guard) = tracing_appender::non_blocking(appender);
        let file = tracing_subscriber::fmt::layer()
            .with_writer(writer)
            .with_ansi(false);
        let _ = tracing_subscriber::registry()
            .with(filter)
            .with(stderr)
            .with(file)
            .try_init();
        Some(guard)
    } else {
        let _ = tracing_subscriber::registry()
            .with(filter)
            .with(stderr)
            .try_init();
        None
    }
}

/// Opens the main window and runs until it closes.
pub fn run(options: Options) {
    let paths = options
        .data_dir
        .map(AppPaths::in_dir)
        .unwrap_or_else(AppPaths::detect);
    let loaded = match settings::load_or_init(&paths) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}; using default settings");
            settings::LoadedSettings {
                settings: Default::default(),
                imported_from: None,
            }
        }
    };
    let _guard = init_logging(&paths, loaded.settings.general.enable_file_logging);
    i18n::set_language(
        options
            .lang
            .as_deref()
            .unwrap_or(&loaded.settings.general.language),
    );
    let engine = match Engine::new(
        lyricbridge_providers::default_registry(),
        paths,
        loaded.settings,
    ) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("cannot start: {e}");
            return;
        }
    };

    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            cx.set_global(runtime::EngineGlobal(engine.clone()));
            let s = engine.settings();
            let dark = match s.general.theme {
                lyricbridge_core::model::ThemeMode::Dark => true,
                lyricbridge_core::model::ThemeMode::Light => false,
                lyricbridge_core::model::ThemeMode::System => {
                    matches!(
                        cx.window_appearance(),
                        gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
                    )
                }
            };
            md::MdTheme::new(&s.general.seed_color, dark).install(cx);
            app::bind_keys(cx);

            let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("LyricBridge".into()),
                        ..Default::default()
                    }),
                    window_min_size: Some(size(px(860.), px(620.))),
                    app_id: Some("lyricbridge".into()),
                    ..Default::default()
                },
                |window, cx| {
                    let root = cx.new(|cx| app::AppRoot::new(window, cx));
                    cx.new(|cx| gpui_component::Root::new(root, window, cx))
                },
            );
            if let Err(e) = opened {
                eprintln!("cannot open the window: {e}");
                cx.quit();
            }
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
        });
}
