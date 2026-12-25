//! Configuracao persistida do aplicativo (doc 01, secao 6):
//! `$XDG_CONFIG_HOME/tasmafile/config.toml`, escrita atomica.

use std::path::PathBuf;

use crate::main_window::{Loc, ViewMode};
use crate::theme::ThemeKind;

pub(crate) struct Config {
    pub(crate) show_hidden: bool,
    pub(crate) view_mode: ViewMode,
    pub(crate) theme: ThemeKind,
    pub(crate) last_path: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            show_hidden: false,
            view_mode: ViewMode::List,
            theme: ThemeKind::Dark,
            last_path: None,
        }
    }
}

pub(crate) fn load_config() -> Config {
    let mut cfg = Config::default();
    let Some(path) = tasma_platform::xdg::config_path() else {
        return cfg;
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return cfg;
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "show_hidden" => cfg.show_hidden = v.trim() == "true",
            "theme" => {
                if v.trim().trim_matches('"') == "light" {
                    cfg.theme = ThemeKind::Light;
                }
            }
            "view_mode" => {
                cfg.view_mode = match v.trim().trim_matches('"') {
                    "grid" => ViewMode::Grid,
                    "details" => ViewMode::Details,
                    _ => ViewMode::List,
                }
            }
            "last_path" => {
                let p = PathBuf::from(v.trim().trim_matches('"'));
                if p.is_dir() {
                    cfg.last_path = Some(p);
                }
            }
            _ => {}
        }
    }
    cfg
}

pub(crate) fn save_config(show_hidden: bool, mode: ViewMode, last: &Loc, theme: ThemeKind) {
    let Some(path) = tasma_platform::xdg::config_path() else {
        return;
    };
    let mode_s = match mode {
        ViewMode::List => "list",
        ViewMode::Grid => "grid",
        ViewMode::Details => "details",
    };
    let last_s = match last {
        Loc::Dir(p) => p.to_string_lossy().into_owned(),
        Loc::Trash | Loc::Color(_) | Loc::Search { .. } => String::new(),
    };
    let text = format!(
        "show_hidden = {show_hidden}\nview_mode = \"{mode_s}\"\ntheme = \"{}\"\nlast_path = \"{last_s}\"\n",
        theme.as_str()
    );
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("toml.tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}
