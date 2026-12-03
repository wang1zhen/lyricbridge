//! Live tests against the real services. Run with `cargo test -p lyricbridge-providers -- --ignored`.

use lyricbridge_core::lyric::normalize::normalize;
use lyricbridge_core::model::{LyricFormat, SearchKind};
use lyricbridge_core::provider::{Credentials, MusicProvider, ProviderId, RequestCx};
use lyricbridge_providers::{netease::NetEase, qq::QqMusic, soda::Soda};

fn cx(creds: Credentials) -> RequestCx {
    let http = lyricbridge_core::http::build_client(&Default::default()).unwrap();
    RequestCx::new(http, creds)
}

async fn assert_song(p: &dyn MusicProvider, cx: &RequestCx, id: &str, verbatim: bool) -> String {
    let songs = p.songs(cx, &[id.to_owned()]).await.unwrap();
    let song = songs
        .into_iter()
        .next()
        .unwrap()
        .1
        .unwrap_or_else(|e| panic!("{id}: {e}"));
    assert!(!song.name.trim().is_empty());
    let raw = p.lyrics(cx, &song, verbatim).await.unwrap();
    let lyrics = normalize(p.id().clone(), &raw, song.duration_ms, verbatim);
    assert!(!lyrics.is_empty(), "empty lyrics for {id}");
    eprintln!(
        "{} {} — {:?}\n{}",
        p.id(),
        song.name,
        song.artists,
        lyrics
            .original
            .lines()
            .take(5)
            .collect::<Vec<_>>()
            .join("\n")
    );
    lyrics.original
}

#[tokio::test]
#[ignore]
async fn netease_song_and_lyrics() {
    let p = NetEase::new();
    let cx = cx(Credentials::new());
    assert_song(&p, &cx, "186016", false).await;
    // No YRC for this old song: falls back to line-timed lyrics.
    assert_song(&p, &cx, "186016", true).await;
    let verbatim = assert_song(&p, &cx, "1974443814", true).await;
    assert!(
        verbatim.lines().any(|l| l.matches('[').count() > 2),
        "word-timed lyrics"
    );
}

#[tokio::test]
#[ignore]
async fn netease_search_album_playlist() {
    let p = NetEase::new();
    let cx = cx(Credentials::new());
    // Anonymous search (the PC endpoint) must work for every kind.
    for kind in [SearchKind::Song, SearchKind::Album, SearchKind::Playlist] {
        let r = p.search(&cx, "后来 刘若英", kind).await.unwrap();
        assert!(!r.items.is_empty(), "{kind:?}");
    }
    // Signed out, v3 song detail answers 404 for this one; the legacy endpoint fills in.
    assert_song(&p, &cx, "657666", false).await;
    let album = p.album(&cx, "18905").await.unwrap();
    assert!(!album.songs.is_empty());
}

#[tokio::test]
#[ignore]
async fn qq_song_and_qrc_lyrics() {
    let p = QqMusic::new();
    let cx = cx(Credentials::new());
    let lrc = assert_song(&p, &cx, "001RaE0n4RrGX9", false).await;
    assert!(lrc.contains("[0"), "line timestamps: {lrc}");
    let verbatim = assert_song(&p, &cx, "001RaE0n4RrGX9", true).await;
    assert!(
        verbatim.lines().any(|l| l.matches('[').count() > 2),
        "word timestamps"
    );
    let _ = LyricFormat::Qrc;
}

#[tokio::test]
#[ignore]
async fn qq_search_without_cookie() {
    let p = QqMusic::new();
    let cx = cx(Credentials::new());
    let l = search_and_fetch(&p, &cx, "晴天 周杰伦", false).await;
    assert!(l.original.contains("故事的小黄花"));
    for kind in [SearchKind::Album, SearchKind::Playlist] {
        let r = p.search(&cx, "叶惠美 周杰伦", kind).await.unwrap();
        assert!(!r.items.is_empty(), "{kind:?}");
        assert!(
            r.items.iter().all(|i| !i.title().contains('<')),
            "highlight tags removed"
        );
    }
}

#[tokio::test]
#[ignore]
async fn soda_end_to_end() {
    let p = Soda::new();
    let mut creds = Credentials::new();
    p.init_credentials(&mut creds);
    let cx = cx(creds);
    assert_song(&p, &cx, "7293547695373273090", false).await;
    let album = p.album(&cx, "7144550895936604162").await.unwrap();
    assert_eq!(album.songs.len(), 9);
    match p.search(&cx, "八部众曲", SearchKind::Song).await {
        Ok(r) => assert!(!r.items.is_empty()),
        Err(e) => eprintln!("search: {e}"),
    }
    let _ = ProviderId::SODA;
}

/// Searches, opens the first result and fetches its lyrics; returns the normalized original lyric.
async fn search_and_fetch(
    p: &dyn MusicProvider,
    cx: &RequestCx,
    keyword: &str,
    verbatim: bool,
) -> lyricbridge_core::model::Lyrics {
    let r = p
        .search(cx, keyword, SearchKind::Song)
        .await
        .unwrap_or_else(|e| panic!("{} search: {e}", p.id()));
    assert!(
        !r.items.is_empty(),
        "{} found nothing for {keyword}",
        p.id()
    );
    let id = r.items[0].display_id().to_owned();
    let song = p
        .songs(cx, std::slice::from_ref(&id))
        .await
        .unwrap()
        .remove(0)
        .1
        .unwrap_or_else(|e| panic!("{id}: {e}"));
    let raw = p.lyrics(cx, &song, verbatim).await.unwrap();
    let lyrics = normalize(p.id().clone(), &raw, song.duration_ms, verbatim);
    eprintln!(
        "{} {} — {:?} ({} ms)\n{}\n-- translation: {} lines, transliteration: {} lines",
        p.id(),
        song.name,
        song.artists,
        song.duration_ms,
        lyrics
            .original
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(4)
            .collect::<Vec<_>>()
            .join("\n"),
        lyrics.translation.lines().count(),
        lyrics.transliteration.lines().count()
    );
    assert!(
        !lyrics.original.trim().is_empty(),
        "{} returned no lyrics",
        p.id()
    );
    lyrics
}

#[tokio::test]
#[ignore]
async fn kugou_end_to_end() {
    let p = lyricbridge_providers::kugou::Kugou::new();
    let cx = cx(Credentials::new());
    let l = search_and_fetch(&p, &cx, "晴天 周杰伦", false).await;
    assert!(l.original.contains("[00:"), "line timestamps");
    let v = search_and_fetch(&p, &cx, "晴天 周杰伦", true).await;
    assert!(
        v.original.lines().any(|l| l.matches('[').count() > 2),
        "word timestamps"
    );
    let en = search_and_fetch(&p, &cx, "Yellow Coldplay", false).await;
    assert!(
        en.translation.lines().count() > 3,
        "Kugou ships a translation for this song"
    );
    let album = p.album(&cx, "966846").await.unwrap();
    assert!(album.songs.len() >= 10);
}

#[tokio::test]
#[ignore]
async fn lrclib_end_to_end() {
    let p = lyricbridge_providers::lrclib::Lrclib::new();
    let cx = cx(Credentials::new());
    let l = search_and_fetch(&p, &cx, "Coldplay Yellow", false).await;
    assert!(l.original.contains("Look at the stars"));
}

#[tokio::test]
#[ignore]
async fn kuwo_end_to_end() {
    let p = lyricbridge_providers::kuwo::Kuwo::new();
    let cx = cx(Credentials::new());
    search_and_fetch(&p, &cx, "孤勇者 陈奕迅", false).await;
    let album = p.album(&cx, "72095").await.unwrap();
    assert_eq!(album.name, "Crush");
    let pl = p.playlist(&cx, "2867496601").await.unwrap();
    assert!(!pl.songs.is_empty());
}

#[tokio::test]
#[ignore]
async fn migu_end_to_end() {
    let p = lyricbridge_providers::migu::Migu::new();
    let cx = cx(Credentials::new());
    let l = search_and_fetch(&p, &cx, "晴天 周杰伦", false).await;
    assert!(l.original.contains("故事的小黄花"));
    let v = search_and_fetch(&p, &cx, "晴天 周杰伦", true).await;
    assert!(
        v.original.lines().any(|l| l.matches('[').count() > 2),
        "MRC word timestamps"
    );
}

#[tokio::test]
#[ignore]
async fn youtube_music_end_to_end() {
    let p = lyricbridge_providers::youtube_music::YouTubeMusic::new();
    let cx = cx(Credentials::new());
    let l = search_and_fetch(&p, &cx, "Coldplay Yellow", false).await;
    assert!(l.original.contains("Look at the stars"));
    let direct = p
        .songs(&cx, &["yKNxeF4KMsY".to_owned()])
        .await
        .unwrap()
        .remove(0)
        .1
        .unwrap();
    assert!(!direct.name.is_empty());
}
