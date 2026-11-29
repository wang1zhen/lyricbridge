//! MD3 plain tooltip.

use gpui::prelude::*;
use gpui::{AnyView, App, Context, SharedString, Window, div, px};

use super::theme::{Type, TypeExt, md};

pub struct Tooltip {
    text: SharedString,
}

impl Tooltip {
    pub fn text(text: impl Into<SharedString>, _: &mut Window, cx: &mut App) -> AnyView {
        let text = text.into();
        cx.new(|_| Tooltip { text }).into()
    }
}

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = md(cx).c;
        div().pl(px(8.)).pt(px(10.)).child(
            div()
                .max_w(px(320.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(4.))
                .bg(c.inverse_surface)
                .text_color(c.inverse_on_surface)
                .typo(Type::BodySmall)
                .child(self.text.clone()),
        )
    }
}
