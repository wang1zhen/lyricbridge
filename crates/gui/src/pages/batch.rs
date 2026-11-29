//! Download manager: every song searched (and restored from the cache), with filtering and bulk saving.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Subscription, Window, div, px, uniform_list};
use gpui_component::input::{Input, InputEvent, InputState};
use lyricbridge_core::Error;
use lyricbridge_core::i18n::{error_message, t, tf};

use crate::app::{DialogSpec, Shell};
use crate::md::*;
use crate::pages::page_header;
use crate::runtime::{engine, io};
use crate::state::{Library, Row, RowState, SongKey};
use crate::widgets::{self, provider_name};

pub struct BatchPage {
    shell: Shell,
    library: Entity<Library>,
    filter: Entity<InputState>,
    busy: bool,
    _subs: Vec<Subscription>,
}

impl BatchPage {
    pub fn new(
        shell: Shell,
        library: Entity<Library>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = widgets::text_input(t("Batch.Filter"), "", window, cx);
        let subs = vec![
            cx.subscribe_in(&filter, window, |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.untick_hidden(cx);
                    cx.notify();
                }
            }),
            cx.observe(&library, |_, _, cx| cx.notify()),
        ];
        Self {
            shell,
            library,
            filter,
            busy: false,
            _subs: subs,
        }
    }

    fn matches(&self, row: &Row, needle: &str, cx: &gpui::App) -> bool {
        if needle.is_empty() {
            return true;
        }
        let s = &row.item.song;
        let hay = format!(
            "{} {} {} {} {}",
            s.name,
            s.artists.join(" "),
            s.album,
            s.display_id,
            provider_name(&s.provider, cx)
        )
        .to_lowercase();
        hay.contains(needle)
    }

    fn needle(&self, cx: &gpui::App) -> String {
        self.filter.read(cx).value().trim().to_lowercase()
    }

    fn visible(&self, cx: &gpui::App) -> Vec<usize> {
        let needle = self.needle(cx);
        let lib = self.library.read(cx);
        lib.rows
            .iter()
            .enumerate()
            .filter(|(_, r)| self.matches(r, &needle, cx))
            .map(|(i, _)| i)
            .collect()
    }

    /// Rows hidden by the filter are unticked so bulk actions only touch what is shown.
    fn untick_hidden(&mut self, cx: &mut Context<Self>) {
        let visible: HashSet<usize> = self.visible(cx).into_iter().collect();
        self.library.update(cx, |l, cx| {
            for (i, r) in l.rows.iter_mut().enumerate() {
                if !visible.contains(&i) {
                    r.checked = false;
                }
            }
            cx.notify();
        });
    }

    fn checked_keys(&self, cx: &gpui::App) -> Vec<SongKey> {
        self.library
            .read(cx)
            .rows
            .iter()
            .filter(|r| r.checked)
            .map(|r| r.item.key())
            .collect()
    }

    fn set_all(&mut self, value: bool, cx: &mut Context<Self>) {
        let visible: HashSet<usize> = self.visible(cx).into_iter().collect();
        self.library.update(cx, |l, cx| {
            for (i, r) in l.rows.iter_mut().enumerate() {
                r.checked = value && visible.contains(&i);
            }
            cx.notify();
        });
    }

    fn save_keys(&mut self, keys: Vec<SongKey>, window: &mut Window, cx: &mut Context<Self>) {
        if keys.is_empty() {
            self.shell.info(t("Status.Batch.NoSaveSelection"), cx);
            return;
        }
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let library = self.library.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Some(folder) = widgets::ensure_output_folder(cx).await else {
                this.update(cx, |this, cx| {
                    this.busy = false;
                    cx.notify();
                })
                .ok();
                return;
            };
            let (mut ok, mut skipped) = (0usize, 0usize);
            for key in keys {
                let Some(item) = library.read_with(cx, |l, _| l.find(&key).map(|r| r.item.clone()))
                else {
                    continue;
                };
                let eng = this.update(cx, |_, cx| engine(cx)).ok();
                let Some(eng) = eng else { return };
                let f = folder.clone();
                let r = io(async move { eng.save_song(&item, &f, None).await }).await;
                let state = match r {
                    Ok(_) => {
                        ok += 1;
                        RowState::Saved
                    }
                    Err(e @ (Error::PureMusicSkipped | Error::LyricNotExist)) => {
                        skipped += 1;
                        RowState::Skipped(error_message(&e))
                    }
                    Err(e) => RowState::Failed(error_message(&e)),
                };
                library.update(cx, |l, cx| l.set_state(&key, state, cx));
            }
            this.update(cx, |this, cx| {
                this.busy = false;
                this.shell.toast(
                    tf(
                        "Error.SAVE_COMPLETE",
                        &[&ok.to_string(), &skipped.to_string()],
                    ),
                    Tone::Success,
                    cx,
                );
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn remove_selected(&mut self, cx: &mut Context<Self>) {
        let keys: HashSet<SongKey> = self.checked_keys(cx).into_iter().collect();
        if keys.is_empty() {
            self.shell.info(t("Status.Batch.NoDeleteSelection"), cx);
            return;
        }
        let library = self.library.clone();
        let shell = self.shell.clone();
        let n = keys.len();
        self.shell.confirm(
            DialogSpec {
                title: t("Batch.Remove.Title").into(),
                body: tf("Batch.Remove.Message", &[&n.to_string()]).into(),
                confirm: t("Batch.RemoveSelected").into(),
                danger: true,
                on_confirm: Rc::new(move |_, cx| {
                    let disk = engine(cx).disk();
                    for (p, id) in &keys {
                        disk.delete(p, id);
                    }
                    library.update(cx, |l, cx| l.remove(&keys, cx));
                    shell.info(tf("Status.Batch.DeleteComplete", &[&n.to_string()]), cx);
                }),
            },
            cx,
        );
    }

    fn stat(
        &self,
        label: String,
        value: usize,
        icon: &'static str,
        tone: Tone,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let c = md(cx).c;
        let (bg, fg) = tone_colors(tone, cx);
        card(CardKind::Filled, cx)
            .bg(c.surface_container_low)
            .flex_1()
            .min_w(px(140.))
            .p(px(16.))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .size(px(40.))
                    .rounded_full()
                    .bg(bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(icon).size(px(22.)).color(fg)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .typo(Type::HeadlineSmall)
                            .text_color(c.on_surface)
                            .child(value.to_string()),
                    )
                    .child(
                        div()
                            .typo(Type::BodySmall)
                            .text_color(c.on_surface_variant)
                            .child(label),
                    ),
            )
    }

    fn render_row(&self, ix: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let c = md(cx).c;
        let s = &row.item.song;
        let key = row.item.key();
        let checked = row.checked;
        let (status, tone, detail) = match &row.state {
            RowState::Ready => (t("Status.Batch.Ready"), Tone::Info, None),
            RowState::Saved => (t("Status.Batch.Saved"), Tone::Success, None),
            RowState::Failed(e) => (t("Batch.Stat.Failed"), Tone::Error, Some(e.clone())),
            RowState::Skipped(e) => (t("Status.Batch.Skipped"), Tone::Warning, Some(e.clone())),
        };
        let lyric_tone = if row.item.lyrics.is_empty() {
            Some(t("Search.Lamp.Empty"))
        } else {
            None
        };
        let col = |w: f32, e: AnyElement| {
            div()
                .flex()
                .items_center()
                .flex_grow(w)
                .flex_basis(px(0.))
                .min_w_0()
                .overflow_hidden()
                .child(e)
                .into_any_element()
        };
        let k1 = key.clone();
        let k2 = key.clone();
        let item = row.item.clone();
        div()
            .id(("batch-row", ix))
            .w_full()
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(52.))
            .px(px(12.))
            .typo(Type::BodyMedium)
            .text_color(c.on_surface)
            .border_b_1()
            .border_color(c.outline_variant.opacity(0.5))
            .when(checked, |d| d.bg(c.secondary_container.opacity(0.5)))
            .hover(move |st| st.bg(c.on_surface.opacity(0.05)))
            .child(
                Checkbox::new(("batch-ck", ix), checked).on_change(cx.listener(
                    move |this, v: &bool, _, cx| {
                        let k = k1.clone();
                        let v = *v;
                        this.library.update(cx, |l, cx| {
                            if let Some(r) = l.rows.iter_mut().find(|r| r.item.key() == k) {
                                r.checked = v;
                            }
                            cx.notify();
                        });
                    },
                )),
            )
            .child(col(
                80.,
                badge(provider_name(&s.provider, cx), Tone::Info, cx).into_any_element(),
            ))
            .child(col(
                110.,
                div()
                    .font_family("monospace")
                    .typo(Type::BodySmall)
                    .text_color(c.on_surface_variant)
                    .child(s.display_id.clone())
                    .into_any_element(),
            ))
            .child(col(200., s.name.clone().into_any_element()))
            .child(col(140., s.artists.join(", ").into_any_element()))
            .child(col(140., s.album.clone().into_any_element()))
            .child(col(
                130.,
                div()
                    .id(("batch-st", ix))
                    .flex()
                    .gap(px(4.))
                    .child(badge(status, tone, cx))
                    .when_some(lyric_tone, |d, l| d.child(badge(l, Tone::Warning, cx)))
                    .when_some(detail.clone(), |d, e| {
                        d.tooltip(move |w, cx| crate::md::tooltip::Tooltip::text(e.clone(), w, cx))
                    })
                    .into_any_element(),
            ))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .child(
                        IconButton::new(("batch-save", ix), "save")
                            .small()
                            .tooltip(t("Batch.SaveRow"))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.save_keys(vec![k2.clone()], w, cx)
                            })),
                    )
                    .child(
                        IconButton::new(("batch-view", ix), "visibility")
                            .small()
                            .tooltip(t("UI.ViewDetails"))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.shell.show_song(item.clone(), w, cx);
                                this.shell.info(t("Status.Main.DetailsFromCache"), cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for BatchPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = md(cx).c;
        let lib = self.library.read(cx);
        let total = lib.rows.len();
        let with_lyrics = lib
            .rows
            .iter()
            .filter(|r| !r.item.lyrics.is_empty())
            .count();
        let saved = lib
            .rows
            .iter()
            .filter(|r| r.state == RowState::Saved)
            .count();
        let failed = lib
            .rows
            .iter()
            .filter(|r| matches!(r.state, RowState::Failed(_)))
            .count();
        let checked = lib.rows.iter().filter(|r| r.checked).count();
        let query = lib.query.clone();
        let visible = self.visible(cx);
        let shown = visible.len();
        let all_checked = shown > 0
            && visible
                .iter()
                .all(|i| self.library.read(cx).rows[*i].checked);

        let header_cell = |w: f32, s: String| {
            div()
                .flex_grow(w)
                .flex_basis(px(0.))
                .min_w_0()
                .truncate()
                .child(s)
                .into_any_element()
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(48.))
            .px(px(12.))
            .typo(Type::TitleSmall)
            .text_color(c.on_surface_variant)
            .bg(c.surface_container_low)
            .child(
                Checkbox::new("batch-all", all_checked)
                    .on_change(cx.listener(|this, v: &bool, _, cx| this.set_all(*v, cx))),
            )
            .child(header_cell(80., t("UI.SongSource")))
            .child(header_cell(110., t("UI.SongId")))
            .child(header_cell(200., t("UI.SongName")))
            .child(header_cell(140., t("UI.BlurGrid.Artist")))
            .child(header_cell(140., t("UI.BlurGrid.Album")))
            .child(header_cell(130., t("UI.Extra01")))
            .child(div().w(px(64.)).flex_none().child(t("Batch.Actions")));

        let list = uniform_list(
            "batch-list",
            shown,
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                let rows: Vec<(usize, Row)> = {
                    let lib = this.library.read(cx);
                    range
                        .filter_map(|i| {
                            visible
                                .get(i)
                                .and_then(|ix| lib.rows.get(*ix).map(|r| (*ix, r.clone())))
                        })
                        .collect()
                };
                rows.into_iter()
                    .map(|(ix, r)| this.render_row(ix, &r, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .flex_1();

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(16.))
                    .child(
                        page_header(t("Nav.Batch"), Some(t("Batch.Description").into()), cx)
                            .flex_1(),
                    )
                    .when(!query.is_empty(), |d| {
                        d.child(badge(
                            format!("{}: {}", t("Batch.InputSource"), query),
                            Tone::Neutral,
                            cx,
                        ))
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(12.))
                    .child(self.stat(
                        t("Batch.Stat.Total"),
                        total,
                        "library_music",
                        Tone::Info,
                        cx,
                    ))
                    .child(self.stat(
                        t("Batch.Stat.WithLyrics"),
                        with_lyrics,
                        "lyrics",
                        Tone::Neutral,
                        cx,
                    ))
                    .child(self.stat(t("Batch.Stat.Saved"), saved, "task_alt", Tone::Success, cx))
                    .child(self.stat(t("Batch.Stat.Failed"), failed, "error", Tone::Error, cx)),
            )
            .child(if total == 0 {
                card(CardKind::Outlined, cx)
                    .flex_1()
                    .child(empty_state(
                        "download",
                        t("Batch.EmptyTitle"),
                        t("Batch.EmptyDescription"),
                        cx,
                    ))
                    .into_any_element()
            } else {
                card(CardKind::Outlined, cx)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .p(px(12.))
                            .child(
                                div().w(px(360.)).child(
                                    Input::new(&self.filter)
                                        .prefix(Icon::new("filter_list").size(px(18.)))
                                        .cleanable(true),
                                ),
                            )
                            .child(
                                div()
                                    .typo(Type::BodySmall)
                                    .text_color(c.on_surface_variant)
                                    .child(tf(
                                        "Batch.Showing",
                                        &[&shown.to_string(), &total.to_string()],
                                    )),
                            ),
                    )
                    .child(header)
                    .child(list)
                    .into_any_element()
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .typo(Type::BodyMedium)
                            .text_color(c.on_surface_variant)
                            .child(format!("{} {checked}", t("Table.Selected"))),
                    )
                    .child(div().flex_1())
                    .when(self.busy, |d| {
                        d.child(div().w(px(160.)).child(linear_progress(None, cx)))
                    })
                    .child(
                        Button::new("batch-remove", t("Batch.RemoveSelected"))
                            .outlined()
                            .icon("delete")
                            .disabled(checked == 0)
                            .on_click(cx.listener(|this, _, _, cx| this.remove_selected(cx))),
                    )
                    .child(
                        Button::new("batch-save-all", t("Batch.SaveSelected"))
                            .icon("save")
                            .disabled(checked == 0 || self.busy)
                            .on_click(cx.listener(|this, _, w, cx| {
                                let keys = this.checked_keys(cx);
                                this.save_keys(keys, w, cx)
                            })),
                    ),
            )
    }
}
