//! Live coverage matrix: every registered provider × nine songs in Chinese, Japanese and English.
//!
//! Run with `cargo test -p lyricbridge-providers --test matrix -- --ignored --nocapture`. It prints one row
//! per provider and song, then a summary grid. Providers run in parallel, songs one after another.

use std::time::Duration;

use lyricbridge_core::lyric::normalize::normalize;
use lyricbridge_core::model::{Lyrics, SearchItem, SearchKind};
use lyricbridge_core::provider::{Credentials, DynProvider, RequestCx};
use lyricbridge_providers::default_registry;

struct Case {
    lang: &'static str,
    keyword: &'static str,
    /// Accepted spellings of the title (lowercase).
    titles: &'static [&'static str],
    /// Accepted spellings of the original artist (lowercase); anything else counts as a cover.
    artists: &'static [&'static str],
}

const CASES: &[Case] = &[
    Case {
        lang: "zh",
        keyword: "晴天 周杰伦",
        titles: &["晴天"],
        artists: &["周杰伦", "周杰倫", "jay chou"],
    },
    Case {
        lang: "zh",
        keyword: "后来 刘若英",
        titles: &["后来", "後來"],
        artists: &["刘若英", "劉若英", "rene liu"],
    },
    Case {
        lang: "zh",
        keyword: "夜空中最亮的星 逃跑计划",
        titles: &["夜空中最亮的星"],
        artists: &["逃跑计划", "逃跑計劃", "escape plan"],
    },
    Case {
        lang: "ja",
        keyword: "Lemon 米津玄師",
        titles: &["lemon"],
        artists: &["米津玄師", "米津玄师", "kenshi yonezu"],
    },
    Case {
        lang: "ja",
        keyword: "夜に駆ける YOASOBI",
        titles: &[
            "夜に駆ける",
            "夜に駆け",
            "yoru ni kakeru",
            "racing into the night",
        ],
        artists: &["yoasobi"],
    },
    Case {
        lang: "ja",
        keyword: "残酷な天使のテーゼ 高橋洋子",
        titles: &[
            "残酷な天使のテーゼ",
            "残酷な天使の",
            "残酷天使",
            "zankoku na tenshi",
        ],
        artists: &["高橋洋子", "高桥洋子", "yoko takahashi"],
    },
    Case {
        lang: "en",
        keyword: "Yellow Coldplay",
        titles: &["yellow"],
        artists: &["coldplay"],
    },
    Case {
        lang: "en",
        keyword: "Shape of You Ed Sheeran",
        titles: &["shape of you"],
        artists: &["ed sheeran"],
    },
    Case {
        lang: "en",
        keyword: "Someone Like You Adele",
        titles: &["someone like you"],
        artists: &["adele"],
    },
];

#[derive(Default)]
struct Row {
    rank: Option<usize>,
    /// The opened result has the right title but another artist.
    cover: bool,
    top: String,
    lines: usize,
    timed: bool,
    translation: usize,
    transliteration: usize,
    /// `None` when the provider has no word-timed lyrics at all.
    verbatim: Option<bool>,
    error: Option<String>,
}

impl Row {
    fn grade(&self) -> &'static str {
        match (self.error.is_some(), self.lines) {
            (false, n) if n >= 5 && self.rank.is_some() && !self.cover && self.timed => "✓",
            (false, n) if n > 0 => "~",
            _ => "✗",
        }
    }
}

fn non_empty_lines(s: &str) -> usize {
    s.lines().filter(|l| !l.trim().is_empty()).count()
}

fn is_word_timed(l: &Lyrics) -> bool {
    l.original
        .lines()
        .any(|line| line.matches('[').count() > 2 || line.matches('<').count() > 2)
}

async fn run_case(p: &DynProvider, cx: &RequestCx, case: &Case) -> Row {
    let mut row = Row::default();
    let results = match p.search(cx, case.keyword, SearchKind::Song).await {
        Ok(r) => r,
        Err(e) => {
            row.error = Some(format!("search: {e}"));
            return row;
        }
    };
    let Some(first) = results.items.first() else {
        row.error = Some("no results".into());
        return row;
    };
    row.top = first.title().to_owned();
    // Open the first result by the right artist, like a user scanning the list would; else the first
    // result with the right title (a cover).
    let title_ok = |i: &SearchItem| {
        let t = i.title().to_lowercase();
        case.titles.iter().any(|want| t.contains(want))
    };
    let artist_ok = |i: &SearchItem| match i {
        SearchItem::Song { artists, .. } => {
            let a = artists.join(" ").to_lowercase();
            case.artists.iter().any(|want| a.contains(want))
        }
        _ => false,
    };
    let top10 = || results.items.iter().take(10);
    row.rank = top10().position(|i| title_ok(i) && artist_ok(i));
    if row.rank.is_none() {
        row.rank = top10().position(title_ok);
        row.cover = row.rank.is_some();
    }
    let item = &results.items[row.rank.unwrap_or(0)];
    row.top = item.title().to_owned();
    let song = match p.songs(cx, &[item.display_id().to_owned()]).await {
        Ok(mut v) if !v.is_empty() => match v.remove(0).1 {
            Ok(s) => s,
            Err(e) => {
                row.error = Some(format!("song: {e}"));
                return row;
            }
        },
        Ok(_) => {
            row.error = Some("song: empty".into());
            return row;
        }
        Err(e) => {
            row.error = Some(format!("song: {e}"));
            return row;
        }
    };
    if !song.artists.is_empty() {
        row.top = format!("{} — {}", song.name, song.artists.join("/"));
    }
    match p.lyrics(cx, &song, false).await {
        Ok(raw) => {
            let l = normalize(p.id().clone(), &raw, song.duration_ms, false);
            row.lines = non_empty_lines(&l.original);
            row.timed = l.original.contains("[0") || l.original.contains("[1");
            row.translation = non_empty_lines(&l.translation);
            row.transliteration = non_empty_lines(&l.transliteration);
        }
        Err(e) => {
            row.error = Some(format!("lyrics: {e}"));
            return row;
        }
    }
    if p.descriptor().capabilities.verbatim {
        row.verbatim = Some(match p.lyrics(cx, &song, true).await {
            Ok(raw) => is_word_timed(&normalize(p.id().clone(), &raw, song.duration_ms, true)),
            Err(_) => false,
        });
    }
    row
}

fn http_client() -> reqwest::Client {
    lyricbridge_core::http::build_client(&Default::default()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn provider_language_matrix() {
    let registry = default_registry();
    let mut tasks = Vec::new();
    for p in registry.all().iter().map(std::sync::Arc::clone) {
        tasks.push(tokio::spawn(async move {
            let mut creds = Credentials::new();
            p.init_credentials(&mut creds);
            let cx = RequestCx::new(http_client(), creds);
            let mut rows = Vec::new();
            for case in CASES {
                let row = tokio::time::timeout(Duration::from_secs(90), run_case(&p, &cx, case))
                    .await
                    .unwrap_or_else(|_| Row {
                        error: Some("timeout".into()),
                        ..Default::default()
                    });
                rows.push(row);
            }
            (p.id().to_string(), rows)
        }));
    }
    let mut table = Vec::new();
    for t in tasks {
        table.push(t.await.unwrap());
    }

    for (id, rows) in &table {
        eprintln!("\n=== {id}");
        for (case, r) in CASES.iter().zip(rows) {
            let verbatim = match r.verbatim {
                None => "-",
                Some(true) => "word",
                Some(false) => "line",
            };
            let rank = match (r.rank, r.cover) {
                (Some(x), false) => (x + 1).to_string(),
                (Some(x), true) => format!("{}c", x + 1),
                (None, _) => "✗".into(),
            };
            eprintln!(
                "{} [{}] {:<28} rank {:<3} lines {:>3} timed {:<5} trans {:>3} roman {:>3} verbatim {:<4} | {}{}",
                r.grade(),
                case.lang,
                case.keyword,
                rank,
                r.lines,
                r.timed,
                r.translation,
                r.transliteration,
                verbatim,
                r.top,
                r.error
                    .as_deref()
                    .map(|e| format!("  ERROR {e}"))
                    .unwrap_or_default(),
            );
        }
    }

    eprintln!(
        "\n{:<14} {}",
        "provider",
        CASES.iter().map(|c| c.lang).collect::<Vec<_>>().join(" ")
    );
    for (id, rows) in &table {
        let ok = rows.iter().filter(|r| r.grade() == "✓").count();
        eprintln!(
            "{:<14} {}   {ok}/{}",
            id,
            rows.iter()
                .map(|r| format!("{} ", r.grade()))
                .collect::<String>()
                .trim_end(),
            rows.len()
        );
    }

    // Catalogs differ (Soda lacks most of these originals and returns covers), so only require every
    // provider to deliver lyrics for something; the grid above shows the rest.
    for (id, rows) in &table {
        assert!(
            rows.iter().any(|r| r.grade() != "✗"),
            "{id} delivered no lyrics at all"
        );
    }
}
