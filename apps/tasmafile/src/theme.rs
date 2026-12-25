//! Design tokens e tema claro/escuro (doc 02, secao 2).
//!
//! As funcoes de token leem o tema corrente de uma thread_local marcada
//! a cada `render` pela entidade principal (o GPUI pinta na thread de UI).

use std::cell::Cell;

use gpui::{rgb, Hsla};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
    Dark,
    Light,
}

impl ThemeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeKind::Dark => "dark",
            ThemeKind::Light => "light",
        }
    }
    pub fn toggled(self) -> Self {
        match self {
            ThemeKind::Dark => ThemeKind::Light,
            ThemeKind::Light => ThemeKind::Dark,
        }
    }
}

thread_local! {
    static THEME_KIND: Cell<ThemeKind> = const { Cell::new(ThemeKind::Dark) };
}

pub(crate) fn theme_kind() -> ThemeKind {
    THEME_KIND.with(|c| c.get())
}

pub(crate) fn set_theme_kind(kind: ThemeKind) {
    THEME_KIND.with(|c| c.set(kind));
}

pub(crate) fn hex_hsla(hex: &str) -> Hsla {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0xE8C84A);
    rgb(v).into()
}

fn tok(dark: u32, light: u32) -> gpui::Hsla {
    rgb(if theme_kind() == ThemeKind::Dark {
        dark
    } else {
        light
    })
    .into()
}

pub(crate) fn bg_window() -> gpui::Hsla {
    tok(0x000000, 0xF4F4F6)
}
pub(crate) fn bg_sidebar() -> gpui::Hsla {
    tok(0x0A0A0C, 0xECECF0)
}
pub(crate) fn bg_panel() -> gpui::Hsla {
    tok(0x141417, 0xFFFFFF)
}
pub(crate) fn bg_hover() -> gpui::Hsla {
    tok(0x1E1E22, 0xE3E3E8)
}
pub(crate) fn bg_selected() -> gpui::Hsla {
    tok(0x2F4E7A, 0xC9DEF5)
}
pub(crate) fn border_subtle() -> gpui::Hsla {
    tok(0x2A2A30, 0xD8D8DE)
}
pub(crate) fn text_primary() -> gpui::Hsla {
    tok(0xF5F5F7, 0x17171B)
}
pub(crate) fn text_secondary() -> gpui::Hsla {
    tok(0xA8A8B0, 0x5E5E66)
}
pub(crate) fn text_disabled() -> gpui::Hsla {
    tok(0x66666E, 0xA2A2AA)
}
pub(crate) fn accent() -> gpui::Hsla {
    rgb(0x5B9BD5).into()
}
pub(crate) fn danger() -> gpui::Hsla {
    rgb(0xD95A4E).into()
}
