//! Aplicativos Flatpak instalados (secao da sidebar).
//!
//! A enumeracao passa pela CLI `flatpak list`: direto no host, ou via
//! `flatpak-spawn --host` dentro do sandbox (o sandbox nao enxerga os
//! diretorios de instalacao do host — o seu proprio
//! `~/.local/share/flatpak` e um tmpfs vazio de sobreposicao). Abrir um
//! app usa o mesmo transporte. No host, o clique navega para a pasta de
//! arquivos do app; dentro do sandbox esse caminho nao existe, entao o
//! clique abre o aplicativo.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatpakApp {
    pub name: String,
    pub id: String,
}

/// (linhas "Nome<TAB>Aplicativo" separadas por tabulacao, sem cabecalho).
pub fn parse_list_output(text: &str) -> Vec<FlatpakApp> {
    let mut apps = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 2 {
            // fallback: ultimo token separado por espaco como id
            let mut parts = line.rsplitn(2, char::is_whitespace);
            let id = parts.next().unwrap_or("").trim();
            let name = parts.next().unwrap_or("").trim();
            if !id.is_empty() && !name.is_empty() {
                apps.push(FlatpakApp {
                    name: name.to_string(),
                    id: id.to_string(),
                });
            }
            continue;
        }
        let id = fields[fields.len() - 1].trim();
        let name = fields[0].trim();
        if !id.is_empty() && !name.is_empty() && id != "Application" {
            apps.push(FlatpakApp {
                name: name.to_string(),
                id: id.to_string(),
            });
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps.dedup_by(|a, b| a.id == b.id);
    apps
}

/// Aplicativos Flatpak instalados (instalacoes de usuario + sistema
/// combinadas pela propria CLI). Vazio quando flatpak esta indisponivel.
pub fn list_flatpak_apps() -> Vec<FlatpakApp> {
    match crate::host::host_output("flatpak", &["list", "--app", "--columns=name,application"]) {
        Some(text) => parse_list_output(&text),
        None => Vec::new(),
    }
}

/// Diretorios de arquivos candidatos para um id, instalacao do usuario
/// primeiro. Usa a home real (nao o XDG_DATA_HOME do sandbox) mais a
/// instalacao do sistema; a existencia e conferida pelo chamador no clique.
pub fn app_files_candidates(id: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(user) = std::env::var("USER") {
        if !user.is_empty() {
            out.push(
                PathBuf::from(format!("/home/{user}/.local/share/flatpak"))
                    .join("app")
                    .join(id)
                    .join("current/active/files"),
            );
        }
    }
    if let Some(data) = crate::xdg::data_dir() {
        out.push(
            data.join("flatpak")
                .join("app")
                .join(id)
                .join("current/active/files"),
        );
    }
    out.push(
        PathBuf::from("/var/lib/flatpak")
            .join("app")
            .join(id)
            .join("current/active/files"),
    );
    out
}

/// O primeiro candidato que existe na visao de mounts atual.
pub fn existing_files_dir(id: &str) -> Option<PathBuf> {
    app_files_candidates(id).into_iter().find(|p| p.is_dir())
}

/// Abre um aplicativo Flatpak instalado, destacado.
pub fn launch_app(id: &str) -> Result<(), String> {
    let spawn = |program: &str, args: &[&str]| -> std::io::Result<()> {
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
    };
    match spawn("flatpak", &["run", id]) {
        Ok(()) => Ok(()),
        Err(_) => spawn("flatpak-spawn", &["--host", "flatpak", "run", id])
            .map_err(|e| format!("nao foi possivel abrir {id}: {e}")),
    }
}

#[allow(dead_code)]
fn _unused(_p: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flatpak_list_output() {
        let text = "Zen\tapp.zen_browser.zen\nAndroid Studio\tcom.google.AndroidStudio\nLibreOffice\torg.libreoffice.LibreOffice\n";
        let apps = parse_list_output(text);
        assert_eq!(apps.len(), 3);
        assert_eq!(apps[0].name, "Android Studio");
        assert_eq!(apps[0].id, "com.google.AndroidStudio");
        assert_eq!(apps[1].id, "org.libreoffice.LibreOffice");
        assert_eq!(apps[2].id, "app.zen_browser.zen");
    }
}
