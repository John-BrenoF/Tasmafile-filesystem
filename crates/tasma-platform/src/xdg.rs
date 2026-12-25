//! Caminhos XDG (doc 05, secao 1): resolvidos pela crate `dirs`, nunca
//! com `/home/<usuario>` fixo no codigo.

use std::path::PathBuf;

pub fn home_dir() -> Option<PathBuf> {
    dirs::home_dir()
}

pub fn config_dir() -> Option<PathBuf> {
    dirs::config_dir()
}

pub fn data_dir() -> Option<PathBuf> {
    dirs::data_dir()
}

#[allow(dead_code)]
pub fn cache_dir() -> Option<PathBuf> {
    dirs::cache_dir()
}

fn app_dir(base: Option<PathBuf>) -> Option<PathBuf> {
    base.map(|b| b.join("tasmafile"))
}

/// `$XDG_CONFIG_HOME/tasmafile/`
pub fn app_config_dir() -> Option<PathBuf> {
    app_dir(config_dir())
}

/// `$XDG_DATA_HOME/tasmafile/`
pub fn app_data_dir() -> Option<PathBuf> {
    app_dir(data_dir())
}

/// `$XDG_DATA_HOME/tasmafile/organizacao.json` (banco de cores/tags/pins).
pub fn organization_path() -> Option<PathBuf> {
    app_data_dir().map(|d| d.join("organizacao.json"))
}

/// `$XDG_DATA_HOME/tasmafile/config.toml` (configuracoes; ver camada do app).
pub fn config_path() -> Option<PathBuf> {
    app_config_dir().map(|d| d.join("config.toml"))
}

/// Raiz da lixeira da home: `$XDG_DATA_HOME/Trash` (especificacao freedesktop).
pub fn home_trash_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("Trash"))
}

/// Lugares do usuario para a sidebar (doc 02, secao 5.1), somente diretorios existentes.
pub fn user_places() -> Vec<(String, PathBuf)> {
    let candidates: Vec<(&'static str, Option<PathBuf>)> = vec![
        ("Home", home_dir()),
        ("Desktop", dirs::desktop_dir()),
        ("Documentos", dirs::document_dir()),
        ("Downloads", dirs::download_dir()),
        ("Imagens", dirs::picture_dir()),
        ("Musicas", dirs::audio_dir()),
        ("Videos", dirs::video_dir()),
    ];
    candidates
        .into_iter()
        .filter_map(|(label, path)| {
            let p = path?;
            if p.is_dir() {
                Some((label.to_string(), p))
            } else {
                None
            }
        })
        .collect()
}

/// `$HOME/Templates` quando existe (doc 03, secao 1.3).
pub fn template_files() -> Vec<PathBuf> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    let dir = home.join("Templates");
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut files: Vec<PathBuf> = match std::fs::read_dir(&dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect(),
        Err(_) => Vec::new(),
    };
    files.sort();
    files
}
