//! Helpers around gpui-component widgets: selects, inputs, the LRC highlighter and folder pickers.

use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::LazyLock;

use gpui::{
    App, AppContext, Context, Entity, HighlightStyle, Hsla, PathPromptOptions, SharedString, Window,
};
use gpui_component::IndexPath;
use gpui_component::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, InputState, Rope,
};
use gpui_component::select::SelectState;
use regex::Regex;

pub type Choice = SelectState<Vec<SharedString>>;

/// A select over fixed labels.
pub fn choice<V: 'static>(
    labels: Vec<SharedString>,
    selected: usize,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Entity<Choice> {
    cx.new(|cx| SelectState::new(labels, Some(IndexPath::new(selected)), window, cx))
}

/// Index of the selected label.
pub fn choice_index(state: &Entity<Choice>, labels: &[SharedString], cx: &App) -> Option<usize> {
    state
        .read(cx)
        .selected_value()
        .and_then(|v| labels.iter().position(|l| l == v))
}

pub fn text_input<V: 'static>(
    placeholder: impl Into<SharedString>,
    value: &str,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Entity<InputState> {
    let placeholder = placeholder.into();
    let value = value.to_owned();
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    })
}

pub fn secret_input<V: 'static>(
    placeholder: impl Into<SharedString>,
    value: &str,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Entity<InputState> {
    let placeholder = placeholder.into();
    let value = value.to_owned();
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .masked(true)
            .default_value(value)
    })
}

/// Code-editor state for lyrics with LRC highlighting.
pub fn lyric_editor<V: 'static>(
    muted: Hsla,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Entity<EditorState> {
    cx.new(|cx| {
        let mut s = EditorState::new(window, cx)
            .language("lrc")
            .line_number(true)
            .soft_wrap(false);
        s.set_highlighter_factory(lrc_highlighter_factory(muted), cx);
        s
    })
}

static LRC_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[\d+:\d+(?:[.:]\d+)?\]|<\d+:\d+(?:[.:]\d+)?>|\[[a-zA-Z]+:[^\]\n]*\]|\d+:\d+:\d+[,.]\d+ --> \d+:\d+:\d+[,.]\d+").unwrap()
});

/// Draws timestamps and tags of LRC / SRT text in a quieter color.
struct LrcHighlighter {
    text: String,
    color: Hsla,
}

impl InputHighlighter for LrcHighlighter {
    fn language(&self) -> SharedString {
        "lrc".into()
    }

    fn update(
        &mut self,
        _edit: Option<InputEdit>,
        text: &Rope,
        _folding: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        self.text = text.to_string();
    }

    fn styles(
        &self,
        range: &Range<usize>,
        _resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut out = Vec::new();
        let start = range.start.min(self.text.len());
        let end = range.end.min(self.text.len());
        if start >= end {
            return vec![(range.clone(), HighlightStyle::default())];
        }
        let mut cursor = start;
        // Find matches that overlap the range by scanning from the start of the first line in range.
        let line_start = self.text[..start].rfind('\n').map_or(0, |i| i + 1);
        for m in LRC_TAG_RE.find_iter(&self.text[line_start..]) {
            let (ms, me) = (m.start() + line_start, m.end() + line_start);
            if me <= start {
                continue;
            }
            if ms >= end {
                break;
            }
            let ms = ms.max(start);
            let me = me.min(end);
            if ms > cursor {
                out.push((cursor..ms, HighlightStyle::default()));
            }
            out.push((
                ms..me,
                HighlightStyle {
                    color: Some(self.color),
                    ..Default::default()
                },
            ));
            cursor = me;
        }
        if cursor < range.end {
            out.push((cursor..range.end, HighlightStyle::default()));
        }
        out
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

pub fn lrc_highlighter_factory(color: Hsla) -> gpui_component::input::InputHighlighterFactory {
    Rc::new(move |lang: &str| {
        (lang == "lrc").then(|| {
            Box::new(LrcHighlighter {
                text: String::new(),
                color,
            }) as Box<dyn InputHighlighter>
        })
    })
}

/// Asks for a folder.
pub async fn pick_folder(cx: &mut gpui::AsyncApp) -> Option<PathBuf> {
    let rx = cx.update(|cx| {
        cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        })
    });
    rx.await.ok()?.ok()??.into_iter().next()
}

/// Shortens a path for display by dropping leading folders.
pub fn short_path(p: &str, max: usize) -> String {
    if p.chars().count() <= max {
        return p.to_owned();
    }
    let sep = if p.contains('\\') { '\\' } else { '/' };
    let parts: Vec<&str> = p.split(sep).collect();
    let mut out = String::new();
    for part in parts.iter().rev() {
        let candidate = if out.is_empty() {
            part.to_string()
        } else {
            format!("{part}{sep}{out}")
        };
        if candidate.chars().count() + 2 > max {
            break;
        }
        out = candidate;
    }
    format!("…{sep}{out}")
}

/// Display name of a provider in the current language.
pub fn provider_name(id: &lyricbridge_core::provider::ProviderId, cx: &App) -> String {
    let engine = crate::runtime::engine(cx);
    match engine.registry.get(id) {
        Some(p) => {
            let d = p.descriptor();
            let t = lyricbridge_core::i18n::t(d.name_key);
            if t == d.name_key {
                d.name.to_owned()
            } else {
                t
            }
        }
        None => id.to_string(),
    }
}

/// Decodes image bytes (PNG, JPEG, WebP, GIF, BMP) for `img()`.
pub fn image_from_bytes(bytes: Vec<u8>) -> Option<std::sync::Arc<gpui::Image>> {
    use gpui::ImageFormat;
    let format = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        ImageFormat::Png
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        ImageFormat::Jpeg
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        ImageFormat::Webp
    } else if bytes.starts_with(b"GIF8") {
        ImageFormat::Gif
    } else if bytes.starts_with(b"BM") {
        ImageFormat::Bmp
    } else {
        return None;
    };
    Some(std::sync::Arc::new(gpui::Image::from_bytes(format, bytes)))
}

pub fn fmt_duration(ms: i64) -> String {
    if ms <= 0 {
        return "--:--".into();
    }
    let s = ms / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// Writes text to the clipboard.
pub fn copy(text: impl Into<String>, cx: &mut App) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.into()));
}

/// The output folder: the remembered one, or one the user picks now (then remembered).
pub async fn ensure_output_folder(cx: &mut gpui::AsyncApp) -> Option<PathBuf> {
    let eng = cx.update(|cx| crate::runtime::engine(cx));
    if let Some(f) = eng.output_folder().filter(|f| f.is_dir()) {
        return Some(f);
    }
    let folder = pick_folder(cx).await?;
    eng.update_settings(|s| s.output.folder = folder.display().to_string());
    let _ = eng.save_settings();
    Some(folder)
}
