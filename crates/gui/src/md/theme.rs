//! Material Design 3 color scheme, typography and shape tokens.
//!
//! The scheme is generated from a seed color with `material-colors` (the official material-color-utilities
//! algorithm). It is also projected onto gpui-component's theme so the reused inputs, selects and the editor
//! match.

use gpui::{App, FontWeight, Global, Hsla, Pixels, Rgba, Styled, px};
use material_colors::color::Rgb;
use material_colors::scheme::Scheme;
use material_colors::theme::ThemeBuilder;

/// MD3 color roles plus success / warning roles generated the same way.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub primary: Hsla,
    pub on_primary: Hsla,
    pub primary_container: Hsla,
    pub on_primary_container: Hsla,
    pub secondary: Hsla,
    pub on_secondary: Hsla,
    pub secondary_container: Hsla,
    pub on_secondary_container: Hsla,
    pub tertiary: Hsla,
    pub tertiary_container: Hsla,
    pub on_tertiary_container: Hsla,
    pub error: Hsla,
    pub on_error: Hsla,
    pub error_container: Hsla,
    pub on_error_container: Hsla,
    pub surface: Hsla,
    pub surface_dim: Hsla,
    pub surface_bright: Hsla,
    pub surface_container_lowest: Hsla,
    pub surface_container_low: Hsla,
    pub surface_container: Hsla,
    pub surface_container_high: Hsla,
    pub surface_container_highest: Hsla,
    pub on_surface: Hsla,
    pub on_surface_variant: Hsla,
    pub outline: Hsla,
    pub outline_variant: Hsla,
    pub inverse_surface: Hsla,
    pub inverse_on_surface: Hsla,
    pub inverse_primary: Hsla,
    pub shadow: Hsla,
    pub scrim: Hsla,
    pub success: Hsla,
    pub on_success: Hsla,
    pub success_container: Hsla,
    pub on_success_container: Hsla,
    pub warning: Hsla,
    pub on_warning: Hsla,
    pub warning_container: Hsla,
    pub on_warning_container: Hsla,
}

fn hsla(c: Rgb) -> Hsla {
    Rgba {
        r: c.red as f32 / 255.0,
        g: c.green as f32 / 255.0,
        b: c.blue as f32 / 255.0,
        a: 1.0,
    }
    .into()
}

fn scheme(seed: Rgb, dark: bool) -> Scheme {
    let t = ThemeBuilder::with_source(seed).build();
    if dark {
        t.schemes.dark
    } else {
        t.schemes.light
    }
}

impl Palette {
    pub fn generate(seed: Rgb, dark: bool) -> Self {
        let s = scheme(seed, dark);
        let ok = scheme(Rgb::new(0x2e, 0x7d, 0x32), dark);
        let warn = scheme(Rgb::new(0xb2, 0x6a, 0x00), dark);
        Self {
            primary: hsla(s.primary),
            on_primary: hsla(s.on_primary),
            primary_container: hsla(s.primary_container),
            on_primary_container: hsla(s.on_primary_container),
            secondary: hsla(s.secondary),
            on_secondary: hsla(s.on_secondary),
            secondary_container: hsla(s.secondary_container),
            on_secondary_container: hsla(s.on_secondary_container),
            tertiary: hsla(s.tertiary),
            tertiary_container: hsla(s.tertiary_container),
            on_tertiary_container: hsla(s.on_tertiary_container),
            error: hsla(s.error),
            on_error: hsla(s.on_error),
            error_container: hsla(s.error_container),
            on_error_container: hsla(s.on_error_container),
            surface: hsla(s.surface),
            surface_dim: hsla(s.surface_dim),
            surface_bright: hsla(s.surface_bright),
            surface_container_lowest: hsla(s.surface_container_lowest),
            surface_container_low: hsla(s.surface_container_low),
            surface_container: hsla(s.surface_container),
            surface_container_high: hsla(s.surface_container_high),
            surface_container_highest: hsla(s.surface_container_highest),
            on_surface: hsla(s.on_surface),
            on_surface_variant: hsla(s.on_surface_variant),
            outline: hsla(s.outline),
            outline_variant: hsla(s.outline_variant),
            inverse_surface: hsla(s.inverse_surface),
            inverse_on_surface: hsla(s.inverse_on_surface),
            inverse_primary: hsla(s.inverse_primary),
            shadow: hsla(s.shadow),
            scrim: hsla(s.scrim),
            success: hsla(ok.primary),
            on_success: hsla(ok.on_primary),
            success_container: hsla(ok.primary_container),
            on_success_container: hsla(ok.on_primary_container),
            warning: hsla(warn.primary),
            on_warning: hsla(warn.on_primary),
            warning_container: hsla(warn.primary_container),
            on_warning_container: hsla(warn.on_primary_container),
        }
    }
}

/// Parses `#RRGGBB`; the MD3 baseline purple on error.
pub fn parse_seed(hex: &str) -> Rgb {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6
        && let Ok(v) = u32::from_str_radix(h, 16)
    {
        return Rgb::new((v >> 16) as u8, (v >> 8) as u8, v as u8);
    }
    Rgb::new(0x67, 0x50, 0xa4)
}

/// The active MD3 theme.
#[derive(Clone, Debug)]
pub struct MdTheme {
    pub c: Palette,
    pub dark: bool,
    pub seed: String,
}

impl Global for MdTheme {}

impl MdTheme {
    pub fn new(seed: &str, dark: bool) -> Self {
        Self {
            c: Palette::generate(parse_seed(seed), dark),
            dark,
            seed: seed.to_owned(),
        }
    }

    /// Installs the theme and projects it onto gpui-component.
    pub fn install(self, cx: &mut App) {
        use gpui_component::{Theme, ThemeMode};
        let c = self.c;
        Theme::change(
            if self.dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            None,
            cx,
        );
        {
            let t = Theme::global_mut(cx);
            let col = &mut t.colors;
            col.background = c.surface;
            col.foreground = c.on_surface;
            col.border = c.outline_variant;
            col.input = c.outline;
            col.ring = c.primary;
            col.caret = c.primary;
            col.selection = c.primary.opacity(0.28);
            col.primary = c.primary;
            col.primary_foreground = c.on_primary;
            col.primary_hover = blend(c.primary, c.on_primary, 0.08);
            col.primary_active = blend(c.primary, c.on_primary, 0.12);
            col.secondary = c.secondary_container;
            col.secondary_foreground = c.on_secondary_container;
            col.secondary_hover = blend(c.secondary_container, c.on_secondary_container, 0.08);
            col.secondary_active = blend(c.secondary_container, c.on_secondary_container, 0.12);
            col.accent = c.secondary_container;
            col.accent_foreground = c.on_secondary_container;
            col.muted = c.surface_container_high;
            col.muted_foreground = c.on_surface_variant;
            col.popover = c.surface_container;
            col.popover_foreground = c.on_surface;
            col.list = c.surface_container;
            col.list_hover = blend(c.surface_container, c.on_surface, 0.08);
            col.list_active = c.secondary_container;
            col.list_active_border = c.secondary_container;
            col.list_even = c.surface_container_low;
            col.list_head = c.surface_container;
            col.table = c.surface;
            col.table_head = c.surface_container;
            col.table_head_foreground = c.on_surface_variant;
            col.table_hover = blend(c.surface, c.on_surface, 0.06);
            col.table_active = c.secondary_container;
            col.table_even = c.surface_container_lowest;
            col.table_row_border = c.outline_variant;
            col.danger = c.error;
            col.danger_foreground = c.on_error;
            col.success = c.success;
            col.success_foreground = c.on_success;
            col.warning = c.warning;
            col.warning_foreground = c.on_warning;
            col.info = c.primary;
            col.info_foreground = c.on_primary;
            col.scrollbar = gpui::transparent_black();
            col.scrollbar_thumb = c.on_surface_variant.opacity(0.35);
            col.scrollbar_thumb_hover = c.on_surface_variant.opacity(0.55);
            col.switch = c.surface_container_highest;
            col.link = c.primary;
            col.overlay = c.scrim.opacity(0.32);
            col.title_bar = c.surface_container;
            col.title_bar_border = c.outline_variant;
            col.window_border = c.outline_variant;
            col.button = c.surface_container_low;
            col.button_foreground = c.primary;
            col.button_hover = blend(c.surface_container_low, c.primary, 0.08);
            col.button_primary = c.primary;
            col.button_primary_foreground = c.on_primary;
            col.button_primary_hover = blend(c.primary, c.on_primary, 0.08);
            t.radius = px(8.);
            t.radius_lg = px(16.);
            t.shadow = false;
        }
        Theme::sync_base(cx);
        cx.set_global(self);
    }
}

pub fn md(cx: &App) -> &MdTheme {
    cx.global::<MdTheme>()
}

/// Mixes `overlay` over `base` with weight `t` (state layers: hover 0.08, focus / pressed 0.10–0.12).
pub fn blend(base: Hsla, overlay: Hsla, t: f32) -> Hsla {
    let a = base.to_rgb();
    let b = overlay.to_rgb();
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a,
    }
    .into()
}

/// Corner radii of the MD3 shape scale.
pub mod shape {
    use gpui::{Pixels, px};
    pub const XS: Pixels = px(4.);
    pub const S: Pixels = px(8.);
    pub const M: Pixels = px(12.);
    pub const L: Pixels = px(16.);
    pub const XL: Pixels = px(28.);
}

/// MD3 type scale.
#[derive(Clone, Copy)]
pub enum Type {
    HeadlineSmall,
    TitleLarge,
    TitleMedium,
    TitleSmall,
    BodyLarge,
    BodyMedium,
    BodySmall,
    LabelLarge,
    LabelMedium,
    LabelSmall,
}

impl Type {
    fn spec(self) -> (Pixels, Pixels, FontWeight) {
        match self {
            Type::HeadlineSmall => (px(24.), px(32.), FontWeight::NORMAL),
            Type::TitleLarge => (px(22.), px(28.), FontWeight::NORMAL),
            Type::TitleMedium => (px(16.), px(24.), FontWeight::MEDIUM),
            Type::TitleSmall => (px(14.), px(20.), FontWeight::MEDIUM),
            Type::BodyLarge => (px(16.), px(24.), FontWeight::NORMAL),
            Type::BodyMedium => (px(14.), px(20.), FontWeight::NORMAL),
            Type::BodySmall => (px(12.), px(16.), FontWeight::NORMAL),
            Type::LabelLarge => (px(14.), px(20.), FontWeight::MEDIUM),
            Type::LabelMedium => (px(12.), px(16.), FontWeight::MEDIUM),
            Type::LabelSmall => (px(11.), px(16.), FontWeight::MEDIUM),
        }
    }
}

/// Applies a type scale role to any styled element.
pub trait TypeExt: Styled + Sized {
    fn typo(self, t: Type) -> Self {
        let (size, line, weight) = t.spec();
        self.text_size(size).line_height(line).font_weight(weight)
    }
}

impl<T: Styled> TypeExt for T {}
