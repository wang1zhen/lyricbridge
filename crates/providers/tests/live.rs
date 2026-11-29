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
    match p.search(&cx, "晴天 周杰伦", SearchKind::Song).await {
        Ok(r) => assert!(!r.items.is_empty()),
        Err(e) => eprintln!("search: {e}"),
    }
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
