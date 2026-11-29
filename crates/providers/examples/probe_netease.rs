//! Prints the word-timed lyrics NetEase returns for a song id (debugging aid).
use lyricbridge_core::provider::{Credentials, MusicProvider, RequestCx};
use lyricbridge_providers::netease::NetEase;

#[tokio::main]
async fn main() {
    let http = lyricbridge_core::http::build_client(&Default::default()).unwrap();
    let cx = RequestCx::new(http, Credentials::new());
    let p = NetEase::new();
    let id = std::env::args().nth(1).unwrap_or("186016".into());
    let song = p
        .songs(&cx, std::slice::from_ref(&id))
        .await
        .unwrap()
        .remove(0)
        .1
        .unwrap();
    let raw = p.lyrics(&cx, &song, true).await.unwrap();
    println!(
        "{:?}",
        raw.original
            .map(|t| t.text.chars().take(300).collect::<String>())
    );
}
