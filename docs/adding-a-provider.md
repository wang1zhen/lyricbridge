# Adding a music provider

LyricBridge talks to music services only through the `MusicProvider` trait
(`crates/core/src/provider/mod.rs`). The GUI, the CLI, the cache and the lyric engine never name a
service: they read the provider's `ProviderDescriptor` and `Capabilities`. Adding YouTube Music, Apple
Music, Spotify or anything else therefore means writing one module.

Real examples of every shape live in `crates/providers/src/`: full catalogs (`netease`, `qq`, `kugou`),
lyrics-only databases (`lrclib`), services without a details endpoint that remember what search returned
(`kuwo`, `migu`, `youtube_music` with `memo::Memo`), and encrypted formats (`qq/qrc.rs`, `kugou.rs`,
`migu.rs`).

Skeletons for Spotify and Apple Music live in `crates/providers/src/future/` (enabled with
the `experimental-providers` feature). Each one already declares its descriptor and documents the API it
is meant to use.

## 1. Describe the provider

```rust
ProviderDescriptor {
    id: ProviderId::from_static("spotify"),       // stable: used in config, cache file names, `-s` on the CLI
    name_key: "Provider.Spotify",                 // localization key (assets/locales/extra.json)
    name: "Spotify",                              // fallback name
    website: Some("https://open.spotify.com/"),   // "open website" button for signing in
    song_page_template: "https://open.spotify.com/track/{id}",
    link: LinkSpec {
        host: "open.spotify.com",                 // a pasted link containing this picks the provider
        keywords: &[(SearchKind::Song, "track/"), (SearchKind::Album, "album/"), (SearchKind::Playlist, "playlist/")],
        id_rule: IdRule::Alphanumeric,            // which bare ids are accepted without a link
    },
    capabilities: Capabilities {
        search_kinds: &[SearchKind::Song],        // keyword search
        lookup_kinds: &[SearchKind::Song, SearchKind::Album, SearchKind::Playlist],
        song_link: false,
        verbatim: true,                           // word-timed lyrics
        translation: false,
        transliteration: false,
        isrc: true,
    },
    auth: AuthKind::OAuth,                        // None | Cookie { required_keys } | DeviceId | OAuth | ApiToken
}
```

The GUI disables search kinds the provider lacks, hides the sign-in chip for providers without an account
and shows a cookie field (with an offline check of `required_keys`) for `AuthKind::Cookie`.

## 2. Implement the trait

Only four methods are required:

| method | returns |
|---|---|
| `descriptor()` | the descriptor above |
| `search(cx, keyword, kind)` | `SearchResults` with `SearchItem::Song / Album / Playlist` rows |
| `songs(cx, display_ids)` | `Song` metadata per requested id (keep the order; failures carry their error) |
| `lyrics(cx, song, verbatim)` | `RawLyrics` — original / translation / transliteration as `LyricText` |

Optional methods default to "unsupported": `album`, `playlist`, `song_link`, `check_login`,
`rewrite_share_link` (alternative share URLs), `short_link` (URLs that must be followed to find the id) and
`init_credentials` (create an anonymous device id or similar on first start).

`RequestCx` gives you the shared `reqwest::Client` (already configured with the user's proxy and timeout)
and the provider's credentials, a free-form `key → value` map stored in `config.toml` under
`[providers.<id>.credentials]` — no new settings fields are needed.

## 3. Return lyrics in any supported format

Providers do not convert lyrics themselves; they tag the text with its format and the engine normalizes it:

| `LyricFormat` | shape |
|---|---|
| `Lrc` | line-timed LRC, optionally with inline word timestamps |
| `NeteaseYrc` | `[start,dur](t,d,0)word…` |
| `Qrc` | `[start,dur]word(t,d)…` (QQ Music, decrypted) |
| `Krc` | `[start,dur]<offset,dur,0>word…` (offsets relative to the line) |
| `Ttml` | `<p begin end>` with optional `<span begin end>` syllables (Apple Music) |
| `Plain` | untimed text |

A new format only needs a converter in `crates/core/src/lyric/normalize.rs`.

## 4. Register it

Add a cargo feature and a line to `default_registry()` in `crates/providers/src/lib.rs`:

```rust
#[cfg(feature = "spotify")]
r.register(spotify::Spotify::new());
```

That is all: the provider appears in the segmented control of the GUI, in `lyricbridge providers`, accepts
`-s spotify` on the command line, takes part in aggregated search and in local-music matching.

## 5. Test it

* Unit-test parsing with recorded responses (see `crates/providers/tests/fixtures` style tests in
  `soda/mod.rs`).
* Add `#[ignore]` live tests to `crates/providers/tests/live.rs`; run them with
  `cargo test -p lyricbridge-providers -- --ignored`.
