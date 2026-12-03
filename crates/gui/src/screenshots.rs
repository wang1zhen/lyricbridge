//! Off-screen rendering of the pages (development aid, `screenshots` feature).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui::{AppContext, HeadlessAppContext, px, size};
use lyricbridge_core::engine::SongItem;
use lyricbridge_core::model::{Lyrics, Song};
use lyricbridge_core::provider::ProviderId;
use lyricbridge_core::settings::{AppPaths, Settings};

use crate::app::{AppRoot, Page};
use crate::pages::settings::Section;

fn sample_item() -> SongItem {
    SongItem {
        index: 1,
        song: Song {
            provider: ProviderId::NETEASE,
            id: "186016".into(),
            display_id: "186016".into(),
            name: "晴天".into(),
            artists: vec!["周杰伦".into()],
            album: "叶惠美".into(),
            cover_url: String::new(),
            duration_ms: 269_000,
            publish_date: "2003-07-31".into(),
            isrc: None,
        },
        lyrics: Lyrics {
            provider: ProviderId::NETEASE,
            original: "[00:29.730]故事的小黄花\n[00:32.910]从出生那年就飘着\n[00:36.160]童年的荡秋千\n[00:39.170]随记忆一直晃到现在".into(),
            translation: "[00:29.730]The little yellow flower of the story\n[00:32.910]Has been floating since the year I was born".into(),
            transliteration: String::new(),
            duration_ms: 269_000,
        },
        from_cache: false,
    }
}

fn settle(cx: &HeadlessAppContext) {
    let rounds = if std::env::var("LYRICBRIDGE_SHOTS_LIVE").is_ok() {
        60
    } else {
        8
    };
    for _ in 0..rounds {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(80));
    }
    cx.run_until_parked();
}

pub fn capture_all(out: &Path, dark: bool) {
    std::fs::create_dir_all(out).expect("output folder");
    let data = std::env::temp_dir().join(format!("lyricbridge-shots-{}", std::process::id()));
    let mut settings = Settings::default();
    settings.general.theme = if dark {
        lyricbridge_core::model::ThemeMode::Dark
    } else {
        lyricbridge_core::model::ThemeMode::Light
    };
    settings.general.auto_check_update = false;
    if let Ok(lang) = std::env::var("LYRICBRIDGE_LANG") {
        settings.general.language = lang;
    }
    lyricbridge_core::i18n::set_language(&settings.general.language);
    let engine = lyricbridge_core::Engine::new(
        lyricbridge_providers::default_registry(),
        AppPaths::in_dir(&data),
        settings,
    )
    .unwrap();

    let text_system: Arc<dyn gpui::PlatformTextSystem> =
        Arc::new(gpui_wgpu::CosmicTextSystem::new("Noto Sans CJK SC"));
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(crate::assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.allow_parking();
    cx.update(|cx| {
        gpui_component::init(cx);
        cx.set_global(crate::runtime::EngineGlobal(engine.clone()));
        crate::md::MdTheme::new("#6750A4", dark).install(cx);
        crate::app::bind_keys(cx);
    });
    let mut root_entity = None;
    let window = cx
        .open_window(size(px(1280.), px(820.)), |window, cx| {
            let root = cx.new(|cx| AppRoot::new(window, cx));
            root_entity = Some(root.clone());
            cx.new(|cx| gpui_component::Root::new(root, window, cx))
        })
        .expect("window");
    let root = root_entity.expect("root");
    settle(&cx);

    let shots: Vec<(
        &str,
        Box<dyn Fn(&mut AppRoot, &mut gpui::Window, &mut gpui::Context<AppRoot>)>,
    )> = vec![
        (
            "01-search-empty",
            Box::new(|r, w, cx| r.goto(Page::Search, w, cx)),
        ),
        (
            "02-search-song",
            Box::new(|r, w, cx| {
                r.goto(Page::Search, w, cx);
                let item = sample_item();
                r.library.update(cx, |l, cx| {
                    l.add(vec![item.clone()], Some("186016".into()), false, cx)
                });
                r.search.update(cx, |s, cx| s.show_item(item, w, cx));
            }),
        ),
        ("03-batch", Box::new(|r, w, cx| r.goto(Page::Batch, w, cx))),
        (
            "04-convert",
            Box::new(|r, w, cx| r.goto(Page::Convert, w, cx)),
        ),
        ("05-local", Box::new(|r, w, cx| r.goto(Page::Local, w, cx))),
        (
            "06-settings-lyrics",
            Box::new(|r, w, cx| r.goto(Page::Settings(Section::Lyrics), w, cx)),
        ),
        (
            "07-settings-extensions",
            Box::new(|r, w, cx| r.goto(Page::Settings(Section::Extensions), w, cx)),
        ),
        (
            "08-settings-network",
            Box::new(|r, w, cx| r.goto(Page::Settings(Section::Network), w, cx)),
        ),
        (
            "09-settings-download",
            Box::new(|r, w, cx| r.goto(Page::Settings(Section::Download), w, cx)),
        ),
        (
            "10-settings-application",
            Box::new(|r, w, cx| r.goto(Page::Settings(Section::Application), w, cx)),
        ),
        (
            "11-settings-shortcuts",
            Box::new(|r, w, cx| r.goto(Page::Settings(Section::Shortcuts), w, cx)),
        ),
    ];
    let mut shots = shots;
    if std::env::var("LYRICBRIDGE_SHOTS_LIVE").is_ok() {
        // A real exact search through the GUI flow (network).
        shots.push((
            "12-search-live",
            Box::new(|r, w, cx| {
                r.goto(Page::Search, w, cx);
                r.search.update(cx, |s, cx| {
                    s.query.update(cx, |q, cx| {
                        q.set_value("https://y.qq.com/n/ryqq/songDetail/001RaE0n4RrGX9", w, cx)
                    });
                    s.search(false, w, cx);
                });
            }),
        ));
        shots.push((
            "13-search-fuzzy",
            Box::new(|r, w, cx| {
                r.goto(Page::Search, w, cx);
                r.search.update(cx, |s, cx| {
                    s.query.update(cx, |q, cx| q.set_value("八部众曲", w, cx));
                    let soda = s.provider_index("soda");
                    s.set_provider(soda, w, cx);
                    s.search(true, w, cx);
                });
            }),
        ));
    }
    for (name, f) in shots {
        cx.update_window(window.into(), |_, w, cx| {
            root.update(cx, |r, cx| f(r, w, cx))
        })
        .ok();
        settle(&cx);
        cx.update_window(window.into(), |_, w, _| w.refresh()).ok();
        settle(&cx);
        match cx.capture_screenshot(window.into()) {
            Ok(img) => {
                let path = out.join(format!(
                    "{name}-{}.png",
                    if dark { "dark" } else { "light" }
                ));
                img.save(&path).expect("save png");
                println!("{}", path.display());
            }
            Err(e) => eprintln!("{name}: {e}"),
        }
    }
    let _ = std::fs::remove_dir_all(&data);
}
