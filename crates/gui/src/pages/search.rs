//! Online lyrics: exact search by id / link, fuzzy search, preview, editing and saving.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, SharedString, Subscription, Window, div, img, px,
};
use gpui_component::input::{Editor, EditorState, Input, InputEvent, InputState};
use gpui_component::select::{Select, SelectEvent};
use lyricbridge_core::engine::{SongItem, SongTarget};
use lyricbridge_core::i18n::{error_message, t, tf};
use lyricbridge_core::model::*;
use lyricbridge_core::provider::{AuthKind, InputTarget, LoginStatus, ProviderId};
use lyricbridge_core::{Error, storage};

use crate::app::{CopyLyrics, DialogSpec, Page, Save, Shell, ToggleEdit};
use crate::md::*;
use crate::runtime::{engine, io};
use crate::state::{Library, LoginModel, RowState, SongKey};
use crate::widgets::{
    self, Choice, choice, choice_index, copy, fmt_duration, image_from_bytes, provider_name,
    short_path,
};

struct BlurState {
    kind: SearchKind,
    results: Vec<SearchResults>,
    selected: HashSet<SongKey>,
}

pub struct SearchPage {
    shell: Shell,
    library: Entity<Library>,
    login: Entity<LoginModel>,
    pub(crate) query: Entity<InputState>,
    editor: Entity<EditorState>,
    providers: Vec<ProviderId>,
    provider_ix: usize,
    provider_labels: Vec<SharedString>,
    provider_sel: Entity<Choice>,
    kind: SearchKind,
    fuzzy: bool,
    loading: bool,
    current: Option<SongItem>,
    cover: Option<Arc<gpui::Image>>,
    link: Option<Result<String, String>>,
    preview: String,
    documents: usize,
    editing: bool,
    edit_start: String,
    edited: Option<String>,
    blur: Option<BlurState>,
    layout_labels: Vec<SharedString>,
    layout_sel: Entity<Choice>,
    format_sel: Entity<Choice>,
    encoding_labels: Vec<SharedString>,
    encoding_sel: Entity<Choice>,
    song_rev: u64,
    preview_rev: u64,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

const FORMATS: [&str; 2] = ["LRC", "SRT"];

impl SearchPage {
    pub fn new(
        shell: Shell,
        library: Entity<Library>,
        login: Entity<LoginModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let eng = engine(cx);
        let s = eng.settings();
        let providers: Vec<ProviderId> = eng.registry.ids().cloned().collect();
        let provider_ix = providers
            .iter()
            .position(|p| *p == s.search.provider)
            .unwrap_or(0);
        let provider_labels: Vec<SharedString> = providers
            .iter()
            .map(|p| provider_name(p, cx).into())
            .collect();
        let provider_sel = choice(provider_labels.clone(), provider_ix, window, cx);
        let query = widgets::text_input(t("UI.SearchPlaceholder"), "", window, cx);
        let editor = widgets::lyric_editor(md(cx).c.outline, window, cx);

        let layout_labels: Vec<SharedString> = LyricLayout::ALL
            .iter()
            .map(|l| t(l.i18n_key()).into())
            .collect();
        let layout_sel = choice(
            layout_labels.clone(),
            s.lyrics.layout.legacy_value() as usize,
            window,
            cx,
        );
        let format_sel = choice(
            FORMATS.iter().map(|f| SharedString::from(*f)).collect(),
            s.lyrics.format.legacy_value() as usize,
            window,
            cx,
        );
        let encoding_labels: Vec<SharedString> = OutputEncoding::ALL
            .iter()
            .map(|e| t(e.i18n_key()).into())
            .collect();
        let encoding_sel = choice(
            encoding_labels.clone(),
            s.output.encoding.legacy_value() as usize,
            window,
            cx,
        );

        let mut subs = vec![
            cx.subscribe_in(
                &query,
                window,
                |this, _, ev: &InputEvent, window, cx| match ev {
                    // Enter searches keywords; Ctrl+Enter (or the switch) looks up ids and links.
                    InputEvent::PressEnter { secondary, .. } => {
                        this.search(this.fuzzy && !*secondary, window, cx)
                    }
                    InputEvent::Focus => this.maybe_paste_clipboard(window, cx),
                    _ => {}
                },
            ),
            cx.subscribe_in(&editor, window, |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) && this.editing {
                    cx.notify();
                }
            }),
        ];
        subs.push(cx.subscribe_in(
            &provider_sel,
            window,
            |this, _, ev: &SelectEvent<Vec<SharedString>>, window, cx| {
                if let SelectEvent::Confirm(Some(_)) = ev
                    && let Some(i) = choice_index(&this.provider_sel, &this.provider_labels, cx)
                {
                    this.set_provider(i, window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &layout_sel,
            window,
            |this, _, ev: &SelectEvent<Vec<SharedString>>, window, cx| {
                if let SelectEvent::Confirm(Some(_)) = ev
                    && let Some(i) = choice_index(&this.layout_sel, &this.layout_labels, cx)
                {
                    engine(cx).update_settings(|s| {
                        s.lyrics.layout = LyricLayout::from_legacy(i as i64).unwrap_or_default()
                    });
                    this.options_changed(window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &format_sel,
            window,
            |this, sel, ev: &SelectEvent<Vec<SharedString>>, window, cx| {
                if let SelectEvent::Confirm(Some(v)) = ev {
                    let f = if v.as_ref() == "SRT" {
                        OutputFormat::Srt
                    } else {
                        OutputFormat::Lrc
                    };
                    let _ = sel;
                    engine(cx).update_settings(|s| s.lyrics.format = f);
                    this.options_changed(window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &encoding_sel,
            window,
            |this, _, ev: &SelectEvent<Vec<SharedString>>, _, cx| {
                if let SelectEvent::Confirm(Some(_)) = ev
                    && let Some(i) = choice_index(&this.encoding_sel, &this.encoding_labels, cx)
                {
                    engine(cx).update_settings(|s| {
                        s.output.encoding =
                            OutputEncoding::from_legacy(i as i64).unwrap_or_default()
                    });
                }
            },
        ));
        cx.observe(&login, |_, _, cx| cx.notify()).detach();

        Self {
            shell,
            library,
            login,
            query,
            editor,
            providers,
            provider_ix,
            provider_labels,
            provider_sel,
            kind: s.search.kind,
            fuzzy: true,
            loading: false,
            current: None,
            cover: None,
            link: None,
            preview: String::new(),
            documents: 0,
            editing: false,
            edit_start: String::new(),
            edited: None,
            blur: None,
            layout_labels,
            layout_sel,
            format_sel,
            encoding_labels,
            encoding_sel,
            song_rev: 0,
            preview_rev: 0,
            focus: cx.focus_handle(),
            _subs: subs,
        }
    }

    fn provider(&self) -> ProviderId {
        self.providers
            .get(self.provider_ix)
            .cloned()
            .unwrap_or(ProviderId::NETEASE)
    }

    #[cfg_attr(not(feature = "screenshots"), allow(dead_code))]
    pub(crate) fn provider_index(&self, id: &str) -> usize {
        self.providers
            .iter()
            .position(|p| p.as_str() == id)
            .unwrap_or(0)
    }

    /// Selects a provider; falls back to song search when it cannot do the current kind.
    pub(crate) fn set_provider(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.provider_ix = ix.min(self.providers.len().saturating_sub(1));
        let caps = engine(cx)
            .registry
            .get(&self.provider())
            .map(|p| p.descriptor().capabilities.clone());
        if let Some(c) = caps {
            let ok = if self.fuzzy {
                c.supports_search(self.kind)
            } else {
                c.supports_lookup(self.kind)
            };
            if !ok {
                self.kind = SearchKind::Song;
            }
        }
        let ix = self.provider_ix;
        self.provider_sel.update(cx, |s, cx| {
            s.set_selected_index(Some(gpui_component::IndexPath::new(ix)), window, cx)
        });
        cx.notify();
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.query.update(cx, |q, cx| {
            q.focus(window, cx);
            q.select_all(window, cx);
        });
    }

    pub fn has_unsaved_edits(&self) -> bool {
        self.edited.is_some() || self.editing
    }

    fn editor_text(&self, cx: &App) -> String {
        self.editor.read(cx).value().to_string()
    }

    fn maybe_paste_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !engine(cx).settings().general.auto_read_clipboard
            || !self.query.read(cx).value().is_empty()
        {
            return;
        }
        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
            let text = text.trim().to_owned();
            if !text.is_empty() && text.len() < 2048 && !text.contains('\n') {
                self.query.update(cx, |q, cx| q.set_value(text, window, cx));
            }
        }
    }

    /// Re-renders after the theme changed (the highlighter color follows the palette).
    pub fn on_theme_changed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let color = md(cx).c.outline;
        self.editor.update(cx, |e, cx| {
            e.set_highlighter_factory(widgets::lrc_highlighter_factory(color), cx)
        });
    }

    fn options_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edited.is_some() || self.editing {
            self.shell.info(t("Editor.OptionsNotApplied"), cx);
            return;
        }
        self.refresh_preview(window, cx);
    }

    // ----- searching ---------------------------------------------------------------------------------------

    pub(crate) fn search(&mut self, fuzzy: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        if self.has_unsaved_edits() {
            let page = cx.entity().downgrade();
            self.shell.confirm(
                DialogSpec {
                    title: t("Editor.Discard.Title").into(),
                    body: t("Editor.Discard.Message").into(),
                    confirm: t("Editor.Discard.Action").into(),
                    danger: true,
                    on_confirm: Rc::new(move |window, cx| {
                        page.update(cx, |this, cx| {
                            this.editing = false;
                            this.edited = None;
                            this.search(fuzzy, window, cx);
                        })
                        .ok();
                    }),
                },
                cx,
            );
            return;
        }
        let text = self.query.read(cx).value().trim().to_owned();
        if text.is_empty() {
            self.shell.error(t("Error.INPUT_CONENT_EMPLT"), cx);
            return;
        }
        let provider = self.provider();
        let kind = self.kind;
        engine(cx).update_settings(|s| {
            s.search.provider = provider.clone();
            s.search.kind = kind;
        });
        self.loading = true;
        cx.notify();
        let eng = engine(cx);
        if fuzzy {
            let aggregated = eng.settings().general.aggregated_search;
            cx.spawn_in(window, async move |this, cx| {
                let p = provider.clone();
                let r = io(async move { eng.search(&text, &p, kind, aggregated).await }).await;
                this.update_in(cx, |this, _, cx| {
                    this.loading = false;
                    match r {
                        Ok(results) => {
                            let n = results.len();
                            this.blur = Some(BlurState {
                                kind,
                                results,
                                selected: HashSet::new(),
                            });
                            this.shell
                                .info(tf("Status.Main.BlurSuccess", &[&n.to_string()]), cx);
                        }
                        Err(e) => this.shell.report(&e, Some(provider), cx),
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        } else {
            cx.spawn_in(window, async move |this, cx| {
                let p = provider.clone();
                let q = text.clone();
                let r = io(async move {
                    let targets = eng.resolve_songs(&q, &p, kind).await?;
                    Ok::<_, Error>(eng.fetch_songs(&targets).await)
                })
                .await;
                this.update_in(cx, |this, window, cx| {
                    this.loading = false;
                    match r {
                        Ok(outcomes) => {
                            this.handle_outcomes(outcomes, Some(text), None, window, cx)
                        }
                        Err(e) => this.shell.report(&e, Some(provider), cx),
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    fn handle_outcomes(
        &mut self,
        outcomes: Vec<lyricbridge_core::engine::FetchOutcome>,
        query: Option<String>,
        check: Option<HashSet<SongKey>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut items = Vec::new();
        let mut first_err = None;
        let mut failed = 0;
        for o in outcomes {
            match o.result {
                Ok(i) => items.push(i),
                Err(e) => {
                    failed += 1;
                    if first_err.is_none() {
                        first_err = Some((e, o.target.provider));
                    }
                }
            }
        }
        if items.is_empty() {
            if let Some((e, p)) = first_err {
                self.shell.report(&e, Some(p), cx);
            }
            return;
        }
        let single = items.len() == 1;
        let from_cache = single && items[0].from_cache;
        self.library
            .update(cx, |l, cx| l.add(items.clone(), query, false, cx));
        if failed > 0 {
            self.shell.error(
                lyricbridge_core::i18n::tn(
                    "Message.SearchSummary",
                    &[
                        ("total", &(items.len() + failed).to_string()),
                        ("success", &items.len().to_string()),
                        ("failed", &failed.to_string()),
                    ],
                ),
                cx,
            );
        }
        if single {
            self.show_item(items.remove(0), window, cx);
            if from_cache {
                self.shell.info(t("Status.Main.CacheHit"), cx);
            }
        } else {
            if let Some(keys) = check {
                self.library.update(cx, |l, cx| l.check_only(&keys, cx));
            }
            self.shell.goto(Page::Batch, window, cx);
            self.shell.info(t("Status.Main.DownloadOpened"), cx);
        }
    }

    /// Fetches the songs picked in the fuzzy results.
    fn get_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(blur) = &self.blur else { return };
        if blur.selected.is_empty() {
            return;
        }
        let kind = blur.kind;
        // Keep the result order.
        let picked: Vec<SongKey> = blur
            .results
            .iter()
            .flat_map(|r| {
                r.items
                    .iter()
                    .map(move |i| (r.provider.clone(), i.display_id().to_owned()))
            })
            .filter(|k| blur.selected.contains(k))
            .collect();
        let query = self.query.read(cx).value().to_string();
        self.loading = true;
        cx.notify();
        let eng = engine(cx);
        cx.spawn_in(window, async move |this, cx| {
            let r = io(async move {
                let mut targets: Vec<SongTarget> = Vec::new();
                for (provider, id) in picked {
                    let ids = if kind == SearchKind::Song {
                        vec![id.clone()]
                    } else {
                        eng.expand(&InputTarget {
                            query: id.clone(),
                            provider: provider.clone(),
                            kind,
                            id: id.clone(),
                        })
                        .await?
                    };
                    for display_id in ids {
                        targets.push(SongTarget {
                            provider: provider.clone(),
                            display_id,
                            index: targets.len() + 1,
                            query: id.clone(),
                        });
                    }
                }
                let keys: HashSet<SongKey> = targets
                    .iter()
                    .map(|t| (t.provider.clone(), t.display_id.clone()))
                    .collect();
                Ok::<_, Error>((eng.fetch_songs(&targets).await, keys))
            })
            .await;
            this.update_in(cx, |this, window, cx| {
                this.loading = false;
                match r {
                    Ok((outcomes, keys)) => {
                        this.blur = None;
                        this.handle_outcomes(outcomes, Some(query), Some(keys), window, cx);
                    }
                    Err(e) => this.shell.report(&e, None, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Shows one song (from a search or from the download manager) without a network request for its lyrics.
    pub fn show_item(&mut self, item: SongItem, window: &mut Window, cx: &mut Context<Self>) {
        self.song_rev += 1;
        let rev = self.song_rev;
        self.blur = None;
        self.editing = false;
        self.edited = None;
        self.cover = None;
        self.link = None;
        let song = item.song.clone();
        if let Some(ix) = self.providers.iter().position(|p| *p == song.provider) {
            self.set_provider(ix, window, cx);
        }
        self.current = Some(item);
        self.refresh_preview(window, cx);
        cx.notify();

        let eng = engine(cx);
        let cover_url = song.cover_url.clone();
        if !cover_url.is_empty() {
            let http = eng.http();
            cx.spawn(async move |this, cx| {
                let bytes = io(async move {
                    let r = http.get(&cover_url).send().await.ok()?;
                    r.bytes().await.ok().map(|b| b.to_vec())
                })
                .await;
                this.update(cx, |this, cx| {
                    if this.song_rev == rev {
                        this.cover = bytes.and_then(image_from_bytes);
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
        let supports_link = eng
            .registry
            .get(&song.provider)
            .is_some_and(|p| p.descriptor().capabilities.song_link);
        if supports_link {
            let sref = song.song_ref();
            cx.spawn(async move |this, cx| {
                let r = io(async move { eng.song_link(&sref).await }).await;
                this.update(cx, |this, cx| {
                    if this.song_rev == rev {
                        this.link = Some(r.map_err(|e| error_message(&e)));
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        } else {
            self.link = Some(Err(t("Error.FUNCTION_NOT_SUPPORT")));
        }
    }

    /// Renders the preview again with the current settings (keeps manual edits).
    pub fn refresh_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = &self.current else { return };
        if self.edited.is_some() || self.editing {
            return;
        }
        self.preview_rev += 1;
        let rev = self.preview_rev;
        let lyrics = item.lyrics.clone();
        let eng = engine(cx);
        cx.spawn_in(window, async move |this, cx| {
            let r = io(async move {
                let opts = eng.render_options();
                if lyrics.is_empty() {
                    Ok(vec![])
                } else {
                    eng.render(&lyrics, &opts).await
                }
            })
            .await;
            this.update_in(cx, |this, window, cx| {
                if this.preview_rev != rev {
                    return;
                }
                let (text, docs) = match r {
                    Ok(docs) if !docs.is_empty() => (docs.join("\n"), docs.len()),
                    Ok(_) => (String::new(), 0),
                    Err(e) => {
                        this.shell.report(&e, None, cx);
                        (String::new(), 0)
                    }
                };
                this.preview = text.clone();
                this.documents = docs;
                this.editor
                    .update(cx, |e, cx| e.set_value(text, window, cx));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ----- editing -----------------------------------------------------------------------------------------

    fn toggle_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.is_none() || self.preview.is_empty() && self.edited.is_none() {
            return;
        }
        if self.editing {
            self.finish_edit(window, cx);
            return;
        }
        if self.documents > 1 && self.edited.is_none() {
            self.shell.info(t("Editor.SplitFiles"), cx);
            return;
        }
        self.editing = true;
        self.edit_start = self.editor_text(cx);
        self.editor.update(cx, |e, cx| e.focus(window, cx));
        cx.notify();
    }

    fn finish_edit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let text = self.editor_text(cx);
        self.editing = false;
        self.edited = (text != self.preview).then_some(text);
        cx.notify();
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let restore = self.edit_start.clone();
        self.editor
            .update(cx, |e, cx| e.set_value(restore, window, cx));
        self.editing = false;
        cx.notify();
    }

    fn revert_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = false;
        self.edited = None;
        self.refresh_preview(window, cx);
        cx.notify();
    }

    // ----- output ------------------------------------------------------------------------------------------

    fn text_for_output(&self, cx: &App) -> String {
        if self.editing {
            self.editor_text(cx)
        } else {
            self.edited.clone().unwrap_or_else(|| self.preview.clone())
        }
    }

    fn copy_lyrics(&mut self, cx: &mut Context<Self>) {
        let text = self.text_for_output(cx);
        if text.is_empty() {
            return;
        }
        copy(text, cx);
        self.shell.info(t("Search.Copied"), cx);
    }

    fn with_folder(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if let Some(f) = engine(cx).output_folder().filter(|f| f.is_dir()) {
            then(self, f, window, cx);
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let Some(folder) = widgets::pick_folder(cx).await else {
                return;
            };
            let eng = this.update(cx, |_, cx| engine(cx)).ok();
            if let Some(eng) = eng {
                eng.update_settings(|s| s.output.folder = folder.display().to_string());
                let _ = eng.save_settings();
            }
            this.update_in(cx, |this, window, cx| then(this, folder, window, cx))
                .ok();
        })
        .detach();
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let Some(folder) = widgets::pick_folder(cx).await else {
                return;
            };
            this.update(cx, |this, cx| {
                let eng = engine(cx);
                eng.update_settings(|s| s.output.folder = folder.display().to_string());
                let _ = eng.save_settings();
                this.shell.info(
                    tf(
                        "Status.Main.SavePathUpdated",
                        &[&folder.display().to_string()],
                    ),
                    cx,
                );
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.current.clone() else {
            self.shell.error(t("Error.MUST_SEARCH_BEFORE_SAVE"), cx);
            return;
        };
        let edited = if self.editing {
            Some(self.editor_text(cx))
        } else {
            self.edited.clone()
        };
        self.with_folder(window, cx, move |this, folder, _, cx| {
            let eng = engine(cx);
            let key = item.key();
            cx.spawn(async move |this, cx| {
                let r =
                    io(async move { eng.save_song(&item, &folder, edited.as_deref()).await }).await;
                this.update(cx, |this, cx| match r {
                    Ok(out) => {
                        let names: Vec<String> = out
                            .lyric_files
                            .iter()
                            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                            .collect();
                        this.shell.toast(
                            tf("Search.Saved", &[&names.join(", ")]),
                            Tone::Success,
                            cx,
                        );
                        for w in out.extra_errors {
                            this.shell.error(w, cx);
                        }
                        this.library
                            .update(cx, |l, cx| l.set_state(&key, RowState::Saved, cx));
                    }
                    Err(e) => this.shell.report(&e, Some(key.0.clone()), cx),
                })
                .ok();
            })
            .detach();
            let _ = this;
        });
    }

    fn download_extra(&mut self, cover: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.current.clone() else {
            return;
        };
        self.with_folder(window, cx, move |_, folder, _, cx| {
            let eng = engine(cx);
            cx.spawn(async move |this, cx| {
                let r = io(async move {
                    let settings = eng.settings();
                    let stem = storage::output_stem(&item.song, item.index, &settings.output);
                    let http = eng.http();
                    if cover {
                        storage::download_cover(&http, &item.song, &folder, &stem, &settings).await
                    } else {
                        let link = eng.song_link(&item.song.song_ref()).await?;
                        storage::download_audio(&http, &link, &folder, &stem, &settings).await
                    }
                })
                .await;
                this.update(cx, |this, cx| match r {
                    Ok(_) => this.shell.toast(
                        t(if cover {
                            "Status.Storage.CoverSaved"
                        } else {
                            "Status.Storage.AudioSaved"
                        }),
                        Tone::Success,
                        cx,
                    ),
                    Err(e) => this.shell.report(&e, None, cx),
                })
                .ok();
            })
            .detach();
        });
    }

    // ----- rendering ---------------------------------------------------------------------------------------

    fn render_query_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = md(cx).c;
        let eng = engine(cx);
        let provider = self.provider();
        let desc = eng.registry.get(&provider).map(|p| p.descriptor().clone());
        let caps = desc.as_ref().map(|d| d.capabilities.clone());
        let kind_enabled = |k: SearchKind| {
            caps.as_ref().is_none_or(|c| {
                if self.fuzzy {
                    c.supports_search(k)
                } else {
                    c.supports_lookup(k)
                }
            })
        };

        // MD3 segmented buttons hold up to five segments; more providers go into a dropdown.
        let providers: AnyElement = if self.providers.len() > 4 {
            div()
                .flex_none()
                .w(px(180.))
                .child(Select::new(&self.provider_sel))
                .into_any_element()
        } else {
            let mut seg = Segmented::new("providers")
                .selected(self.provider_ix)
                .on_change(
                    cx.listener(|this, i: &usize, window, cx| this.set_provider(*i, window, cx)),
                );
            for p in &self.providers {
                seg = seg.item(provider_name(p, cx), true);
            }
            seg.into_any_element()
        };
        let mut kinds = Segmented::new("kinds")
            .selected(self.kind.legacy_value() as usize)
            .on_change(cx.listener(|this, i: &usize, _, cx| {
                this.kind = SearchKind::from_legacy(*i as i64).unwrap_or_default();
                cx.notify();
            }));
        for k in SearchKind::ALL {
            kinds = kinds.item(t(k.i18n_key()), kind_enabled(*k));
        }

        let login_chip = match desc.as_ref().map(|d| &d.auth) {
            Some(AuthKind::Cookie { .. }) => {
                let login = self.login.read(cx);
                let checking = login.checking.contains(&provider);
                let status = login.status.get(&provider).cloned();
                let (label, tone) = if checking {
                    (t("Login.State.Checking"), Tone::Neutral)
                } else {
                    match status {
                        Some(LoginStatus::Valid { nickname }) => (
                            nickname
                                .map(|n| tf("Login.State.ValidAs", &[&n]))
                                .unwrap_or_else(|| t("Login.State.Valid")),
                            Tone::Success,
                        ),
                        Some(LoginStatus::Invalid) => (t("Login.State.Invalid"), Tone::Warning),
                        Some(LoginStatus::Malformed) => (t("Login.State.Malformed"), Tone::Warning),
                        Some(LoginStatus::Unknown { .. }) => {
                            (t("Login.State.Unknown"), Tone::Warning)
                        }
                        _ => (t("Login.State.NotConfigured"), Tone::Neutral),
                    }
                };
                let (bg, fg) = tone_colors(tone, cx);
                let shell = self.shell.clone();
                let p = provider.clone();
                Some(
                    Chip::new("login-chip", label)
                        .icon("person")
                        .colors(bg, fg)
                        .tooltip(t("Login.ClickToSettings"))
                        .on_click(move |_, w, cx| {
                            shell.open_cookie_settings(Some(p.clone()), w, cx)
                        }),
                )
            }
            _ => None,
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.))
                    .child(providers)
                    .child(kinds)
                    .child(div().flex_1())
                    .children(login_chip),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.query)
                                .prefix(
                                    Icon::new("search")
                                        .size(px(20.))
                                        .color(c.on_surface_variant),
                                )
                                .cleanable(true),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(Switch::new("by-id", !self.fuzzy).on_change(cx.listener(
                                |this, v: &bool, _, cx| {
                                    this.fuzzy = !*v;
                                    let eng = engine(cx);
                                    if let Some(p) = eng.registry.get(&this.provider())
                                        && this.fuzzy
                                        && !p.descriptor().capabilities.supports_search(this.kind)
                                    {
                                        this.kind = SearchKind::Song;
                                    }
                                    cx.notify();
                                },
                            )))
                            .child(
                                div()
                                    .typo(Type::LabelLarge)
                                    .text_color(c.on_surface_variant)
                                    .child(t("Search.ById")),
                            ),
                    )
                    .child(
                        Button::new(
                            "search-btn",
                            if self.loading {
                                t("Search.Loading")
                            } else {
                                t("UI.Search")
                            },
                        )
                        .icon("search")
                        .disabled(self.loading)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.search(this.fuzzy, window, cx)),
                        ),
                    ),
            )
            .when(self.loading, |d| d.child(linear_progress(None, cx)))
    }

    fn render_song_card(&self, item: &SongItem, cx: &mut Context<Self>) -> impl IntoElement {
        let c = md(cx).c;
        let song = &item.song;
        let l = &item.lyrics;
        let (lamp_label, lamp_tone) = if l.is_empty() {
            (t("Search.Lamp.Empty"), Tone::Error)
        } else if l.has_translation() || l.original.is_empty() {
            (t("Search.Lamp.Complete"), Tone::Success)
        } else {
            (t("Search.Lamp.Partial"), Tone::Warning)
        };
        let cover = match &self.cover {
            Some(i) => img(i.clone())
                .size(px(72.))
                .rounded(shape::M)
                .into_any_element(),
            None => div()
                .size(px(72.))
                .rounded(shape::M)
                .bg(c.secondary_container)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new("music_note")
                        .size(px(32.))
                        .color(c.on_secondary_container),
                )
                .into_any_element(),
        };
        let sep = engine(cx).settings().output.singer_separator;
        let subtitle = [song.artists.join(&sep), song.album.clone()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let link_text: SharedString = match &self.link {
            None => t("Search.Loading").into(),
            Some(Ok(l)) => l.clone().into(),
            Some(Err(_)) => t("Search.NoLink").into(),
        };
        let has_link = matches!(self.link, Some(Ok(_)));
        let page_url = engine(cx)
            .registry
            .get(&song.provider)
            .map(|p| p.descriptor().song_page_url(&song.display_id));
        let link_copy = self.link.clone().and_then(|l| l.ok());
        let cover_url = song.cover_url.clone();

        card(CardKind::Filled, cx)
            .bg(c.surface_container_low)
            .p(px(16.))
            .flex()
            .gap(px(16.))
            .child(cover)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.))
                    .child(
                        div()
                            .typo(Type::TitleLarge)
                            .text_color(c.on_surface)
                            .truncate()
                            .child(song.name.clone()),
                    )
                    .child(
                        div()
                            .typo(Type::BodyMedium)
                            .text_color(c.on_surface_variant)
                            .truncate()
                            .child(subtitle),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.))
                            .child(badge(fmt_duration(song.duration_ms), Tone::Neutral, cx))
                            .when(!song.publish_date.is_empty(), |d| {
                                d.child(badge(song.publish_date.clone(), Tone::Neutral, cx))
                            })
                            .child(badge(provider_name(&song.provider, cx), Tone::Info, cx))
                            .child(badge(lamp_label, lamp_tone, cx))
                            .when(item.from_cache, |d| {
                                d.child(badge(t("Search.FromCache"), Tone::Neutral, cx))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(Icon::new("link").size(px(16.)).color(c.on_surface_variant))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .typo(Type::BodySmall)
                                    .font_family("monospace")
                                    .text_color(c.on_surface_variant)
                                    .child(link_text),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_start()
                    .gap(px(4.))
                    .child(
                        IconButton::new("dl-audio", "audio_file")
                            .tooltip(t("UI.DownloadLink"))
                            .disabled(!has_link)
                            .on_click(
                                cx.listener(|this, _, w, cx| this.download_extra(false, w, cx)),
                            ),
                    )
                    .child(
                        IconButton::new("dl-cover", "image")
                            .tooltip(t("UI.DownloadCover"))
                            .disabled(cover_url.is_empty())
                            .on_click(
                                cx.listener(|this, _, w, cx| this.download_extra(true, w, cx)),
                            ),
                    )
                    .child(
                        IconButton::new("copy-link", "link")
                            .tooltip(t("UI.CopySongLink"))
                            .disabled(link_copy.is_none())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(l) = link_copy.clone() {
                                    copy(l, cx);
                                    this.shell.info(t("Status.Main.SongUrlCopied"), cx);
                                }
                            })),
                    )
                    .child(
                        IconButton::new("copy-cover", "content_copy")
                            .tooltip(t("UI.CopyCoverLink"))
                            .disabled(cover_url.is_empty())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                copy(cover_url.clone(), cx);
                                this.shell.info(t("Search.Copied"), cx);
                            })),
                    )
                    .when_some(page_url, |d, url| {
                        d.child(
                            IconButton::new("open-page", "open_in_new")
                                .tooltip(t("Search.OpenPage"))
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                    }),
            )
    }

    fn render_editor(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = md(cx).c;
        let title = if self.editing {
            t("Editor.EditingTitle")
        } else if self.edited.is_some() {
            t("Editor.PreviewEdited")
        } else {
            t("Search.PreviewTitle")
        };
        let fmt = engine(cx).settings().lyrics.format.as_str().to_owned();
        let actions: Vec<AnyElement> = if self.editing {
            vec![
                Button::new("ed-revert", t("Editor.Revert"))
                    .text()
                    .compact()
                    .tooltip(t("Editor.RevertTip"))
                    .on_click(cx.listener(|this, _, w, cx| this.revert_edits(w, cx)))
                    .into_any_element(),
                Button::new("ed-cancel", t("Editor.Cancel"))
                    .text()
                    .compact()
                    .tooltip(t("Editor.CancelTip"))
                    .on_click(cx.listener(|this, _, w, cx| this.cancel_edit(w, cx)))
                    .into_any_element(),
                Button::new("ed-done", t("Editor.Done"))
                    .tonal()
                    .compact()
                    .icon("check")
                    .tooltip(t("Editor.DoneTip"))
                    .on_click(cx.listener(|this, _, w, cx| this.finish_edit(w, cx)))
                    .into_any_element(),
            ]
        } else {
            let mut v = vec![];
            if self.edited.is_some() {
                v.push(
                    Button::new("ed-revert", t("Editor.Revert"))
                        .text()
                        .compact()
                        .tooltip(t("Editor.RevertTip"))
                        .on_click(cx.listener(|this, _, w, cx| this.revert_edits(w, cx)))
                        .into_any_element(),
                );
            }
            v.push(
                IconButton::new("ed-edit", "edit")
                    .tooltip(t("Editor.Edit"))
                    .disabled(self.documents > 1 && self.edited.is_none())
                    .on_click(cx.listener(|this, _, w, cx| this.toggle_edit(w, cx)))
                    .into_any_element(),
            );
            v.push(
                IconButton::new("ed-copy", "content_copy")
                    .tooltip(t("Search.CopyPreview"))
                    .on_click(cx.listener(|this, _, _, cx| this.copy_lyrics(cx)))
                    .into_any_element(),
            );
            v
        };
        card(CardKind::Outlined, cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(52.))
                    .pl(px(16.))
                    .pr(px(8.))
                    .child(Icon::new("lyrics").size(px(20.)).color(c.primary))
                    .child(
                        div()
                            .typo(Type::TitleSmall)
                            .text_color(c.on_surface)
                            .child(title),
                    )
                    .child(
                        div()
                            .typo(Type::LabelMedium)
                            .text_color(c.on_surface_variant)
                            .child(format!("· {fmt}")),
                    )
                    .child(div().flex_1())
                    .children(actions),
            )
            .child(divider(cx))
            .child(
                div().flex_1().min_h_0().child(
                    Editor::new(&self.editor)
                        .h_full()
                        .bordered(false)
                        .readonly(!self.editing),
                ),
            )
    }

    fn render_blur(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = md(cx).c;
        let blur = self.blur.as_ref().expect("blur results");
        let total: usize = blur.results.iter().map(|r| r.items.len()).sum();
        let selected = blur.selected.len();
        let headers: Vec<String> = match blur.kind {
            SearchKind::Song => [
                "UI.BlurGrid.Song",
                "UI.BlurGrid.Artist",
                "UI.BlurGrid.Album",
                "UI.BlurGrid.Duration",
                "UI.BlurGrid.Platform",
            ],
            SearchKind::Album => [
                "UI.BlurGrid.Album",
                "UI.BlurGrid.Artist",
                "UI.BlurGrid.SongCount",
                "UI.BlurGrid.ReleaseDate",
                "UI.BlurGrid.Platform",
            ],
            SearchKind::Playlist => [
                "UI.BlurGrid.Playlist",
                "UI.BlurGrid.Creator",
                "UI.BlurGrid.SongCount",
                "UI.BlurGrid.PlayCount",
                "UI.BlurGrid.Platform",
            ],
        }
        .iter()
        .map(|k| t(k))
        .collect();
        let widths = [3.0, 2.0, 2.0, 1.0, 1.0];
        let row = |cells: Vec<AnyElement>, header: bool| {
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .h(px(48.))
                .when(header, |d| {
                    d.typo(Type::TitleSmall).text_color(c.on_surface_variant)
                })
                .when(!header, |d| {
                    d.typo(Type::BodyMedium).text_color(c.on_surface)
                })
                .children(cells)
        };
        let cell = |i: usize, content: AnyElement| {
            div()
                .flex()
                .items_center()
                .flex_grow(widths[i])
                .flex_basis(px(0.))
                .min_w_0()
                .overflow_hidden()
                .child(div().truncate().child(content))
                .into_any_element()
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        for r in &blur.results {
            let pname = provider_name(&r.provider, cx);
            for (ix, item) in r.items.iter().enumerate() {
                let key: SongKey = (r.provider.clone(), item.display_id().to_owned());
                let checked = blur.selected.contains(&key);
                let texts: [String; 4] = match item {
                    SearchItem::Song {
                        title,
                        artists,
                        album,
                        duration_ms,
                        ..
                    } => [
                        title.clone(),
                        artists.join(", "),
                        album.clone(),
                        fmt_duration(*duration_ms),
                    ],
                    SearchItem::Album {
                        name,
                        artists,
                        song_count,
                        publish_date,
                        ..
                    } => [
                        name.clone(),
                        artists.join(", "),
                        song_count.to_string(),
                        publish_date.clone(),
                    ],
                    SearchItem::Playlist {
                        name,
                        author,
                        song_count,
                        play_count,
                        ..
                    } => [
                        name.clone(),
                        author.clone(),
                        song_count.to_string(),
                        play_count.to_string(),
                    ],
                };
                let k2 = key.clone();
                let mut cells = vec![
                    div()
                        .flex_none()
                        .child(Checkbox::new(
                            SharedString::from(format!("blur-ck-{}-{}", r.provider, ix)),
                            checked,
                        ))
                        .into_any_element(),
                ];
                cells.extend(
                    texts
                        .into_iter()
                        .enumerate()
                        .map(|(i, s)| cell(i, s.into_any_element())),
                );
                cells.push(cell(
                    4,
                    badge(pname.clone(), Tone::Info, cx).into_any_element(),
                ));
                rows.push(
                    div()
                        .id(SharedString::from(format!(
                            "blur-row-{}-{}",
                            r.provider, ix
                        )))
                        .rounded(shape::S)
                        .when(checked, |d| d.bg(c.secondary_container.opacity(0.6)))
                        .hover(move |s| s.bg(c.on_surface.opacity(0.06)))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(b) = &mut this.blur
                                && !b.selected.remove(&k2)
                            {
                                b.selected.insert(k2.clone());
                            }
                            cx.notify();
                        }))
                        .child(row(cells, false))
                        .into_any_element(),
                );
            }
        }
        let mut header_cells = vec![div().w(px(36.)).flex_none().into_any_element()];
        header_cells.extend(
            headers
                .into_iter()
                .enumerate()
                .map(|(i, h)| cell(i, h.into_any_element())),
        );

        card(CardKind::Outlined, cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(56.))
                    .px(px(8.))
                    .child(
                        IconButton::new("blur-back", "arrow_back")
                            .tooltip(t("Blur.Back"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.blur = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .typo(Type::TitleMedium)
                            .text_color(c.on_surface)
                            .child(t("UI.BlurResults")),
                    )
                    .child(badge(
                        tf("UI.Blur.ResultCount", &[&total.to_string()]),
                        Tone::Neutral,
                        cx,
                    ))
                    .when(selected > 0, |d| {
                        d.child(badge(
                            tf("UI.Blur.SelectedCount", &[&selected.to_string()]),
                            Tone::Info,
                            cx,
                        ))
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("blur-get", t("Blur.GetSelected"))
                            .icon("download")
                            .disabled(selected == 0 || self.loading)
                            .on_click(cx.listener(|this, _, w, cx| this.get_selected(w, cx))),
                    ),
            )
            .child(
                div()
                    .px(px(16.))
                    .pb(px(8.))
                    .typo(Type::BodySmall)
                    .text_color(c.on_surface_variant)
                    .child(t("Blur.Hint")),
            )
            .child(divider(cx))
            .child(row(header_cells, true))
            .child(divider(cx))
            .child(
                div()
                    .id("blur-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(4.))
                    .children(rows),
            )
    }

    fn render_output_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = md(cx).c;
        let locked = self.edited.is_some() || self.editing;
        let folder = engine(cx).settings().output.folder;
        let folder_label = if folder.is_empty() {
            t("Search.SaveFolder")
        } else {
            short_path(&folder, 36)
        };
        let has_song = self.current.is_some();
        let sel = |s: &Entity<Choice>, w: f32| Select::new(s).w(px(w)).disabled(locked);
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(field(t("UI.LyricFormat"), sel(&self.layout_sel, 120.), cx))
            .child(field(t("UI.OutputFormat"), sel(&self.format_sel, 100.), cx))
            .child(field(
                t("UI.Encoding"),
                Select::new(&self.encoding_sel).w(px(130.)),
                cx,
            ))
            .child(field(
                t("Search.SaveFolder"),
                Button::new("folder", folder_label)
                    .outlined()
                    .icon("folder")
                    .tooltip(if folder.is_empty() {
                        t("Search.ChangeFolder")
                    } else {
                        folder.clone()
                    })
                    .on_click(cx.listener(|this, _, w, cx| this.choose_folder(w, cx))),
                cx,
            ))
            .child(div().flex_1())
            .when(locked, |d| {
                d.child(
                    div()
                        .typo(Type::BodySmall)
                        .text_color(c.on_surface_variant)
                        .max_w(px(260.))
                        .child(t("Editor.FormatLocked")),
                )
            })
            .child(
                Fab::new("save-fab", "save", t("Search.SaveLyrics"))
                    .disabled(!has_song)
                    .on_click(cx.listener(|this, _, w, cx| this.save(w, cx))),
            )
    }
}

impl Render for SearchPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl+"
        };
        let body: AnyElement = if self.blur.is_some() {
            self.render_blur(cx).into_any_element()
        } else if let Some(item) = self.current.clone() {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap(px(16.))
                .child(self.render_song_card(&item, cx))
                .child(if item.lyrics.is_empty() {
                    card(CardKind::Outlined, cx)
                        .flex_1()
                        .child(empty_state(
                            "lyrics",
                            t("Search.Lamp.Empty"),
                            t("Error.LRC_NOT_EXIST"),
                            cx,
                        ))
                        .into_any_element()
                } else {
                    self.render_editor(cx).into_any_element()
                })
                .into_any_element()
        } else {
            card(CardKind::Outlined, cx)
                .flex_1()
                .child(empty_state(
                    "library_music",
                    t("Search.EmptyTitle"),
                    tf("Search.EmptyDescription", &["Enter", &format!("{m}Enter")]),
                    cx,
                ))
                .into_any_element()
        };
        div()
            .id("search-page")
            .key_context("SearchPage")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .on_action(cx.listener(|this, _: &Save, w, cx| this.save(w, cx)))
            .on_action(cx.listener(|this, _: &ToggleEdit, w, cx| this.toggle_edit(w, cx)))
            .on_action(cx.listener(|this, _: &CopyLyrics, _, cx| this.copy_lyrics(cx)))
            .child(self.render_query_bar(cx))
            .child(body)
            .when(self.blur.is_none(), |d| d.child(self.render_output_bar(cx)))
    }
}
