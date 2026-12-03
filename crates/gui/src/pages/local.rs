//! Local search: scan music files, match them online by their tags, review and save lyrics beside them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, SharedString, Subscription, Window, div, px, uniform_list,
};
use gpui_component::input::{Editor, EditorState, Input, InputEvent, InputState};
use gpui_component::select::{Select, SelectEvent};
use lyricbridge_core::Error;
use lyricbridge_core::i18n::{error_message, t, tf};
use lyricbridge_core::local::{
    self, Candidate, LocalAudioFile, LocalSaveOptions, Matcher, WriteResult,
};
use lyricbridge_core::provider::ProviderId;

use crate::app::Shell;
use crate::md::*;
use crate::pages::page_header;
use crate::runtime::{engine, io};
use crate::widgets::{self, Choice, fmt_duration, provider_name};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Pending,
    Matching,
    Review,
    Ready,
    NoMatch,
    Failed,
    Saving,
    Saved,
    Skipped,
    NoLyrics,
}

impl State {
    fn label(self) -> String {
        t(match self {
            State::Pending => "LocalScan.State.Pending",
            State::Matching => "LocalScan.State.Matching",
            State::Review => "LocalScan.State.Review",
            State::Ready => "LocalScan.State.Ready",
            State::NoMatch => "LocalScan.State.NoMatch",
            State::Failed => "LocalScan.State.Failed",
            State::Saving => "LocalScan.State.Saving",
            State::Saved => "LocalScan.State.Saved",
            State::Skipped => "LocalScan.State.Skipped",
            State::NoLyrics => "LocalScan.State.NoLyrics",
        })
    }

    fn tone(self) -> Tone {
        match self {
            State::Ready | State::Saved => Tone::Success,
            State::Review => Tone::Warning,
            State::NoMatch | State::Failed | State::NoLyrics => Tone::Error,
            State::Matching | State::Saving => Tone::Info,
            State::Pending | State::Skipped => Tone::Neutral,
        }
    }
}

struct Item {
    file: LocalAudioFile,
    state: State,
    checked: bool,
    keyword: String,
    candidates: Vec<Candidate>,
    chosen: Option<usize>,
    detail: String,
}

pub struct LocalPage {
    shell: Shell,
    folder: Entity<InputState>,
    output: Entity<InputState>,
    keyword: Entity<InputState>,
    preview: Entity<EditorState>,
    recursive: bool,
    fallback: bool,
    id_mode: bool,
    beside: bool,
    overwrite: bool,
    provider_ix: usize,
    provider_labels: Vec<SharedString>,
    provider_sel: Entity<Choice>,
    providers: Vec<ProviderId>,
    items: Vec<Item>,
    selected: Option<usize>,
    issues: Vec<String>,
    show_issues: bool,
    busy: bool,
    progress: (usize, usize),
    cancel: Arc<AtomicBool>,
    matcher: Arc<Matcher>,
    scan_root: PathBuf,
    has_preview: bool,
    _subs: Vec<Subscription>,
}

impl LocalPage {
    pub fn new(shell: Shell, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let eng = engine(cx);
        let providers: Vec<ProviderId> = eng.registry.ids().cloned().collect();
        let current = eng.settings().search.provider;
        let folder = widgets::text_input(t("LocalScan.Folder"), "", window, cx);
        let output = widgets::text_input(t("LocalScan.OutputFolder"), "", window, cx);
        let keyword = widgets::text_input(t("LocalScan.Keyword"), "", window, cx);
        let preview = widgets::lyric_editor(md(cx).c.outline, window, cx);
        let provider_ix = providers.iter().position(|p| *p == current).unwrap_or(0);
        let provider_labels: Vec<SharedString> = providers
            .iter()
            .map(|p| provider_name(p, cx).into())
            .collect();
        let provider_sel = widgets::choice(provider_labels.clone(), provider_ix, window, cx);
        let mut subs = vec![cx.subscribe_in(
            &keyword,
            window,
            |this, input, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    if let Some(i) = this.selected {
                        this.items[i].keyword = input.read(cx).value().to_string();
                    }
                }
                InputEvent::PressEnter { .. } => this.search_again(window, cx),
                _ => {}
            },
        )];
        subs.push(cx.subscribe_in(
            &provider_sel,
            window,
            |this, _, ev: &SelectEvent<Vec<SharedString>>, _, cx| {
                if let SelectEvent::Confirm(Some(_)) = ev
                    && let Some(i) =
                        widgets::choice_index(&this.provider_sel, &this.provider_labels, cx)
                {
                    this.provider_ix = i;
                    cx.notify();
                }
            },
        ));
        Self {
            shell,
            folder,
            output,
            keyword,
            preview,
            recursive: true,
            fallback: true,
            id_mode: false,
            beside: true,
            overwrite: false,
            provider_ix,
            provider_labels,
            provider_sel,
            providers,
            items: Vec::new(),
            selected: None,
            issues: Vec::new(),
            show_issues: false,
            busy: false,
            progress: (0, 0),
            cancel: Arc::new(AtomicBool::new(false)),
            matcher: Arc::new(Matcher::default()),
            scan_root: PathBuf::new(),
            has_preview: false,
            _subs: subs,
        }
    }

    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    fn provider(&self) -> ProviderId {
        self.providers
            .get(self.provider_ix)
            .cloned()
            .unwrap_or(ProviderId::NETEASE)
    }

    fn save_options(&self, cx: &App) -> LocalSaveOptions {
        let out = self.output.read(cx).value().trim().to_string();
        LocalSaveOptions {
            scan_root: self.scan_root.clone(),
            output_root: if out.is_empty() {
                self.scan_root.clone()
            } else {
                PathBuf::from(out)
            },
            beside_audio: self.beside,
            overwrite: self.overwrite,
        }
    }

    fn begin(&mut self, total: usize, cx: &mut Context<Self>) -> Arc<AtomicBool> {
        self.busy = true;
        self.progress = (0, total);
        self.cancel = Arc::new(AtomicBool::new(false));
        cx.notify();
        self.cancel.clone()
    }

    fn finish(&mut self, cancel: &AtomicBool, cx: &mut Context<Self>) {
        self.busy = false;
        if cancel.load(Ordering::SeqCst) {
            self.shell.info(t("LocalScan.Cancelled"), cx);
        }
        cx.notify();
    }

    fn scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let root = PathBuf::from(self.folder.read(cx).value().trim());
        if !root.is_dir() {
            self.shell.error(t("LocalScan.InvalidFolder"), cx);
            return;
        }
        let recursive = self.recursive;
        let cancel = self.begin(0, cx);
        self.items.clear();
        self.selected = None;
        self.issues.clear();
        self.scan_root = root.clone();
        cx.spawn_in(window, async move |this, cx| {
            let c2 = cancel.clone();
            let (files, issues) = io(async move {
                tokio::task::spawn_blocking(move || {
                    let (paths, issues) =
                        local::scan(&root, recursive, &|| c2.load(Ordering::SeqCst));
                    let files: Vec<LocalAudioFile> =
                        paths.iter().map(|p| local::read_audio_file(p)).collect();
                    (files, issues)
                })
                .await
                .unwrap_or_default()
            })
            .await;
            this.update(cx, |this, cx| {
                this.issues = issues;
                for f in files {
                    if let Some(e) = &f.error {
                        this.issues.push(format!("{}: {e}", f.path.display()));
                    }
                    this.items.push(Item {
                        keyword: f.keyword(),
                        file: f,
                        state: State::Pending,
                        checked: true,
                        candidates: Vec::new(),
                        chosen: None,
                        detail: String::new(),
                    });
                }
                this.shell.info(t("LocalScan.ScanComplete"), cx);
                this.finish(&cancel, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Matches the ticked files that are not done yet (`retry` also re-tries failed ones).
    fn match_selected(&mut self, retry: bool, window: &mut Window, cx: &mut Context<Self>) {
        let targets: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.checked || retry)
            .filter(|(_, i)| match i.state {
                State::Pending | State::NoMatch => true,
                State::Failed => true,
                State::Review => !retry,
                _ => false,
            })
            .map(|(ix, _)| ix)
            .collect();
        if targets.is_empty() {
            return;
        }
        let cancel = self.begin(targets.len(), cx);
        let preferred = self.provider();
        let (fallback, id_mode) = (self.fallback, self.id_mode);
        let matcher = self.matcher.clone();
        let eng = engine(cx);
        cx.spawn_in(window, async move |this, cx| {
            for (n, ix) in targets.into_iter().enumerate() {
                if cancel.load(Ordering::SeqCst) {
                    break;
                }
                let Ok((file, keyword)) = this.update(cx, |this, cx| {
                    this.items[ix].state = State::Matching;
                    cx.notify();
                    (this.items[ix].file.clone(), this.items[ix].keyword.clone())
                }) else {
                    return;
                };
                let (m, e, p) = (matcher.clone(), eng.clone(), preferred.clone());
                let result =
                    io(async move { m.find(&e, &file, &keyword, &p, fallback, id_mode).await })
                        .await;
                this.update(cx, |this, cx| {
                    let item = &mut this.items[ix];
                    item.detail = result.warnings.join("; ");
                    item.chosen = result.automatic().map(|_| 0);
                    item.state = if item.chosen.is_some() {
                        State::Ready
                    } else if result.candidates.is_empty() {
                        if result.warnings.is_empty() {
                            State::NoMatch
                        } else {
                            State::Failed
                        }
                    } else {
                        State::Review
                    };
                    item.candidates = result.candidates;
                    this.progress.0 = n + 1;
                    cx.notify();
                })
                .ok();
            }
            this.update(cx, |this, cx| this.finish(&cancel, cx)).ok();
        })
        .detach();
    }

    fn search_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.selected else { return };
        if self.busy {
            return;
        }
        self.items[ix].state = State::Pending;
        self.items[ix].candidates.clear();
        self.items[ix].chosen = None;
        let checked: Vec<bool> = self.items.iter().map(|i| i.checked).collect();
        for (i, it) in self.items.iter_mut().enumerate() {
            it.checked = i == ix;
        }
        self.match_selected(false, window, cx);
        for (it, c) in self.items.iter_mut().zip(checked) {
            it.checked = c;
        }
    }

    fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.selected else { return };
        let Some(cand) = self.items[ix]
            .chosen
            .and_then(|c| self.items[ix].candidates.get(c).cloned())
        else {
            self.shell.info(t("LocalScan.ChooseCandidate"), cx);
            return;
        };
        let matcher = self.matcher.clone();
        let eng = engine(cx);
        cx.spawn_in(window, async move |this, cx| {
            let r = io(async move {
                let item = matcher.lyrics(&eng, &cand).await?;
                eng.render(&item.lyrics, &eng.render_options()).await
            })
            .await;
            this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(docs) => {
                        this.has_preview = true;
                        this.preview
                            .update(cx, |e, cx| e.set_value(docs.join("\n"), window, cx));
                    }
                    Err(e) => this.shell.error(error_message(&e), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn save_confirmed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let targets: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.checked && i.state == State::Ready)
            .map(|(ix, _)| ix)
            .collect();
        if targets.is_empty() {
            self.shell.info(t("LocalScan.NoReady"), cx);
            return;
        }
        let opts = self.save_options(cx);
        let cancel = self.begin(targets.len(), cx);
        let matcher = self.matcher.clone();
        let eng = engine(cx);
        let settings = eng.settings();
        cx.spawn_in(window, async move |this, cx| {
            let mut owners: HashMap<PathBuf, usize> = HashMap::new();
            let mut saved = 0;
            for (n, ix) in targets.into_iter().enumerate() {
                if cancel.load(Ordering::SeqCst) {
                    break;
                }
                let Ok((path, cand)) = this.update(cx, |this, cx| {
                    this.items[ix].state = State::Saving;
                    cx.notify();
                    let it = &this.items[ix];
                    (
                        it.file.path.clone(),
                        it.chosen.and_then(|c| it.candidates.get(c).cloned()),
                    )
                }) else {
                    return;
                };
                let Some(cand) = cand else { continue };
                // Two audio files must not write to the same lyric file.
                let planned = local::planned_paths(&path, &opts, &settings, 1).unwrap_or_default();
                let collision = planned
                    .iter()
                    .any(|p| owners.get(p).is_some_and(|o| *o != ix));
                for p in planned {
                    owners.insert(p, ix);
                }
                let (m, e, s, o, p) = (
                    matcher.clone(),
                    eng.clone(),
                    settings.clone(),
                    opts.clone(),
                    path.clone(),
                );
                let r: lyricbridge_core::Result<WriteResult> = if collision {
                    Err(Error::Other(t("LocalScan.OutputCollision")))
                } else {
                    io(async move {
                        let item = m.lyrics(&e, &cand).await?;
                        if item.lyrics.is_pure_music() && s.output.skip_pure_music {
                            return Err(Error::PureMusicSkipped);
                        }
                        let docs = e.render(&item.lyrics, &s.render_options()).await?;
                        tokio::task::spawn_blocking(move || local::write_lyrics(&p, &docs, &s, &o))
                            .await
                            .map_err(|e| Error::Other(e.to_string()))?
                    })
                    .await
                };
                this.update(cx, |this, cx| {
                    let item = &mut this.items[ix];
                    match r {
                        Ok(WriteResult::Written(paths)) => {
                            saved += 1;
                            item.state = State::Saved;
                            item.detail = paths
                                .iter()
                                .map(|p| p.display().to_string())
                                .collect::<Vec<_>>()
                                .join(", ");
                        }
                        Ok(WriteResult::Skipped) => {
                            item.state = State::Skipped;
                            item.detail = t("LocalScan.Existing");
                        }
                        Err(e @ (Error::LyricNotExist | Error::PureMusicSkipped)) => {
                            item.state = State::NoLyrics;
                            item.detail = error_message(&e);
                        }
                        Err(e) => {
                            item.state = State::Failed;
                            item.detail = error_message(&e);
                        }
                    }
                    this.progress.0 = n + 1;
                    cx.notify();
                })
                .ok();
            }
            this.update(cx, |this, cx| {
                this.shell.toast(
                    tf("Error.SAVE_COMPLETE", &[&saved.to_string(), "0"]),
                    Tone::Success,
                    cx,
                );
                this.finish(&cancel, cx);
            })
            .ok();
        })
        .detach();
    }

    fn select(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(ix);
        self.has_preview = false;
        let kw = self.items[ix].keyword.clone();
        self.keyword.update(cx, |k, cx| k.set_value(kw, window, cx));
        self.preview.update(cx, |e, cx| e.set_value("", window, cx));
        cx.notify();
    }

    fn choose_folder(&mut self, output: bool, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            if let Some(f) = widgets::pick_folder(cx).await {
                this.update_in(cx, |this, window, cx| {
                    let target = if output { &this.output } else { &this.folder };
                    target.update(cx, |i, cx| i.set_value(f.display().to_string(), window, cx));
                })
                .ok();
            }
        })
        .detach();
    }

    // ----- rendering ---------------------------------------------------------------------------------------

    fn render_options(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let providers: AnyElement = if self.providers.len() > 4 {
            div()
                .flex_none()
                .w(px(180.))
                .child(Select::new(&self.provider_sel))
                .into_any_element()
        } else {
            let mut seg = Segmented::new("local-providers")
                .selected(self.provider_ix)
                .on_change(cx.listener(|this, i: &usize, _, cx| {
                    this.provider_ix = *i;
                    cx.notify();
                }));
            for p in &self.providers {
                seg = seg.item(provider_name(p, cx), true);
            }
            seg.into_any_element()
        };
        let check = |id: &'static str,
                     label: &str,
                     value: bool,
                     set: fn(&mut Self, bool),
                     cx: &mut Context<Self>| {
            Checkbox::new(id, value)
                .label(t(label))
                .on_change(cx.listener(move |this, v: &bool, _, cx| {
                    set(this, *v);
                    cx.notify();
                }))
        };
        card(CardKind::Outlined, cx)
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .when(self.busy, |d| d.opacity(0.6))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div().flex_1().child(
                            Input::new(&self.folder).prefix(Icon::new("folder").size(px(18.))),
                        ),
                    )
                    .child(
                        Button::new("local-choose", t("Settings.Choose"))
                            .outlined()
                            .disabled(self.busy)
                            .on_click(
                                cx.listener(|this, _, w, cx| this.choose_folder(false, w, cx)),
                            ),
                    )
                    .child(
                        Button::new("local-scan", t("LocalScan.Scan"))
                            .icon("search")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.scan(w, cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(field(t("LocalScan.Preferred"), providers, cx))
                    .child(check(
                        "local-rec",
                        "LocalScan.Recursive",
                        self.recursive,
                        |t, v| t.recursive = v,
                        cx,
                    ))
                    .child(check(
                        "local-fallback",
                        "LocalScan.Fallback",
                        self.fallback,
                        |t, v| t.fallback = v,
                        cx,
                    ))
                    .child(check(
                        "local-id",
                        "LocalScan.IdMode",
                        self.id_mode,
                        |t, v| t.id_mode = v,
                        cx,
                    ))
                    .child(check(
                        "local-beside",
                        "LocalScan.Beside",
                        self.beside,
                        |t, v| t.beside = v,
                        cx,
                    ))
                    .child(check(
                        "local-overwrite",
                        "LocalScan.Overwrite",
                        self.overwrite,
                        |t, v| t.overwrite = v,
                        cx,
                    )),
            )
            .when(!self.beside, |d| {
                d.child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(div().flex_1().child(
                            Input::new(&self.output).prefix(Icon::new("folder_open").size(px(18.))),
                        ))
                        .child(
                            Button::new("local-out", t("Settings.Choose"))
                                .outlined()
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.choose_folder(true, w, cx)),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .typo(Type::BodySmall)
                    .text_color(md(cx).c.on_surface_variant)
                    .child(t("LocalScan.SaveHint")),
            )
    }

    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let c = md(cx).c;
        let it = &self.items[ix];
        let name = it
            .file
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let meta = format!(
            "{} — {}{}{}",
            it.file.title,
            it.file.artist,
            if it.file.album.is_empty() {
                String::new()
            } else {
                format!(" · {}", it.file.album)
            },
            if it.file.duration_ms > 0 {
                format!(" · {}", fmt_duration(it.file.duration_ms))
            } else {
                String::new()
            }
        );
        let selected = self.selected == Some(ix);
        div()
            .id(("local-row", ix))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(60.))
            .px(px(8.))
            .rounded(shape::S)
            .when(selected, |d| d.bg(c.secondary_container))
            .hover(move |s| s.bg(c.on_surface.opacity(0.05)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, w, cx| this.select(ix, w, cx)))
            .child(
                Checkbox::new(("local-ck", ix), it.checked).on_change(cx.listener(
                    move |this, v: &bool, _, cx| {
                        this.items[ix].checked = *v;
                        cx.notify();
                    },
                )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .typo(Type::BodyMedium)
                            .text_color(c.on_surface)
                            .truncate()
                            .child(name),
                    )
                    .child(
                        div()
                            .typo(Type::BodySmall)
                            .text_color(c.on_surface_variant)
                            .truncate()
                            .child(meta),
                    ),
            )
            .child(badge(it.state.label(), it.state.tone(), cx))
            .into_any_element()
    }

    fn render_review(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = md(cx).c;
        let Some(ix) = self.selected else {
            return empty_state(
                "audio_file",
                t("LocalScan.Review"),
                t("LocalScan.ReviewEmpty"),
                cx,
            )
            .into_any_element();
        };
        let it = &self.items[ix];
        let name = it
            .file
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let chosen = it.chosen;
        let page_url = chosen.and_then(|c| it.candidates.get(c)).and_then(|cand| {
            engine(cx)
                .registry
                .get(&cand.provider)
                .map(|p| p.descriptor().song_page_url(&cand.display_id))
        });
        let candidates =
            div()
                .flex()
                .flex_col()
                .children(it.candidates.iter().enumerate().take(10).map(|(i, cand)| {
                    let sel = chosen == Some(i);
                    div()
                        .id(("cand", i))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(shape::S)
                        .when(sel, |d| d.bg(c.secondary_container))
                        .hover(move |s| s.bg(c.on_surface.opacity(0.05)))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(ix) = this.selected {
                                this.items[ix].chosen = Some(i);
                                cx.notify();
                            }
                        }))
                        .child(
                            Icon::new(if sel { "check_circle" } else { "music_note" })
                                .size(px(18.))
                                .color(if sel { c.primary } else { c.on_surface_variant }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .typo(Type::BodyMedium)
                                        .text_color(c.on_surface)
                                        .truncate()
                                        .child(format!("{} — {}", cand.title, cand.artist)),
                                )
                                .child(
                                    div()
                                        .typo(Type::BodySmall)
                                        .text_color(c.on_surface_variant)
                                        .truncate()
                                        .child(format!(
                                            "{} · {} · {} · {}",
                                            provider_name(&cand.provider, cx),
                                            cand.album,
                                            fmt_duration(cand.duration_ms),
                                            cand.display_id
                                        )),
                                ),
                        )
                        .child(badge(
                            cand.score.to_string(),
                            if cand.reliable {
                                Tone::Success
                            } else {
                                Tone::Neutral
                            },
                            cx,
                        ))
                }));
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(16.))
            .size_full()
            .child(
                div()
                    .typo(Type::TitleSmall)
                    .text_color(c.on_surface)
                    .truncate()
                    .child(name),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(div().flex_1().child(Input::new(&self.keyword)))
                    .child(
                        IconButton::new("local-again", "refresh")
                            .kind(IconButtonKind::Tonal)
                            .tooltip(t("LocalScan.SearchAgain"))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.search_again(w, cx))),
                    ),
            )
            .when(!it.detail.is_empty(), |d| {
                d.child(
                    div()
                        .typo(Type::BodySmall)
                        .text_color(c.on_surface_variant)
                        .child(it.detail.clone()),
                )
            })
            .child(
                div()
                    .id("cands")
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .child(candidates),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        Button::new("local-confirm", t("LocalScan.Confirm"))
                            .tonal()
                            .compact()
                            .icon("check")
                            .disabled(chosen.is_none())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(ix) = this.selected
                                    && this.items[ix].chosen.is_some()
                                {
                                    this.items[ix].state = State::Ready;
                                    this.items[ix].checked = true;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Button::new("local-preview", t("LocalScan.Preview"))
                            .text()
                            .compact()
                            .icon("visibility")
                            .disabled(chosen.is_none())
                            .on_click(cx.listener(|this, _, w, cx| this.preview(w, cx))),
                    )
                    .when_some(page_url, |d, url| {
                        d.child(
                            Button::new("local-page", t("LocalScan.SongPage"))
                                .text()
                                .compact()
                                .icon("open_in_new")
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                    }),
            )
            .child(
                div()
                    .typo(Type::BodySmall)
                    .text_color(c.on_surface_variant)
                    .child(t("LocalScan.MatchHint")),
            )
            .child(card(CardKind::Outlined, cx).flex_1().min_h(px(120.)).child(
                if self.has_preview {
                    Editor::new(&self.preview)
                        .h_full()
                        .bordered(false)
                        .readonly(true)
                        .into_any_element()
                } else {
                    div()
                        .p(px(16.))
                        .typo(Type::BodySmall)
                        .text_color(c.on_surface_variant)
                        .child(t("LocalScan.PreviewEmpty"))
                        .into_any_element()
                },
            ))
            .into_any_element()
    }
}

impl Render for LocalPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = md(cx).c;
        let total = self.items.len();
        let count = |s: &[State]| self.items.iter().filter(|i| s.contains(&i.state)).count();
        let summary = tf(
            "LocalScan.Summary",
            &[
                &total.to_string(),
                &count(&[State::Ready]).to_string(),
                &count(&[State::Review]).to_string(),
                &count(&[State::Saved]).to_string(),
                &count(&[State::Failed, State::NoMatch, State::NoLyrics]).to_string(),
            ],
        );
        let list = if total == 0 {
            empty_state(
                "folder_open",
                t("LocalScan.EmptyTitle"),
                t("LocalScan.EmptyDescription"),
                cx,
            )
            .into_any_element()
        } else {
            uniform_list(
                "local-list",
                total,
                cx.processor(|this, range: std::ops::Range<usize>, _w, cx| {
                    range.map(|ix| this.render_row(ix, cx)).collect::<Vec<_>>()
                }),
            )
            .size_full()
            .into_any_element()
        };
        let all_checked = total > 0 && self.items.iter().all(|i| i.checked);
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .child(page_header(
                t("Nav.Local"),
                Some(t("LocalScan.Help").into()),
                cx,
            ))
            .child(self.render_options(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(16.))
                    .child(
                        card(CardKind::Outlined, cx)
                            .flex()
                            .flex_col()
                            .flex_grow(4.)
                            .flex_basis(px(0.))
                            .min_w(px(320.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .px(px(8.))
                                    .h(px(48.))
                                    .child(Checkbox::new("local-all", all_checked).on_change(
                                        cx.listener(|this, v: &bool, _, cx| {
                                            for i in &mut this.items {
                                                i.checked = *v;
                                            }
                                            cx.notify();
                                        }),
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .typo(Type::BodySmall)
                                            .text_color(c.on_surface_variant)
                                            .truncate()
                                            .child(summary),
                                    ),
                            )
                            .child(divider(cx))
                            .child(div().flex_1().min_h_0().p(px(4.)).child(list)),
                    )
                    .child(
                        card(CardKind::Outlined, cx)
                            .flex_grow(3.)
                            .flex_basis(px(0.))
                            .min_w(px(300.))
                            .child(self.render_review(cx)),
                    ),
            )
            .when(!self.issues.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            Button::new(
                                "local-issues",
                                format!("{} ({})", t("LocalScan.Issues"), self.issues.len()),
                            )
                            .text()
                            .compact()
                            .icon(if self.show_issues {
                                "expand_less"
                            } else {
                                "expand_more"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_issues = !this.show_issues;
                                cx.notify();
                            })),
                        )
                        .when(self.show_issues, |d| {
                            d.child(
                                div()
                                    .id("issues")
                                    .max_h(px(120.))
                                    .overflow_y_scroll()
                                    .typo(Type::BodySmall)
                                    .text_color(c.on_surface_variant)
                                    .children(self.issues.iter().map(|i| div().child(i.clone()))),
                            )
                        }),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .when(self.busy, |d| {
                        let (done, total) = self.progress;
                        let v = if total == 0 {
                            None
                        } else {
                            Some(done as f32 / total as f32)
                        };
                        d.child(
                            div()
                                .w(px(220.))
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(linear_progress(v, cx))
                                .child(
                                    div()
                                        .typo(Type::BodySmall)
                                        .text_color(c.on_surface_variant)
                                        .child(tf(
                                            "LocalScan.Progress",
                                            &[&done.to_string(), &total.to_string()],
                                        )),
                                ),
                        )
                    })
                    .child(div().flex_1())
                    .when(self.busy, |d| {
                        d.child(
                            Button::new("local-cancel", t("LocalScan.Cancel"))
                                .text()
                                .icon("cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cancel();
                                    this.shell.info(t("LocalScan.Cancelling"), cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("local-match", t("LocalScan.Match"))
                            .tonal()
                            .icon("search")
                            .disabled(self.busy || total == 0)
                            .on_click(
                                cx.listener(|this, _, w, cx| this.match_selected(false, w, cx)),
                            ),
                    )
                    .child(
                        Button::new("local-retry", t("LocalScan.Retry"))
                            .outlined()
                            .icon("refresh")
                            .disabled(self.busy || total == 0)
                            .on_click(
                                cx.listener(|this, _, w, cx| this.match_selected(true, w, cx)),
                            ),
                    )
                    .child(
                        Button::new("local-save", t("LocalScan.Save"))
                            .icon("save")
                            .disabled(self.busy || total == 0)
                            .on_click(cx.listener(|this, _, w, cx| this.save_confirmed(w, cx))),
                    ),
            )
    }
}
