//! Command implementations.

use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, anyhow, bail};
use lyricbridge_core::engine::{Engine, SongItem};
use lyricbridge_core::i18n::{self, error_message};
use lyricbridge_core::local::{self, LocalSaveOptions, Matcher, WriteResult};
use lyricbridge_core::lyric::{self, srt};
use lyricbridge_core::model::*;
use lyricbridge_core::provider::{AuthKind, CRED_COOKIE, LoginStatus, ProviderId};
use lyricbridge_core::settings::{self, AppPaths, Settings};
use lyricbridge_core::{Error, storage};
use serde_json::json;

use crate::args::*;
use crate::output::{Table, fmt_duration, status_label};

/// Exit codes.
pub mod exit {
    pub const OK: i32 = 0;
    pub const PARTIAL: i32 = 1;
    pub const USAGE: i32 = 2;
    pub const NEED_LOGIN: i32 = 3;
    pub const NETWORK: i32 = 4;
}

pub fn exit_code_for(e: &anyhow::Error) -> i32 {
    match e.downcast_ref::<Error>() {
        Some(Error::NeedLogin) => exit::NEED_LOGIN,
        Some(Error::Network(_) | Error::RateLimited | Error::ShortLinkUnreachable(_)) => {
            exit::NETWORK
        }
        Some(Error::InputIdIllegal(_) | Error::InputEmpty | Error::Config(_)) => exit::USAGE,
        _ => exit::PARTIAL,
    }
}

pub fn app_paths(global: &GlobalArgs) -> AppPaths {
    match &global.data_dir {
        Some(d) => AppPaths::in_dir(d),
        None => AppPaths::detect(),
    }
}

/// Loads settings, applies the global overrides and creates the engine.
pub fn open_engine(global: &GlobalArgs) -> anyhow::Result<Arc<Engine>> {
    let paths = app_paths(global);
    let loaded = settings::load_or_init(&paths)?;
    if let Some(from) = &loaded.imported_from
        && !global.quiet
    {
        eprintln!("Imported settings of MusicLyricApp from {}", from.display());
    }
    let mut s = loaded.settings;
    i18n::set_language(global.lang.as_deref().unwrap_or(&s.general.language));
    if let Some(proxy) = &global.proxy {
        if proxy.eq_ignore_ascii_case("direct") {
            s.network.proxy_mode = ProxyMode::Direct;
        } else {
            s.network.proxy_mode = ProxyMode::Http;
            s.network.proxy_host = proxy.clone();
        }
    }
    for (env, provider) in [
        ("LYRICBRIDGE_COOKIE_NETEASE", ProviderId::NETEASE),
        ("LYRICBRIDGE_COOKIE_QQ", ProviderId::QQ),
    ] {
        if let Ok(c) = std::env::var(env)
            && !c.trim().is_empty()
        {
            s.set_credential(
                &provider,
                CRED_COOKIE,
                lyricbridge_core::login::normalize_cookie(&c),
            );
        }
    }
    Ok(Engine::new(
        lyricbridge_providers::default_registry(),
        paths,
        s,
    )?)
}

fn apply_render(s: &mut Settings, r: &RenderArgs) {
    let l = &mut s.lyrics;
    if let Some(v) = r.format {
        l.format = v;
    }
    if let Some(v) = &r.types {
        l.kinds = v.clone();
    }
    if let Some(v) = r.layout {
        l.layout = v;
    }
    if let Some(v) = &r.separator {
        l.merge_separator = v.clone();
    }
    if r.separate_files {
        l.separate_isolated = true;
    }
    if let Some(v) = r.verbatim {
        l.verbatim = v;
    }
    if let Some(v) = r.chinese {
        l.chinese = v;
    }
    if let Some(v) = &r.lrc_timestamp {
        l.lrc_timestamp_format = v.clone();
    }
    if let Some(v) = &r.srt_timestamp {
        l.srt_timestamp_format = v.clone();
    }
    if r.keep_empty {
        l.ignore_empty = false;
    }
    if let Some(v) = r.missing_translation {
        l.lost_rule = v;
    }
    if let Some(v) = r.encoding {
        s.output.encoding = v;
    }
    if let Some(v) = r.line_ending {
        s.output.line_ending = v;
    }
}

fn validate_formats(s: &Settings) -> anyhow::Result<()> {
    for (f, lrc) in [
        (&s.lyrics.lrc_timestamp_format, true),
        (&s.lyrics.srt_timestamp_format, false),
    ] {
        let v = lyric::format::validate(f, lrc);
        if let Some(e) = v.error_key {
            bail!("{}: {}", f, i18n::t(e));
        }
    }
    Ok(())
}

fn provider_or_default(engine: &Engine, source: &Option<String>) -> anyhow::Result<ProviderId> {
    match source {
        Some(s) => {
            let id = ProviderId::from(s.trim().to_lowercase().as_str());
            engine.registry.require(&id)?;
            Ok(id)
        }
        None => Ok(engine.settings().search.provider),
    }
}

fn provider_name(engine: &Engine, id: &ProviderId) -> String {
    engine
        .registry
        .get(id)
        .map(|p| {
            let t = i18n::t(p.descriptor().name_key);
            if t == p.descriptor().name_key {
                p.descriptor().name.to_owned()
            } else {
                t
            }
        })
        .unwrap_or_else(|| id.to_string())
}

fn err(e: Error) -> anyhow::Error {
    anyhow::Error::new(e)
}

pub async fn get(engine: Arc<Engine>, g: &GlobalArgs, a: GetArgs) -> anyhow::Result<i32> {
    engine.update_settings(|s| {
        apply_render(s, &a.render);
        if let Some(n) = &a.name {
            s.output.file_name_template = n.clone();
        }
        if a.cover || a.audio {
            s.output.download_cover_and_audio = true;
        }
        if a.overwrite {
            s.output.conflict = FileConflict::Overwrite;
        }
        if a.append_number {
            s.output.conflict = FileConflict::AppendNumber;
        }
        if a.include_pure_music {
            s.output.skip_pure_music = false;
        }
    });
    validate_formats(&engine.settings())?;
    let provider = provider_or_default(&engine, &a.source.source)?;
    let kind = a.source.kind.unwrap_or(SearchKind::Song);
    let targets = engine
        .resolve_songs(&a.inputs.join(","), &provider, kind)
        .await
        .map_err(err)?;
    if !g.quiet && !g.json && !a.stdout && targets.len() > 1 {
        eprintln!("{} songs", targets.len());
    }
    let outcomes = engine.fetch_songs(&targets).await;

    let folder = a
        .output
        .clone()
        .or_else(|| engine.output_folder())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let mut failed = 0usize;
    let mut json_rows = Vec::new();
    let opts = engine.render_options();
    let mut stdout_docs = Vec::new();
    for o in outcomes {
        let item = match o.result {
            Ok(i) => i,
            Err(e) => {
                failed += 1;
                if g.json {
                    json_rows.push(json!({ "id": o.target.display_id, "provider": o.target.provider, "error": error_message(&e) }));
                } else {
                    eprintln!(
                        "✗ {} {}: {}",
                        o.target.provider,
                        o.target.display_id,
                        error_message(&e)
                    );
                }
                continue;
            }
        };
        let title = format!("{} - {}", item.song.name, item.song.artists.join(","));
        if a.stdout {
            match engine.render(&item.lyrics, &opts).await {
                Ok(docs) if !docs.is_empty() && !item.lyrics.is_empty() => {
                    if g.json {
                        json_rows.push(json!({ "song": item.song, "documents": docs }));
                    } else {
                        stdout_docs.push(docs.join("\n\n"));
                    }
                }
                Ok(_) => {
                    failed += 1;
                    eprintln!("✗ {title}: {}", error_message(&Error::LyricNotExist));
                }
                Err(e) => {
                    failed += 1;
                    eprintln!("✗ {title}: {}", error_message(&e));
                }
            }
            continue;
        }
        match engine.save_song(&item, &folder, None).await {
            Ok(out) => {
                if g.json {
                    json_rows.push(json!({
                        "song": item.song, "files": out.lyric_files, "cover": out.cover, "audio": out.audio,
                        "warnings": out.extra_errors,
                    }));
                } else if !g.quiet {
                    for f in &out.lyric_files {
                        println!("✓ {title} → {}", f.display());
                    }
                    for f in out.cover.iter().chain(out.audio.iter()) {
                        println!("  + {}", f.display());
                    }
                    for w in &out.extra_errors {
                        eprintln!("  ! {w}");
                    }
                }
            }
            Err(e) => {
                let skipped = matches!(e, Error::PureMusicSkipped | Error::LyricNotExist);
                if !skipped {
                    failed += 1;
                }
                if g.json {
                    json_rows.push(json!({ "song": item.song, "skipped": skipped, "error": error_message(&e) }));
                } else {
                    eprintln!(
                        "{} {title}: {}",
                        if skipped { "–" } else { "✗" },
                        error_message(&e)
                    );
                }
            }
        }
    }
    if g.json {
        println!("{}", serde_json::to_string_pretty(&json_rows)?);
    } else if a.stdout {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{}", stdout_docs.join("\n\n"))?;
    }
    Ok(if failed == 0 { exit::OK } else { exit::PARTIAL })
}

pub async fn search(engine: Arc<Engine>, g: &GlobalArgs, a: SearchArgs) -> anyhow::Result<i32> {
    let keyword = a.keyword.join(" ");
    let kind = a.kind.unwrap_or(SearchKind::Song);
    let aggregated = a
        .source
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("all"));
    let provider = if aggregated {
        engine.settings().search.provider
    } else {
        provider_or_default(&engine, &a.source)?
    };
    let results = engine
        .search(&keyword, &provider, kind, aggregated)
        .await
        .map_err(err)?;

    if g.json {
        let trimmed: Vec<_> = results
            .iter()
            .map(|r| SearchResults {
                items: r.items.iter().take(a.limit).cloned().collect(),
                ..r.clone()
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&trimmed)?);
        return Ok(exit::OK);
    }
    if a.ids_only {
        for r in &results {
            for item in r.items.iter().take(a.limit) {
                if aggregated {
                    println!("{} {}", r.provider, item.display_id());
                } else {
                    println!("{}", item.display_id());
                }
            }
        }
        return Ok(exit::OK);
    }
    let header: Vec<&str> = match kind {
        SearchKind::Song => vec!["#", "Source", "ID", "Title", "Artist", "Album", "Time"],
        SearchKind::Album => vec!["#", "Source", "ID", "Album", "Artist", "Songs", "Date"],
        SearchKind::Playlist => vec!["#", "Source", "ID", "Playlist", "Creator", "Songs", "Plays"],
    };
    let mut t = Table::new(header);
    let mut n = 0;
    for r in &results {
        let src = provider_name(&engine, &r.provider);
        for item in r.items.iter().take(a.limit) {
            n += 1;
            let row = match item {
                SearchItem::Song {
                    display_id,
                    title,
                    artists,
                    album,
                    duration_ms,
                } => {
                    vec![
                        n.to_string(),
                        src.clone(),
                        display_id.clone(),
                        title.clone(),
                        artists.join(", "),
                        album.clone(),
                        fmt_duration(*duration_ms),
                    ]
                }
                SearchItem::Album {
                    display_id,
                    name,
                    artists,
                    song_count,
                    publish_date,
                } => {
                    vec![
                        n.to_string(),
                        src.clone(),
                        display_id.clone(),
                        name.clone(),
                        artists.join(", "),
                        song_count.to_string(),
                        publish_date.clone(),
                    ]
                }
                SearchItem::Playlist {
                    display_id,
                    name,
                    author,
                    song_count,
                    play_count,
                    ..
                } => {
                    vec![
                        n.to_string(),
                        src.clone(),
                        display_id.clone(),
                        name.clone(),
                        author.clone(),
                        song_count.to_string(),
                        play_count.to_string(),
                    ]
                }
            };
            t.row(row);
        }
    }
    t.print(&mut std::io::stdout().lock())?;
    Ok(exit::OK)
}

pub async fn link(engine: Arc<Engine>, g: &GlobalArgs, a: LinkArgs) -> anyhow::Result<i32> {
    let provider = provider_or_default(&engine, &a.source.source)?;
    let targets = engine
        .resolve_songs(
            &a.input,
            &provider,
            a.source.kind.unwrap_or(SearchKind::Song),
        )
        .await
        .map_err(err)?;
    let mut code = exit::OK;
    for o in engine.fetch_songs(&targets).await {
        match o.result {
            Ok(item) => {
                let r = if a.cover {
                    if item.song.cover_url.is_empty() {
                        Err(Error::Unsupported("cover"))
                    } else {
                        Ok(item.song.cover_url.clone())
                    }
                } else {
                    engine.song_link(&item.song.song_ref()).await
                };
                match r {
                    Ok(l) if g.json => {
                        println!("{}", json!({ "id": item.song.display_id, "url": l }))
                    }
                    Ok(l) => println!("{l}"),
                    Err(e) => {
                        code = exit::PARTIAL;
                        eprintln!("✗ {}: {}", item.song.name, error_message(&e));
                    }
                }
            }
            Err(e) => {
                code = exit::PARTIAL;
                eprintln!("✗ {}: {}", o.target.display_id, error_message(&e));
            }
        }
    }
    Ok(code)
}

fn read_input(input: &str) -> anyhow::Result<(String, Option<PathBuf>)> {
    if input == "-" {
        let mut buf = Vec::new();
        std::io::stdin().read_to_end(&mut buf)?;
        Ok((storage::decode(&buf), None))
    } else {
        let p = PathBuf::from(input);
        let bytes = std::fs::read(&p).with_context(|| format!("cannot read {}", p.display()))?;
        Ok((storage::decode(&bytes), Some(p)))
    }
}

/// Converts LRC ↔ SRT text with the given settings.
pub fn convert_text(
    text: &str,
    from: OutputFormat,
    to: OutputFormat,
    s: &Settings,
) -> lyricbridge_core::Result<String> {
    srt::convert(
        text,
        from,
        to,
        &s.lyrics.lrc_timestamp_format,
        &s.lyrics.srt_timestamp_format,
        s.lyrics.dot,
    )
}

pub fn detect_format(text: &str, path: Option<&Path>) -> OutputFormat {
    match path
        .and_then(|p| p.extension())
        .map(|e| e.to_string_lossy().to_lowercase())
        .as_deref()
    {
        Some("srt") => OutputFormat::Srt,
        Some("lrc") => OutputFormat::Lrc,
        _ if text.contains("-->") => OutputFormat::Srt,
        _ => OutputFormat::Lrc,
    }
}

pub fn convert(engine: Arc<Engine>, a: ConvertArgs) -> anyhow::Result<i32> {
    engine.update_settings(|s| apply_render(s, &a.render));
    let s = engine.settings();
    validate_formats(&s)?;
    let (text, path) = read_input(&a.input)?;
    let from = detect_format(&text, path.as_deref());
    let to = a.to.unwrap_or(match from {
        OutputFormat::Lrc => OutputFormat::Srt,
        OutputFormat::Srt => OutputFormat::Lrc,
    });
    let out = convert_text(&text, from, to, &s).map_err(err)?;
    match a.output {
        Some(p) => {
            let text = s.output.line_ending.apply(&out);
            storage::write_atomic(&p, &storage::encode(&text, s.output.encoding))?;
        }
        None => {
            let mut o = std::io::stdout().lock();
            write!(o, "{out}")?;
            if !out.ends_with('\n') {
                writeln!(o)?;
            }
        }
    }
    Ok(exit::OK)
}

pub async fn local(engine: Arc<Engine>, g: &GlobalArgs, a: LocalArgs) -> anyhow::Result<i32> {
    engine.update_settings(|s| apply_render(s, &a.render));
    let settings = engine.settings();
    validate_formats(&settings)?;
    if !a.dir.is_dir() {
        bail!("{} is not a folder", a.dir.display());
    }
    let preferred = provider_or_default(&engine, &a.source)?;
    let (files, issues) = local::scan(&a.dir, a.recursive, &|| false);
    for i in &issues {
        eprintln!("! {i}");
    }
    if !g.quiet && !g.json {
        eprintln!("{} audio files", files.len());
    }
    let save = LocalSaveOptions {
        scan_root: a.dir.clone(),
        output_root: a.output_dir.clone().unwrap_or_else(|| a.dir.clone()),
        beside_audio: a.output_dir.is_none(),
        overwrite: a.overwrite,
    };
    let matcher = Matcher::default();
    let (mut saved, mut skipped, mut review, mut failed) = (0, 0, 0, 0);
    let mut rows = Vec::new();
    for path in files {
        let rel = path
            .strip_prefix(&a.dir)
            .unwrap_or(&path)
            .display()
            .to_string();
        if !a.overwrite && local::has_existing_lyrics(&path, &save, &settings).unwrap_or(false) {
            skipped += 1;
            if !g.quiet && !g.json {
                println!("– {rel}: {}", i18n::t("LocalScan.State.Skipped"));
            }
            rows.push(json!({ "file": rel, "state": "skipped" }));
            continue;
        }
        let file = local::read_audio_file(&path);
        let found = matcher
            .find(
                &engine,
                &file,
                &file.keyword(),
                &preferred,
                a.fallback,
                a.id_from_filename,
            )
            .await;
        let pick = found.automatic().cloned().or_else(|| {
            if a.accept_best {
                found.candidates.first().cloned()
            } else {
                None
            }
        });
        let Some(candidate) = pick else {
            review += 1;
            let best = found.candidates.first();
            if !g.json {
                println!(
                    "? {rel}: {}{}",
                    best.map(|c| format!(
                        "{} — {} [{} {}] score {}",
                        c.title, c.artist, c.provider, c.display_id, c.score
                    ))
                    .unwrap_or_else(|| i18n::t("LocalScan.State.NoMatch")),
                    if found.warnings.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", found.warnings.join("; "))
                    }
                );
            }
            rows.push(json!({ "file": rel, "state": "review", "candidates": found.candidates }));
            continue;
        };
        let label = format!(
            "{} — {} [{} {}]",
            candidate.title, candidate.artist, candidate.provider, candidate.display_id
        );
        if a.dry_run {
            if !g.json {
                println!("→ {rel}: {label}");
            }
            rows.push(json!({ "file": rel, "state": "match", "candidate": candidate }));
            continue;
        }
        let result: lyricbridge_core::Result<WriteResult> = async {
            let item = matcher.lyrics(&engine, &candidate).await?;
            if item.lyrics.is_pure_music() && settings.output.skip_pure_music {
                return Err(Error::PureMusicSkipped);
            }
            let docs = engine
                .render(&item.lyrics, &settings.render_options())
                .await?;
            local::write_lyrics(&path, &docs, &settings, &save)
        }
        .await;
        match result {
            Ok(WriteResult::Written(paths)) => {
                saved += 1;
                if !g.quiet && !g.json {
                    println!(
                        "✓ {rel}: {label} → {}",
                        paths
                            .iter()
                            .map(|p| p.display().to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                }
                rows.push(json!({ "file": rel, "state": "saved", "candidate": candidate, "paths": paths }));
            }
            Ok(WriteResult::Skipped) => {
                skipped += 1;
                rows.push(json!({ "file": rel, "state": "skipped" }));
            }
            Err(e) => {
                failed += 1;
                if !g.json {
                    eprintln!("✗ {rel}: {}", error_message(&e));
                }
                rows.push(json!({ "file": rel, "state": "failed", "error": error_message(&e) }));
            }
        }
    }
    if g.json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
    } else if !g.quiet {
        eprintln!("saved {saved}, skipped {skipped}, needs review {review}, failed {failed}");
    }
    Ok(if failed == 0 { exit::OK } else { exit::PARTIAL })
}

pub async fn login(engine: Arc<Engine>, g: &GlobalArgs, cmd: LoginCommand) -> anyhow::Result<i32> {
    match cmd {
        LoginCommand::Status { provider } => {
            let ids: Vec<ProviderId> = match provider {
                Some(p) => vec![provider_or_default(&engine, &Some(p))?],
                None => engine
                    .registry
                    .all()
                    .iter()
                    .filter(|p| matches!(p.descriptor().auth, AuthKind::Cookie { .. }))
                    .map(|p| p.id().clone())
                    .collect(),
            };
            let mut rows = Vec::new();
            for id in ids {
                let status = engine.check_login(&id).await;
                if g.json {
                    rows.push(json!({ "provider": id, "status": status }));
                } else {
                    println!("{}: {}", provider_name(&engine, &id), status_label(&status));
                }
            }
            if g.json {
                println!("{}", serde_json::to_string_pretty(&rows)?);
            }
            Ok(exit::OK)
        }
        LoginCommand::Set { provider, cookie } => {
            let id = provider_or_default(&engine, &Some(provider))?;
            let cookie = match cookie {
                Some(c) => c,
                None => {
                    if std::io::stdin().is_terminal() {
                        eprintln!("Paste the cookie and press Ctrl-D:");
                    }
                    let mut s = String::new();
                    std::io::stdin().read_to_string(&mut s)?;
                    s
                }
            };
            let cookie = lyricbridge_core::login::normalize_cookie(&cookie);
            engine.update_settings(|s| s.set_credential(&id, CRED_COOKIE, cookie));
            engine.save_settings()?;
            let status = engine.check_login(&id).await;
            println!("{}: {}", provider_name(&engine, &id), status_label(&status));
            Ok(if matches!(status, LoginStatus::Valid { .. }) {
                exit::OK
            } else {
                exit::PARTIAL
            })
        }
        LoginCommand::Clear { provider } => {
            let id = provider_or_default(&engine, &Some(provider))?;
            engine.update_settings(|s| s.set_credential(&id, CRED_COOKIE, ""));
            engine.save_settings()?;
            Ok(exit::OK)
        }
    }
}

pub fn providers(engine: Arc<Engine>, g: &GlobalArgs) -> anyhow::Result<i32> {
    if g.json {
        let rows: Vec<_> = engine
            .registry
            .descriptors()
            .map(|d| {
                json!({
                    "id": d.id, "name": d.name, "website": d.website,
                    "search": d.capabilities.search_kinds, "lookup": d.capabilities.lookup_kinds,
                    "song_link": d.capabilities.song_link, "verbatim": d.capabilities.verbatim,
                    "translation": d.capabilities.translation, "transliteration": d.capabilities.transliteration,
                    "auth": format!("{:?}", d.auth),
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(exit::OK);
    }
    let mut t = Table::new(vec![
        "ID",
        "Name",
        "Search",
        "Lookup",
        "Word timing",
        "Audio link",
        "Account",
    ]);
    let kinds = |k: &[SearchKind]| k.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(",");
    let yes = |b: bool| if b { "yes" } else { "-" }.to_owned();
    for d in engine.registry.descriptors() {
        t.row(vec![
            d.id.to_string(),
            provider_name(&engine, &d.id),
            kinds(d.capabilities.search_kinds),
            kinds(d.capabilities.lookup_kinds),
            yes(d.capabilities.verbatim),
            yes(d.capabilities.song_link),
            match d.auth {
                AuthKind::None => "-".into(),
                AuthKind::Cookie { .. } => "cookie".into(),
                AuthKind::DeviceId => "anonymous".into(),
                AuthKind::OAuth => "oauth".into(),
                AuthKind::ApiToken => "token".into(),
            },
        ]);
    }
    t.print(&mut std::io::stdout().lock())?;
    Ok(exit::OK)
}

fn toml_get<'a>(v: &'a toml::Value, key: &str) -> Option<&'a toml::Value> {
    key.split('.').try_fold(v, |cur, k| cur.get(k))
}

fn parse_toml_value(raw: &str, old: Option<&toml::Value>) -> toml::Value {
    match old {
        Some(toml::Value::Boolean(_)) => raw
            .parse()
            .map(toml::Value::Boolean)
            .unwrap_or_else(|_| toml::Value::String(raw.into())),
        Some(toml::Value::Integer(_)) => raw
            .parse()
            .map(toml::Value::Integer)
            .unwrap_or_else(|_| toml::Value::String(raw.into())),
        Some(toml::Value::Array(_)) => toml::Value::Array(
            raw.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| toml::Value::String(s.into()))
                .collect(),
        ),
        _ => toml::Value::String(raw.into()),
    }
}

pub fn config(engine: Arc<Engine>, cmd: ConfigCommand) -> anyhow::Result<i32> {
    match cmd {
        ConfigCommand::Path => println!("{}", engine.paths.config_file.display()),
        ConfigCommand::Show => print!("{}", toml::to_string_pretty(&engine.settings())?),
        ConfigCommand::Get { key } => {
            let v = toml::Value::try_from(engine.settings())?;
            let item = toml_get(&v, &key).ok_or_else(|| anyhow!("unknown setting `{key}`"))?;
            match item {
                toml::Value::String(s) => println!("{s}"),
                other => println!("{other}"),
            }
        }
        ConfigCommand::Set { key, value } => {
            let mut v = toml::Value::try_from(engine.settings())?;
            let (parent_key, leaf) = key
                .rsplit_once('.')
                .ok_or_else(|| anyhow!("use section.key, such as lyrics.layout"))?;
            let parent = parent_key
                .split('.')
                .try_fold(&mut v, |cur, k| cur.get_mut(k))
                .and_then(|p| p.as_table_mut())
                .ok_or_else(|| anyhow!("unknown section `{parent_key}`"))?;
            let new = parse_toml_value(&value, parent.get(leaf));
            if !parent.contains_key(leaf) {
                bail!("unknown setting `{key}`");
            }
            parent.insert(leaf.to_owned(), new);
            let s: Settings = v
                .try_into()
                .map_err(|e| anyhow!("invalid value for `{key}`: {e}"))?;
            engine.update_settings(|cur| *cur = s);
            engine.save_settings()?;
        }
        ConfigCommand::ImportLegacy { path } => {
            let path = path
                .or_else(|| {
                    settings::legacy_data_dir().map(|d| d.join(settings::LEGACY_CONFIG_FILE_NAME))
                })
                .ok_or_else(|| anyhow!("MusicLyricApp settings not found"))?;
            let s =
                settings::import_legacy_file(&path).with_context(|| path.display().to_string())?;
            engine.update_settings(|cur| *cur = s);
            engine.save_settings()?;
            println!("Imported {}", path.display());
        }
        ConfigCommand::Reset => {
            engine.update_settings(|cur| {
                let providers = std::mem::take(&mut cur.providers);
                *cur = Settings::default();
                cur.providers = providers;
            });
            engine.save_settings()?;
        }
    }
    Ok(exit::OK)
}

pub fn cache(engine: Arc<Engine>, g: &GlobalArgs, cmd: CacheCommand) -> anyhow::Result<i32> {
    let disk = engine.disk();
    match cmd {
        CacheCommand::Info => {
            let (n, bytes) = disk.usage();
            if g.json {
                println!(
                    "{}",
                    json!({ "path": disk.dir(), "files": n, "bytes": bytes })
                );
            } else {
                println!(
                    "{}\n{n} songs, {:.1} MB",
                    disk.dir().display(),
                    bytes as f64 / 1024.0 / 1024.0
                );
            }
        }
        CacheCommand::List { limit } => {
            let verbatim = engine.settings().lyrics.verbatim != VerbatimMode::Off;
            let items: Vec<SongItem> = disk
                .load_recent(verbatim, limit)
                .into_iter()
                .map(|e| SongItem {
                    index: e.index,
                    song: e.song,
                    lyrics: e.lyrics,
                    from_cache: true,
                })
                .collect();
            if g.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &items.iter().map(|i| &i.song).collect::<Vec<_>>()
                    )?
                );
            } else {
                let mut t = Table::new(vec!["Source", "ID", "Title", "Artist", "Lyrics"]);
                for i in items {
                    t.row(vec![
                        provider_name(&engine, &i.song.provider),
                        i.song.display_id.clone(),
                        i.song.name.clone(),
                        i.song.artists.join(", "),
                        if i.lyrics.is_empty() {
                            "-".into()
                        } else if i.lyrics.has_translation() {
                            "orig+trans".into()
                        } else {
                            "orig".into()
                        },
                    ]);
                }
                t.print(&mut std::io::stdout().lock())?;
            }
        }
        CacheCommand::Clear => {
            let n = disk.clear();
            engine.memory.clear();
            println!("{n}");
        }
    }
    Ok(exit::OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_both_ways() {
        let s = Settings::default();
        let srt = convert_text(
            "[00:01.000]a\n[00:02.000]b",
            OutputFormat::Lrc,
            OutputFormat::Srt,
            &s,
        )
        .unwrap();
        assert!(srt.starts_with(
            "1\n00:00:01,000 --> 00:00:02,000\na\n\n2\n00:00:02,000 --> 00:00:05,000\nb"
        ));
        assert_eq!(
            convert_text(&srt, OutputFormat::Srt, OutputFormat::Lrc, &s).unwrap(),
            "[00:01.000]a\n[00:02.000]b"
        );
        assert_eq!(
            detect_format("1\n00:00:01,000 --> x", None),
            OutputFormat::Srt
        );
    }

    #[test]
    fn config_values() {
        assert_eq!(
            parse_toml_value("true", Some(&toml::Value::Boolean(false))),
            toml::Value::Boolean(true)
        );
        assert_eq!(
            parse_toml_value("origin, trans", Some(&toml::Value::Array(vec![]))),
            toml::Value::Array(vec!["origin".into(), "trans".into()])
        );
    }
}
