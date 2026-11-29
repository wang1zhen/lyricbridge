//! LRC ↔ SRT conversion with a live result.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{Context, Entity, Subscription, Window, div, px};
use gpui_component::input::{Editor, EditorState, InputEvent};
use lyricbridge_core::i18n::{error_message, t, tf};
use lyricbridge_core::lyric::srt;
use lyricbridge_core::model::OutputFormat;

use crate::app::Shell;
use crate::md::*;
use crate::pages::page_header;
use crate::runtime::engine;
use crate::widgets::{self, copy};

pub struct ConvertPage {
    shell: Shell,
    input: Entity<EditorState>,
    output: Entity<EditorState>,
    from: OutputFormat,
    to: OutputFormat,
    status: Option<Result<String, String>>,
    has_output: bool,
    rev: u64,
    _subs: Vec<Subscription>,
}

impl ConvertPage {
    pub fn new(shell: Shell, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let muted = md(cx).c.outline;
        let input = widgets::lyric_editor(muted, window, cx);
        input.update(cx, |e, cx| {
            e.set_placeholder(t("Convert.InputPlaceholder"), window, cx)
        });
        let output = widgets::lyric_editor(muted, window, cx);
        let subs = vec![
            cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.schedule(window, cx);
                }
            }),
        ];
        Self {
            shell,
            input,
            output,
            from: OutputFormat::Lrc,
            to: OutputFormat::Srt,
            status: None,
            has_output: false,
            rev: 0,
            _subs: subs,
        }
    }

    pub fn on_theme_changed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let color = md(cx).c.outline;
        for e in [&self.input, &self.output] {
            e.update(cx, |e, cx| {
                e.set_highlighter_factory(widgets::lrc_highlighter_factory(color), cx)
            });
        }
    }

    /// Converts about 200 ms after typing stops.
    fn schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rev += 1;
        let rev = self.rev;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            this.update_in(cx, |this, window, cx| {
                if this.rev == rev {
                    this.convert(window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn convert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        if text.trim().is_empty() {
            self.status = None;
            self.has_output = false;
            self.output.update(cx, |e, cx| e.set_value("", window, cx));
            cx.notify();
            return;
        }
        let s = engine(cx).settings();
        let r = srt::convert(
            &text,
            self.from,
            self.to,
            &s.lyrics.lrc_timestamp_format,
            &s.lyrics.srt_timestamp_format,
            s.lyrics.dot,
        );
        match r {
            Ok(out) => {
                self.status = Some(Ok(match (self.from, self.to) {
                    (a, b) if a == b => t("Status.Format.SameFormat"),
                    (OutputFormat::Lrc, _) => t("Status.Format.LrcToSrt"),
                    _ => t("Status.Format.SrtToLrc"),
                }));
                self.has_output = !out.is_empty();
                self.output.update(cx, |e, cx| e.set_value(out, window, cx));
            }
            Err(e) => self.status = Some(Err(tf("Status.Format.Failed", &[&error_message(&e)]))),
        }
        cx.notify();
    }

    fn swap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        std::mem::swap(&mut self.from, &mut self.to);
        let out = self.output.read(cx).value().to_string();
        if self.has_output {
            self.input.update(cx, |e, cx| e.set_value(out, window, cx));
        }
        self.shell.info(t("Status.Format.Swapped"), cx);
        self.convert(window, cx);
    }

    fn format_picker(
        &self,
        id: &'static str,
        value: OutputFormat,
        is_from: bool,
        cx: &mut Context<Self>,
    ) -> Segmented {
        Segmented::new(id)
            .item("LRC", true)
            .item("SRT", true)
            .selected(value.legacy_value() as usize)
            .on_change(cx.listener(move |this, i: &usize, window, cx| {
                let f = if *i == 1 {
                    OutputFormat::Srt
                } else {
                    OutputFormat::Lrc
                };
                if is_from {
                    this.from = f;
                } else {
                    this.to = f;
                }
                this.convert(window, cx);
            }))
    }
}

impl Render for ConvertPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = md(cx).c;
        let panel = |title: String,
                     body: gpui::AnyElement,
                     action: Option<gpui::AnyElement>,
                     cx: &mut Context<Self>| {
            card(CardKind::Outlined, cx)
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(260.))
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(52.))
                        .pl(px(16.))
                        .pr(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .typo(Type::TitleSmall)
                                .text_color(c.on_surface)
                                .child(title),
                        )
                        .children(action),
                )
                .child(divider(cx))
                .child(div().flex_1().min_h_0().child(body))
        };
        let output_body = if self.has_output {
            Editor::new(&self.output)
                .h_full()
                .bordered(false)
                .readonly(true)
                .into_any_element()
        } else {
            empty_state("swap_horiz", t("Convert.OutputEmpty"), "", cx).into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .child(page_header(
                t("Nav.Convert"),
                Some(t("Convert.Description").into()),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(field(
                        t("UI.InputFormat"),
                        self.format_picker("conv-from", self.from, true, cx),
                        cx,
                    ))
                    .child(
                        div().pt(px(18.)).child(
                            IconButton::new("conv-swap", "swap_horiz")
                                .kind(IconButtonKind::Tonal)
                                .tooltip(t("Convert.Swap"))
                                .on_click(cx.listener(|this, _, w, cx| this.swap(w, cx))),
                        ),
                    )
                    .child(field(
                        t("UI.OutputFormat2"),
                        self.format_picker("conv-to", self.to, false, cx),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(16.))
                    .child(panel(
                        t("Convert.Input"),
                        Editor::new(&self.input)
                            .h_full()
                            .bordered(false)
                            .into_any_element(),
                        None,
                        cx,
                    ))
                    .child(panel(
                        t("Convert.Output"),
                        output_body,
                        Some(
                            IconButton::new("conv-copy", "content_copy")
                                .tooltip(t("Convert.CopyOutput"))
                                .disabled(!self.has_output)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let text = this.output.read(cx).value().to_string();
                                    copy(text, cx);
                                    this.shell.info(t("Search.Copied"), cx);
                                }))
                                .into_any_element(),
                        ),
                        cx,
                    )),
            )
            .when_some(self.status.clone(), |d, s| {
                d.child(match s {
                    Ok(m) => div()
                        .typo(Type::BodySmall)
                        .text_color(c.on_surface_variant)
                        .child(m),
                    Err(e) => div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .p(px(12.))
                        .rounded(shape::S)
                        .bg(c.error_container)
                        .text_color(c.on_error_container)
                        .typo(Type::BodyMedium)
                        .child(Icon::new("error").size(px(20.)).color(c.on_error_container))
                        .child(e),
                })
            })
    }
}
