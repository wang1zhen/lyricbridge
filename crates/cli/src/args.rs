//! Command line arguments.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use lyricbridge_core::model::*;

fn parse<T: std::str::FromStr<Err = String>>(s: &str) -> Result<T, String> {
    s.parse()
}

#[derive(Debug, Parser)]
#[command(
    name = "lyricbridge",
    version,
    about = "Fetch lyrics from NetEase Cloud Music, QQ Music and Soda Music — 获取网易云、QQ 音乐、汽水音乐的歌词",
    long_about = None,
    after_help = "Run without a command to open the graphical interface (when built with the `gui` feature).\n\
                  Examples:\n  \
                  lyricbridge get https://music.163.com/#/song?id=186016 --stdout\n  \
                  lyricbridge search 晴天 -s all\n  \
                  lyricbridge get 0039MnYb0qxYhV -s qq --types origin,trans --layout merge -o ~/Lyrics\n  \
                  lyricbridge convert song.lrc --to srt -o song.srt\n  \
                  lyricbridge local ~/Music -r --dry-run"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,

    #[command(flatten)]
    pub global: GlobalArgs,
}

#[derive(Debug, Args, Clone, Default)]
pub struct GlobalArgs {
    /// Data directory (config, cache, logs). Defaults to $LYRICBRIDGE_DATA_DIR or the platform config folder.
    #[arg(long, global = true, value_name = "DIR")]
    pub data_dir: Option<PathBuf>,

    /// HTTP proxy for this run, such as http://127.0.0.1:7890 (`direct` disables the system proxy).
    #[arg(long, global = true, value_name = "URL")]
    pub proxy: Option<String>,

    /// Message language: zh-CN, zh-TW or en-US.
    #[arg(long, global = true, value_name = "LANG")]
    pub lang: Option<String>,

    /// Machine-readable JSON output.
    #[arg(long, global = true)]
    pub json: bool,

    /// More logging (-v info, -vv debug).
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    pub verbose: u8,

    /// Only print errors.
    #[arg(short, long, global = true)]
    pub quiet: bool,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Fetch lyrics by id or link and save (or print) them.
    #[command(visible_alias = "g")]
    Get(GetArgs),
    /// Keyword search.
    #[command(visible_alias = "s")]
    Search(SearchArgs),
    /// Print the direct audio link (or the cover URL) of a song.
    Link(LinkArgs),
    /// Convert between LRC and SRT.
    Convert(ConvertArgs),
    /// Scan local music, match it online by tags and save lyrics beside the files.
    Local(LocalArgs),
    /// Cookie sign-in: check or set.
    #[command(subcommand)]
    Login(LoginCommand),
    /// List the music providers and what they support.
    Providers,
    /// Show or change settings.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Manage the song cache.
    #[command(subcommand)]
    Cache(CacheCommand),
    /// Open the graphical interface.
    Gui,
}

#[derive(Debug, Args, Clone, Default)]
pub struct SourceArgs {
    /// Provider id (netease, qq, soda…). Links pick their provider automatically.
    #[arg(short, long, value_name = "PROVIDER")]
    pub source: Option<String>,

    /// What the ids are: song, album or playlist. Links pick their kind automatically.
    #[arg(short = 't', long = "type", value_name = "KIND", value_parser = parse::<SearchKind>)]
    pub kind: Option<SearchKind>,
}

/// Overrides of the lyric / output settings for one run.
#[derive(Debug, Args, Clone, Default)]
pub struct RenderArgs {
    /// Output format: lrc or srt.
    #[arg(long, value_parser = parse::<OutputFormat>)]
    pub format: Option<OutputFormat>,

    /// Lyric kinds in order, comma separated: origin, trans, translit, pinyin, zh, en.
    #[arg(long, value_delimiter = ',', value_parser = parse::<LyricKind>)]
    pub types: Option<Vec<LyricKind>>,

    /// How several kinds are combined: stagger, isolated or merge.
    #[arg(long, value_parser = parse::<LyricLayout>)]
    pub layout: Option<LyricLayout>,

    /// Separator for --layout merge.
    #[arg(long, value_name = "TEXT")]
    pub separator: Option<String>,

    /// With --layout isolated, one file per lyric kind.
    #[arg(long)]
    pub separate_files: bool,

    /// Word-by-word lyrics: off, standard or a2.
    #[arg(long, value_parser = parse::<VerbatimMode>)]
    pub verbatim: Option<VerbatimMode>,

    /// Chinese conversion: keep, simplified or traditional.
    #[arg(long, value_parser = parse::<ChineseConvert>)]
    pub chinese: Option<ChineseConvert>,

    /// LRC timestamp format, such as [mm:ss.SS].
    #[arg(long, value_name = "FORMAT")]
    pub lrc_timestamp: Option<String>,

    /// SRT timestamp format, such as HH:mm:ss,SSS.
    #[arg(long, value_name = "FORMAT")]
    pub srt_timestamp: Option<String>,

    /// Keep blank lines of the original lyric.
    #[arg(long)]
    pub keep_empty: bool,

    /// Missing translation: ignore, empty_line or fill_origin.
    #[arg(long, value_parser = parse::<TransLostRule>)]
    pub missing_translation: Option<TransLostRule>,

    /// File encoding: utf8, utf8_bom, utf32 or utf16.
    #[arg(long, value_parser = parse::<OutputEncoding>)]
    pub encoding: Option<OutputEncoding>,

    /// Line ending: native, lf or crlf.
    #[arg(long, value_parser = parse::<LineEnding>)]
    pub line_ending: Option<LineEnding>,
}

#[derive(Debug, Args)]
pub struct GetArgs {
    /// Song / album / playlist ids or links (also comma separated), or a folder whose file names are ids.
    #[arg(required = true, value_name = "ID|URL")]
    pub inputs: Vec<String>,

    #[command(flatten)]
    pub source: SourceArgs,

    #[command(flatten)]
    pub render: RenderArgs,

    /// Output folder (defaults to the configured folder, then the current folder).
    #[arg(short, long, value_name = "DIR", conflicts_with = "stdout")]
    pub output: Option<PathBuf>,

    /// Print the lyrics instead of saving files.
    #[arg(long)]
    pub stdout: bool,

    /// File name template: ${index} ${id} ${name} ${singer} ${album} $fillLength(text,pad,len).
    #[arg(long, value_name = "TEMPLATE")]
    pub name: Option<String>,

    /// Also download the cover.
    #[arg(long)]
    pub cover: bool,

    /// Also download the audio (where the provider offers a link).
    #[arg(long)]
    pub audio: bool,

    /// Overwrite existing files.
    #[arg(long, conflicts_with = "append_number")]
    pub overwrite: bool,

    /// Keep existing files and append a number to new ones.
    #[arg(long)]
    pub append_number: bool,

    /// Save instrumental tracks too.
    #[arg(long)]
    pub include_pure_music: bool,
}

#[derive(Debug, Args)]
pub struct SearchArgs {
    /// Keyword.
    #[arg(required = true, num_args = 1.., value_name = "KEYWORD")]
    pub keyword: Vec<String>,

    /// Provider id, or `all` for every provider.
    #[arg(short, long, value_name = "PROVIDER")]
    pub source: Option<String>,

    /// song, album or playlist.
    #[arg(short = 't', long = "type", value_name = "KIND", value_parser = parse::<SearchKind>)]
    pub kind: Option<SearchKind>,

    /// Maximum rows per provider.
    #[arg(short = 'n', long, default_value_t = 20)]
    pub limit: usize,

    /// Only print ids, one per line (for piping into `get`).
    #[arg(long)]
    pub ids_only: bool,
}

#[derive(Debug, Args)]
pub struct LinkArgs {
    #[arg(value_name = "ID|URL")]
    pub input: String,

    #[command(flatten)]
    pub source: SourceArgs,

    /// Print the cover URL instead of the audio link.
    #[arg(long)]
    pub cover: bool,
}

#[derive(Debug, Args)]
pub struct ConvertArgs {
    /// Input file, or `-` for standard input.
    #[arg(default_value = "-", value_name = "FILE")]
    pub input: String,

    /// Target format; by default the opposite of the input.
    #[arg(long, value_parser = parse::<OutputFormat>)]
    pub to: Option<OutputFormat>,

    /// Output file (standard output by default).
    #[arg(short, long, value_name = "FILE")]
    pub output: Option<PathBuf>,

    #[command(flatten)]
    pub render: RenderArgs,
}

#[derive(Debug, Args)]
pub struct LocalArgs {
    /// Music folder.
    #[arg(value_name = "DIR")]
    pub dir: PathBuf,

    /// Include subfolders.
    #[arg(short, long)]
    pub recursive: bool,

    /// Preferred provider.
    #[arg(short, long, value_name = "PROVIDER")]
    pub source: Option<String>,

    /// Try the other providers when the preferred one has no reliable match.
    #[arg(long)]
    pub fallback: bool,

    /// File names are song ids.
    #[arg(long)]
    pub id_from_filename: bool,

    /// Write into this folder (mirroring the music folder tree) instead of beside the audio.
    #[arg(long, value_name = "DIR")]
    pub output_dir: Option<PathBuf>,

    /// Replace existing lyric files.
    #[arg(long)]
    pub overwrite: bool,

    /// Also save the best candidate when the match is not certain.
    #[arg(long)]
    pub accept_best: bool,

    /// Only show what would be done.
    #[arg(long)]
    pub dry_run: bool,

    #[command(flatten)]
    pub render: RenderArgs,
}

#[derive(Debug, Subcommand)]
pub enum LoginCommand {
    /// Check the configured cookies.
    Status {
        /// Provider id (all providers with an account by default).
        provider: Option<String>,
    },
    /// Store a cookie copied from the provider's website.
    Set {
        provider: String,
        /// The cookie; read from standard input when omitted.
        cookie: Option<String>,
    },
    /// Remove a stored cookie.
    Clear { provider: String },
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Print the config file path.
    Path,
    /// Print every setting.
    Show,
    /// Print one setting, such as `lyrics.layout`.
    Get { key: String },
    /// Change one setting, such as `lyrics.layout merge` or `lyrics.kinds origin,trans`.
    Set { key: String, value: String },
    /// Import the settings of the original MusicLyricApp.
    ImportLegacy {
        /// Path of MusicLyricAppSetting.json (detected by default).
        path: Option<PathBuf>,
    },
    /// Restore the default settings (credentials are kept).
    Reset,
}

#[derive(Debug, Subcommand)]
pub enum CacheCommand {
    /// Print the cache folder and its size.
    Info,
    /// List cached songs, newest first.
    List {
        #[arg(short = 'n', long, default_value_t = 50)]
        limit: usize,
    },
    /// Delete every cached song.
    Clear,
}
