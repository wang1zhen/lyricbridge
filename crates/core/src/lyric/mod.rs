//! The lyric engine: parsing, normalization of provider formats, layout, timestamps and SRT.

pub mod format;
pub mod lang;
pub mod line;
pub mod normalize;
pub mod pipeline;
pub mod srt;
pub mod timestamp;

pub use line::LyricLine;
pub use pipeline::{
    LyricQuirks, RenderOptions, Translator, convert_chinese, quirks_for, render, render_offline,
    split_lines, split_lrc, to_a2,
};
pub use timestamp::{DEFAULT_LRC_FORMAT, DEFAULT_SRT_FORMAT, Timestamp};
