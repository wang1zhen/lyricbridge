//! Material Design 3 design system for GPUI: tokens and components.
//!
//! The module is a small component library; not every variant is used by the app yet.
#![allow(dead_code)]

pub mod components;
pub mod theme;
pub mod tooltip;

pub use components::*;
pub use theme::{MdTheme, Type, TypeExt, blend, md, shape};
