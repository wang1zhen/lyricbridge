# LyricBridge

获取网易云音乐、QQ 音乐、酷狗音乐、酷我音乐、咪咕音乐、汽水音乐、LRCLIB、YouTube Music 的歌词，支持预览、编辑、翻译、格式转换和批量保存。图形界面基于 Rust + [GPUI](https://gpui.rs)，采用 Material Design 3；同时提供完整的命令行。

Fetch lyrics from NetEase Cloud Music, QQ Music, Kugou, Kuwo, Migu, Soda Music, LRCLIB and YouTube Music; preview, edit, translate, convert and save them in bulk. A Material Design 3 desktop app built with Rust and GPUI, plus a full command line.

LyricBridge 是 [163MusicLyrics](https://github.com/jitwxs/163MusicLyrics) 的 Rust 重写版。This is a Rust rewrite of 163MusicLyrics.

## 功能 Features

- **八个来源 / eight sources** — a pasted link picks its source, share short links are followed, and keyword search can run across every source at once:

  | 来源 Source | 搜索 Search | 按 ID / 链接 By id or link | 歌词 Lyrics | 账号 Account |
  |---|---|---|---|---|
  | 网易云音乐 NetEase | 单曲 / 专辑 / 歌单 | 单曲 / 专辑 / 歌单 | 逐行 + 译文 + 音译；逐字 YRC | Cookie（搜索需要） |
  | QQ 音乐 | 单曲 / 专辑 / 歌单 | 单曲 / 专辑 / 歌单 | 逐行 + 译文 + 音译；逐字 QRC | Cookie（搜索需要） |
  | 酷狗音乐 Kugou | 单曲 / 专辑 / 歌单 | 单曲 / 专辑 / 歌单 | 逐字 KRC + 译文 + 罗马音 | — |
  | 酷我音乐 Kuwo | 单曲 | 单曲 / 专辑 / 歌单 | 逐行 | — |
  | 咪咕音乐 Migu | 单曲 | 单曲 | 逐行 + 译文；逐字 MRC | — |
  | 汽水音乐 Soda | 单曲 | 单曲 / 专辑 / 歌单 | 逐字 KRC + 译文 | — |
  | LRCLIB | 单曲 | 单曲 | 逐行 LRC 或纯文本 | — |
  | YouTube Music | 单曲 | 单曲 | 纯文本 | — |
- **歌词处理 / lyric engine**: original, translation, transliteration, pinyin, machine-translated Chinese / English (Baidu, Caiyun); stagger, isolated or merged layouts; word-by-word lyrics (standard and A2 enhanced LRC); Simplified / Traditional conversion; custom LRC and SRT timestamp formats; translation alignment with tolerance.
- **保存 / saving**: file name templates (`${name} - ${singer}`, `$fillLength(...)`), UTF-8 / UTF-8 BOM / UTF-16 / UTF-32, LF / CRLF, conflict handling, cover and audio downloads.
- **下载管理 / download manager**: every song searched, restored from the cache at startup (including the cache of the original app), filtering and bulk saving.
- **本地搜索 / local music**: scan MP3 / FLAC / M4A / OGG / WAV, match songs by tags with confidence scoring, review candidates, save `.lrc` / `.srt` beside the files.
- **格式转换 / conversion**: LRC ↔ SRT, live.
- **界面 / interface**: Material You dynamic color from a seed color, light / dark / system theme, Simplified Chinese / Traditional Chinese / English, keyboard shortcuts, cookie sign-in checks, HTTP proxy.
- **命令行 / command line**: everything above without a window, with JSON output for scripts.
- **可扩展 / extensible**: providers implement one trait; YouTube Music, Apple Music and Spotify skeletons are included — see [docs/adding-a-provider.md](docs/adding-a-provider.md).

## 使用 Usage

### 图形界面 GUI

```sh
lyricbridge          # 不带参数启动图形界面 / no arguments opens the window
```

### 命令行 Command line

Windows 上请用 `lyricbridge-cli`：安装程序会把它放进 PATH。`lyricbridge.exe` 是图形界面程序，在终端里运行时输出会出现在提示符之后。On Windows use `lyricbridge-cli` (the installer adds it to PATH); `lyricbridge.exe` is a GUI program, so shells do not wait for it.

```sh
# 打印歌词 / print lyrics
lyricbridge get "https://music.163.com/#/song?id=186016" --stdout

# 原文+译文合并，保存到目录 / original + translation merged, saved to a folder
lyricbridge get 0039MnYb0qxYhV -s qq --types origin,trans --layout merge --separator " / " -o ~/Lyrics

# 整张专辑，逐字 A2 格式 / a whole album as word-timed A2 LRC
lyricbridge get "https://music.163.com/#/album?id=18905" --verbatim a2

# 关键字搜索（所有平台）/ keyword search on every source
lyricbridge search 晴天 周杰伦 -s all
lyricbridge search 八部众曲 -s soda --ids-only | head -1 | xargs lyricbridge get -s soda --stdout

# LRC → SRT
lyricbridge convert song.lrc --to srt -o song.srt

# 本地音乐：先预览，再保存 / local music: dry run first, then save
lyricbridge local ~/Music -r --fallback --dry-run
lyricbridge local ~/Music -r --fallback

# Cookie
lyricbridge login set netease "MUSIC_U=..."
lyricbridge login status

# 设置 / settings
lyricbridge config set lyrics.layout merge
lyricbridge config set lyrics.kinds origin,trans,pinyin
lyricbridge providers
```

`lyricbridge --help` and `lyricbridge <command> --help` list every option. Add `--json` for machine-readable output. Exit codes: 0 success, 1 partial failure, 2 invalid input, 3 sign-in needed, 4 network error.

Cookies can also come from `LYRICBRIDGE_COOKIE_NETEASE` / `LYRICBRIDGE_COOKIE_QQ`.

### 数据位置 Data

Settings live in `config.toml` in the platform config folder (`~/.config/lyricbridge`, `%APPDATA%\lyricbridge`, `~/Library/Application Support/lyricbridge`), or in `$LYRICBRIDGE_DATA_DIR` for a portable setup. `lyricbridge config path` prints the exact path.

## 构建 Building

Requires Rust 1.88+.

```sh
cargo build --release                                  # GUI + command line
cargo build --release -p lyricbridge --no-default-features   # command line only, no GPUI
cargo test --workspace                                 # unit and golden tests
cargo test -p lyricbridge-providers -- --ignored       # live tests against the services
```

On Linux the GUI needs the usual GPUI dependencies (Vulkan, Wayland / X11, xkbcommon, fontconfig).

Development aid: `cargo run -p lyricbridge-gui --example screenshots --features screenshots -- out light` renders every page off-screen into PNG files.

### Workspace

| crate | role |
|---|---|
| `lyricbridge-core` | lyric engine, provider trait, settings, caches, saving, local music, translation, i18n |
| `lyricbridge-providers` | NetEase (weapi), QQ Music (QRC triple DES), Kugou (KRC), Kuwo, Migu (MRC XXTEA), Soda Music, LRCLIB, YouTube Music (InnerTube); Spotify / Apple Music skeletons |
| `lyricbridge-cli` | command line; also the console binary `lyricbridge-cli` (shipped on Windows) |
| `lyricbridge-gui` | GPUI application with a Material Design 3 component library |
| `lyricbridge` | the binary: GUI without arguments, command line with a command |

## 许可 License

Apache-2.0. See [NOTICE](NOTICE) for attributions.
