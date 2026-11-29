//! LyricBridge core library, shared by the command line and the GUI.
//!
//! * [`lyric`] — the lyric engine (LRC / SRT, layouts, word timing, translation alignment);
//! * [`provider`] — the [`MusicProvider`](provider::MusicProvider) abstraction and registry;
//! * [`engine`] — searching, fetching, caching, rendering and saving on top of the providers;
//! * [`settings`], [`storage`], [`cache`], [`local`], [`translate`], [`i18n`].

pub mod cache;
pub mod engine;
pub mod error;
pub mod http;
pub mod i18n;
pub mod local;
pub mod login;
pub mod lyric;
pub mod model;
pub mod provider;
pub mod settings;
pub mod storage;
pub mod translate;
pub mod update;

pub use engine::{Engine, SongItem, SongTarget};
pub use error::{Error, Result};
