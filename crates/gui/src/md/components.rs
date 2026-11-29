//! Material Design 3 components built from GPUI primitives.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, Hsla, Pixels, SharedString, Window, div, px, relative,
    svg,
};

use super::theme::{Type, TypeExt, blend, md, shape};

pub type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

// ----- icon ------------------------------------------------------------------------------------------------

/// A Material Symbols icon from `assets/icons/<name>.svg`.
#[derive(IntoElement)]
pub struct Icon {
    name: SharedString,
    size: Pixels,
    color: Option<Hsla>,
}

impl Icon {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            size: px(20.),
            color: None,
        }
    }
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }
    pub fn color(mut self, c: Hsla) -> Self {
        self.color = Some(c);
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self.color.unwrap_or(md(cx).c.on_surface_variant);
        svg()
            .path(format!("icons/{}.svg", self.name))
            .size(self.size)
            .flex_none()
            .text_color(color)
    }
}

// ----- buttons ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Filled,
    Tonal,
    Outlined,
    Text,
    Elevated,
    Danger,
}

/// MD3 common button (40dp high, full corner radius).
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    icon: Option<SharedString>,
    kind: ButtonKind,
    disabled: bool,
    compact: bool,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            kind: ButtonKind::Filled,
            disabled: false,
            compact: false,
            tooltip: None,
            on_click: None,
        }
    }
    pub fn kind(mut self, k: ButtonKind) -> Self {
        self.kind = k;
        self
    }
    pub fn filled(self) -> Self {
        self.kind(ButtonKind::Filled)
    }
    pub fn tonal(self) -> Self {
        self.kind(ButtonKind::Tonal)
    }
    pub fn outlined(self) -> Self {
        self.kind(ButtonKind::Outlined)
    }
    pub fn text(self) -> Self {
        self.kind(ButtonKind::Text)
    }
    pub fn danger(self) -> Self {
        self.kind(ButtonKind::Danger)
    }
    pub fn icon(mut self, icon: impl Into<SharedString>) -> Self {
        self.icon = Some(icon.into());
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.disabled = d;
        self
    }
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }
    pub fn tooltip(mut self, t: impl Into<SharedString>) -> Self {
        self.tooltip = Some(t.into());
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = md(cx).c;
        let (bg, fg, border) = match self.kind {
            ButtonKind::Filled => (Some(c.primary), c.on_primary, None),
            ButtonKind::Tonal => (Some(c.secondary_container), c.on_secondary_container, None),
            ButtonKind::Outlined => (None, c.primary, Some(c.outline)),
            ButtonKind::Text => (None, c.primary, None),
            ButtonKind::Elevated => (Some(c.surface_container_low), c.primary, None),
            ButtonKind::Danger => (Some(c.error), c.on_error, None),
        };
        let base = bg.unwrap_or(c.surface.opacity(0.));
        let disabled = self.disabled;
        let (fg, base, border) = if disabled {
            (
                c.on_surface.opacity(0.38),
                if bg.is_some() {
                    c.on_surface.opacity(0.12)
                } else {
                    base
                },
                border.map(|_| c.on_surface.opacity(0.12)),
            )
        } else {
            (fg, base, border)
        };
        let hover = if bg.is_some() {
            blend(base, fg, 0.08)
        } else {
            fg.opacity(0.08)
        };
        let pressed = if bg.is_some() {
            blend(base, fg, 0.12)
        } else {
            fg.opacity(0.12)
        };
        let has_icon = self.icon.is_some();
        let el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .h(if self.compact { px(32.) } else { px(40.) })
            .pl(if has_icon { px(16.) } else { px(24.) })
            .pr(px(if self.compact { 16. } else { 24. }))
            .rounded_full()
            .bg(base)
            .text_color(fg)
            .typo(Type::LabelLarge)
            .whitespace_nowrap()
            .when_some(border, |d, b| d.border_1().border_color(b))
            .when(self.kind == ButtonKind::Elevated && !disabled, |d| {
                d.shadow_sm()
            })
            .when_some(self.icon, |d, i| {
                d.child(Icon::new(i).size(px(18.)).color(fg))
            })
            .child(self.label);
        if disabled {
            return el.cursor_default().into_any_element();
        }
        el.cursor_pointer()
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(pressed))
            .when_some(self.tooltip, |d, t| {
                d.tooltip(move |w, cx| super::tooltip::Tooltip::text(t.clone(), w, cx))
            })
            .when_some(self.on_click, |d, f| {
                d.on_click(move |e, w, cx| f(e, w, cx))
            })
            .into_any_element()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum IconButtonKind {
    Standard,
    Filled,
    Tonal,
    Outlined,
}

/// MD3 icon button (40dp target).
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: SharedString,
    kind: IconButtonKind,
    selected: bool,
    disabled: bool,
    size: Pixels,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon: icon.into(),
            kind: IconButtonKind::Standard,
            selected: false,
            disabled: false,
            size: px(40.),
            tooltip: None,
            on_click: None,
        }
    }
    pub fn kind(mut self, k: IconButtonKind) -> Self {
        self.kind = k;
        self
    }
    pub fn selected(mut self, s: bool) -> Self {
        self.selected = s;
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.disabled = d;
        self
    }
    pub fn small(mut self) -> Self {
        self.size = px(32.);
        self
    }
    pub fn tooltip(mut self, t: impl Into<SharedString>) -> Self {
        self.tooltip = Some(t.into());
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = md(cx).c;
        let (bg, fg, border) = match (self.kind, self.selected) {
            (IconButtonKind::Standard, false) => (None, c.on_surface_variant, None),
            (IconButtonKind::Standard, true) => (None, c.primary, None),
            (IconButtonKind::Filled, _) => (Some(c.primary), c.on_primary, None),
            (IconButtonKind::Tonal, _) => {
                (Some(c.secondary_container), c.on_secondary_container, None)
            }
            (IconButtonKind::Outlined, false) => (None, c.on_surface_variant, Some(c.outline)),
            (IconButtonKind::Outlined, true) => {
                (Some(c.inverse_surface), c.inverse_on_surface, None)
            }
        };
        let fg = if self.disabled {
            c.on_surface.opacity(0.38)
        } else {
            fg
        };
        let base = bg.unwrap_or(c.surface.opacity(0.));
        let hover = if bg.is_some() {
            blend(base, fg, 0.08)
        } else {
            fg.opacity(0.08)
        };
        let pressed = if bg.is_some() {
            blend(base, fg, 0.12)
        } else {
            fg.opacity(0.12)
        };
        let icon_size = if self.size < px(36.) {
            px(18.)
        } else {
            px(22.)
        };
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(self.size)
            .rounded_full()
            .bg(base)
            .when_some(border, |d, b| d.border_1().border_color(b))
            .child(Icon::new(self.icon).size(icon_size).color(fg))
            .when(!self.disabled, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .active(move |s| s.bg(pressed))
                    .when_some(self.on_click, |d, f| {
                        d.on_click(move |e, w, cx| f(e, w, cx))
                    })
            })
            .when_some(self.tooltip, |d, t| {
                d.tooltip(move |w, cx| super::tooltip::Tooltip::text(t.clone(), w, cx))
            })
    }
}

/// MD3 extended FAB (56dp, primary container).
#[derive(IntoElement)]
pub struct Fab {
    id: ElementId,
    icon: SharedString,
    label: SharedString,
    disabled: bool,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl Fab {
    pub fn new(
        id: impl Into<ElementId>,
        icon: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon: icon.into(),
            label: label.into(),
            disabled: false,
            tooltip: None,
            on_click: None,
        }
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.disabled = d;
        self
    }
    pub fn tooltip(mut self, t: impl Into<SharedString>) -> Self {
        self.tooltip = Some(t.into());
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Fab {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = md(cx).c;
        let (bg, fg) = if self.disabled {
            (c.on_surface.opacity(0.12), c.on_surface.opacity(0.38))
        } else {
            (c.primary_container, c.on_primary_container)
        };
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .h(px(56.))
            .px(px(20.))
            .rounded(shape::L)
            .bg(bg)
            .text_color(fg)
            .typo(Type::LabelLarge)
            .when(!self.disabled, |d| d.shadow_md())
            .child(Icon::new(self.icon).size(px(24.)).color(fg))
            .child(self.label)
            .when(!self.disabled, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(blend(bg, fg, 0.08)))
                    .active(move |s| s.bg(blend(bg, fg, 0.12)))
                    .when_some(self.on_click, |d, f| {
                        d.on_click(move |e, w, cx| f(e, w, cx))
                    })
            })
            .when_some(self.tooltip, |d, t| {
                d.tooltip(move |w, cx| super::tooltip::Tooltip::text(t.clone(), w, cx))
            })
    }
}

// ----- selection controls ----------------------------------------------------------------------------------

pub type IndexHandler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;
pub type BoolHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// MD3 segmented button: a single-select row of outlined segments.
#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    items: Vec<(SharedString, bool)>,
    selected: usize,
    on_change: Option<IndexHandler>,
}

impl Segmented {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            items: Vec::new(),
            selected: 0,
            on_change: None,
        }
    }
    /// Adds a segment; disabled segments cannot be chosen.
    pub fn item(mut self, label: impl Into<SharedString>, enabled: bool) -> Self {
        self.items.push((label.into(), enabled));
        self
    }
    pub fn selected(mut self, i: usize) -> Self {
        self.selected = i;
        self
    }
    pub fn on_change(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = md(cx).c;
        let n = self.items.len();
        let id = self.id.clone();
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .h(px(40.))
            .rounded_full()
            .border_1()
            .border_color(c.outline)
            .overflow_hidden()
            .children(
                self.items
                    .into_iter()
                    .enumerate()
                    .map(|(i, (label, enabled))| {
                        let sel = i == self.selected;
                        let fg = if !enabled {
                            c.on_surface.opacity(0.38)
                        } else if sel {
                            c.on_secondary_container
                        } else {
                            c.on_surface
                        };
                        let bg = if sel {
                            c.secondary_container
                        } else {
                            c.surface.opacity(0.)
                        };
                        let on_change = self.on_change.clone();
                        div()
                            .id(SharedString::from(format!("{id:?}-{i}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(6.))
                            .h_full()
                            .px(px(14.))
                            .min_w(px(64.))
                            .bg(bg)
                            .text_color(fg)
                            .typo(Type::LabelLarge)
                            .whitespace_nowrap()
                            .when(i + 1 < n, |d| d.border_r_1().border_color(c.outline))
                            .when(i == 0, |d| d.rounded_l_full())
                            .when(i + 1 == n, |d| d.rounded_r_full())
                            .when(sel, |d| d.child(Icon::new("check").size(px(18.)).color(fg)))
                            .child(label)
                            .when(enabled && !sel, |d| {
                                d.cursor_pointer()
                                    .hover(move |s| s.bg(c.on_surface.opacity(0.08)))
                                    .when_some(on_change, |d, f| {
                                        d.on_click(move |_, w, cx| f(&i, w, cx))
                                    })
                            })
                    }),
            )
    }
}

/// MD3 switch.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    checked: bool,
    disabled: bool,
    on_change: Option<BoolHandler>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self {
            id: id.into(),
            checked,
            disabled: false,
            on_change: None,
        }
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.disabled = d;
        self
    }
    pub fn on_change(mut self, f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = md(cx).c;
        let on = self.checked;
        let (track, border, thumb, thumb_size) = if on {
            (c.primary, c.primary, c.on_primary, px(24.))
        } else {
            (c.surface_container_highest, c.outline, c.outline, px(16.))
        };
        let opacity = if self.disabled { 0.38 } else { 1.0 };
        let next = !on;
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .w(px(52.))
            .h(px(32.))
            .rounded_full()
            .bg(track)
            .border_2()
            .border_color(border)
            .opacity(opacity)
            .when(on, |d| d.justify_end())
            .px(if on { px(2.) } else { px(6.) })
            .child(
                div()
                    .size(thumb_size)
                    .rounded_full()
                    .bg(thumb)
                    .when(on, |d| {
                        d.child(
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new("check")
                                        .size(px(16.))
                                        .color(c.on_primary_container),
                                ),
                        )
                    }),
            )
            .when(!self.disabled, |d| {
                d.cursor_pointer().when_some(self.on_change, |d, f| {
                    d.on_click(move |_, w, cx| f(&next, w, cx))
                })
            })
    }
}

/// MD3 checkbox with an optional label (the whole row is clickable).
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    checked: bool,
    label: Option<SharedString>,
    disabled: bool,
    on_change: Option<BoolHandler>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self {
            id: id.into(),
            checked,
            label: None,
            disabled: false,
            on_change: None,
        }
    }
    pub fn label(mut self, l: impl Into<SharedString>) -> Self {
        self.label = Some(l.into());
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.disabled = d;
        self
    }
    pub fn on_change(mut self, f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = md(cx).c;
        let on = self.checked;
        let box_el = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(18.))
            .rounded(px(2.))
            .when(on, |d| {
                d.bg(c.primary)
                    .child(Icon::new("check").size(px(16.)).color(c.on_primary))
            })
            .when(!on, |d| d.border_2().border_color(c.on_surface_variant));
        let next = !on;
        div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(px(4.))
            .opacity(if self.disabled { 0.38 } else { 1.0 })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(36.))
                    .rounded_full()
                    .when(!self.disabled, |d| {
                        d.hover(move |s| s.bg(c.on_surface.opacity(0.08)))
                    })
                    .child(box_el),
            )
            .when_some(self.label, |d, l| {
                d.child(
                    div()
                        .typo(Type::BodyMedium)
                        .text_color(c.on_surface)
                        .child(l),
                )
            })
            .when(!self.disabled, |d| {
                d.cursor_pointer().when_some(self.on_change, |d, f| {
                    d.on_click(move |_, w, cx| f(&next, w, cx))
                })
            })
    }
}

/// MD3 filter / assist chip (32dp).
#[derive(IntoElement)]
pub struct Chip {
    id: ElementId,
    label: SharedString,
    icon: Option<SharedString>,
    selected: bool,
    color: Option<(Hsla, Hsla)>,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl Chip {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            selected: false,
            color: None,
            tooltip: None,
            on_click: None,
        }
    }
    pub fn icon(mut self, i: impl Into<SharedString>) -> Self {
        self.icon = Some(i.into());
        self
    }
    pub fn selected(mut self, s: bool) -> Self {
        self.selected = s;
        self
    }
    /// Custom container / content colors (status chips).
    pub fn colors(mut self, bg: Hsla, fg: Hsla) -> Self {
        self.color = Some((bg, fg));
        self
    }
    pub fn tooltip(mut self, t: impl Into<SharedString>) -> Self {
        self.tooltip = Some(t.into());
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Chip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = md(cx).c;
        let (bg, fg, border) = match (self.color, self.selected) {
            (Some((bg, fg)), _) => (bg, fg, None),
            (None, true) => (c.secondary_container, c.on_secondary_container, None),
            (None, false) => (c.surface.opacity(0.), c.on_surface_variant, Some(c.outline)),
        };
        let clickable = self.on_click.is_some();
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(32.))
            .px(px(12.))
            .rounded(shape::S)
            .bg(bg)
            .text_color(fg)
            .typo(Type::LabelLarge)
            .whitespace_nowrap()
            .when_some(border, |d, b| d.border_1().border_color(b))
            .when(self.selected && self.icon.is_none(), |d| {
                d.child(Icon::new("check").size(px(18.)).color(fg))
            })
            .when_some(self.icon, |d, i| {
                d.child(Icon::new(i).size(px(18.)).color(fg))
            })
            .child(self.label)
            .when(clickable, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(blend(bg, fg, 0.08)))
                    .when_some(self.on_click, |d, f| {
                        d.on_click(move |e, w, cx| f(e, w, cx))
                    })
            })
            .when_some(self.tooltip, |d, t| {
                d.tooltip(move |w, cx| super::tooltip::Tooltip::text(t.clone(), w, cx))
            })
    }
}

/// Tone of a badge / status chip.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Neutral,
    Info,
    Success,
    Warning,
    Error,
}

pub fn tone_colors(t: Tone, cx: &App) -> (Hsla, Hsla) {
    let c = md(cx).c;
    match t {
        Tone::Neutral => (c.surface_container_highest, c.on_surface_variant),
        Tone::Info => (c.primary_container, c.on_primary_container),
        Tone::Success => (c.success_container, c.on_success_container),
        Tone::Warning => (c.warning_container, c.on_warning_container),
        Tone::Error => (c.error_container, c.on_error_container),
    }
}

/// Small status label.
pub fn badge(text: impl Into<SharedString>, tone: Tone, cx: &App) -> gpui::Div {
    let (bg, fg) = tone_colors(tone, cx);
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(22.))
        .px(px(8.))
        .rounded(shape::XS)
        .bg(bg)
        .text_color(fg)
        .typo(Type::LabelMedium)
        .whitespace_nowrap()
        .child(text.into())
}

/// Count badge (navigation).
pub fn count_badge(n: usize, cx: &App) -> gpui::Div {
    let c = md(cx).c;
    div()
        .flex()
        .items_center()
        .justify_center()
        .min_w(px(16.))
        .h(px(16.))
        .px(px(4.))
        .rounded_full()
        .bg(c.error)
        .text_color(c.on_error)
        .typo(Type::LabelSmall)
        .child(if n > 999 {
            "999+".to_string()
        } else {
            n.to_string()
        })
}

// ----- containers ------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub enum CardKind {
    Elevated,
    Filled,
    Outlined,
}

pub fn card(kind: CardKind, cx: &App) -> gpui::Div {
    let c = md(cx).c;
    let d = div().rounded(shape::M).overflow_hidden();
    match kind {
        CardKind::Elevated => d.bg(c.surface_container_low).shadow_sm(),
        CardKind::Filled => d.bg(c.surface_container_highest),
        CardKind::Outlined => d.bg(c.surface).border_1().border_color(c.outline_variant),
    }
}

pub fn divider(cx: &App) -> gpui::Div {
    div()
        .h(px(1.))
        .w_full()
        .flex_none()
        .bg(md(cx).c.outline_variant)
}

/// Linear progress indicator; `None` shows an indeterminate bar.
pub fn linear_progress(value: Option<f32>, cx: &App) -> gpui::Div {
    let c = md(cx).c;
    let v = value.unwrap_or(0.35).clamp(0., 1.);
    div()
        .h(px(4.))
        .w_full()
        .rounded_full()
        .bg(c.secondary_container)
        .overflow_hidden()
        .child(div().h_full().w(relative(v)).rounded_full().bg(c.primary))
}

/// Empty state: icon, headline and supporting text.
pub fn empty_state(
    icon: &str,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    cx: &App,
) -> gpui::Div {
    let c = md(cx).c;
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.))
        .p(px(24.))
        .child(
            div()
                .size(px(72.))
                .rounded_full()
                .bg(c.secondary_container)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(icon.to_owned())
                        .size(px(36.))
                        .color(c.on_secondary_container),
                ),
        )
        .child(
            div()
                .typo(Type::TitleMedium)
                .text_color(c.on_surface)
                .child(title.into()),
        )
        .child(
            div()
                .max_w(px(460.))
                .text_center()
                .typo(Type::BodyMedium)
                .text_color(c.on_surface_variant)
                .child(body.into()),
        )
}

/// Section heading inside a page (title small, primary).
pub fn section_title(text: impl Into<SharedString>, cx: &App) -> gpui::Div {
    div()
        .typo(Type::TitleSmall)
        .text_color(md(cx).c.primary)
        .child(text.into())
}

/// A settings row: headline + supporting text on the left, a control on the right.
pub fn setting_row(
    title: impl Into<SharedString>,
    supporting: Option<SharedString>,
    control: impl IntoElement,
    cx: &App,
) -> gpui::Div {
    let c = md(cx).c;
    div()
        .flex()
        .items_center()
        .gap(px(16.))
        .min_h(px(56.))
        .px(px(16.))
        .py(px(8.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .typo(Type::BodyLarge)
                        .text_color(c.on_surface)
                        .child(title.into()),
                )
                .when_some(supporting, |d, s| {
                    d.child(
                        div()
                            .typo(Type::BodyMedium)
                            .text_color(c.on_surface_variant)
                            .child(s),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .child(control),
        )
}

/// A labelled form field (label above the control, MD3 body small label).
pub fn field(label: impl Into<SharedString>, control: impl IntoElement, cx: &App) -> gpui::Div {
    let c = md(cx).c;
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .typo(Type::BodySmall)
                .text_color(c.on_surface_variant)
                .child(label.into()),
        )
        .child(control)
}

pub fn any(e: impl IntoElement) -> AnyElement {
    e.into_any_element()
}
