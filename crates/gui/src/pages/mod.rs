//! The pages of the application.

pub mod batch;
pub mod convert;
pub mod local;
pub mod search;
pub mod settings;

use gpui::prelude::*;
use gpui::{App, SharedString, div, px};

use crate::md::{Type, TypeExt, md};

/// Page header: headline and supporting text.
pub fn page_header(
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    cx: &App,
) -> gpui::Div {
    let c = md(cx).c;
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .typo(Type::HeadlineSmall)
                .text_color(c.on_surface)
                .child(title.into()),
        )
        .when_some(description, |d, s| {
            d.child(
                div()
                    .typo(Type::BodyMedium)
                    .text_color(c.on_surface_variant)
                    .child(s),
            )
        })
}
