//! Abrir arquivos com o ambiente desktop (doc 03, secao 3.1): `xdg-open`
//! com o caminho como unico argumento (nunca via shell), destacado;
//! fallback para o `Exec=` do primeiro `.desktop` que declara o MIME.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tasma_core::error::{AppError, AppResult};

fn spawn_detached(program: &Path, args: &[&std::ffi::OsStr]) -> AppResult<()> {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| AppError::from_io(program, "abrir arquivo", e))
}

/// Abrir com `xdg-open <path>` — uma entrada argv, nenhuma string de
/// shell, de modo que nomes como `-rf` ou `$(...)` sejam inertes
/// (doc 03, secao 1.4).
pub fn open_path(path: &Path) -> AppResult<()> {
    match spawn_detached(Path::new("xdg-open"), &[path.as_os_str()]) {
        Ok(()) => Ok(()),
        Err(_) => open_via_desktop_entry(path),
    }
}

fn desktop_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".local/share/applications"));
    }
    if let Ok(x) = std::env::var("XDG_DATA_DIRS") {
        for part in x.split(':') {
            if !part.is_empty() {
                dirs.push(PathBuf::from(part).join("applications"));
            }
        }
    }
    dirs.push(PathBuf::from("/usr/local/share/applications"));
    dirs.push(PathBuf::from("/usr/share/applications"));
    dirs
}

/// Le `MimeType=` e `Exec=` de um arquivo `.desktop` (leitor simples de chaves).
fn parse_desktop(path: &Path) -> Option<(String, String)> {
    let text = fs::read_to_string(path).ok()?;
    let mut mime = String::new();
    let mut exec = String::new();
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(v) = line.strip_prefix("MimeType=") {
            mime = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("Exec=") {
            exec = v.trim().to_string();
        }
    }
    if mime.is_empty() || exec.is_empty() {
        None
    } else {
        Some((mime, exec))
    }
}

/// Primeiro `.desktop` (diretorios do usuario primeiro) que declara
/// `mime` em `MimeType=`.
pub fn desktop_exec_for_mime(mime: &str) -> Option<String> {
    for dir in desktop_dirs() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        // a entrada do usuario vence para o mesmo id: o tratamento de
        // mimeapps.list e extensao; a ordem de varredura ja poe o usuario antes
        for path in entries {
            if path.extension().map(|e| e == "desktop").unwrap_or(false) {
                if let Some((mimes, exec)) = parse_desktop(&path) {
                    if mimes.split(';').any(|m| m.trim() == mime) {
                        return Some(exec);
                    }
                }
            }
        }
    }
    None
}

/// Fallback: executa o `Exec=` resolvido com `%f`/`%F` substituidos pelo
/// caminho como um unico token de argumento (sem tokenizar o caminho).
pub fn open_via_desktop_entry(path: &Path) -> AppResult<()> {
    let mime = tasma_core::mime::resolve_mime(path, &path.to_string_lossy(), true)
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let exec = desktop_exec_for_mime(&mime).ok_or_else(|| {
        AppError::Archive(format!("nenhum aplicativo associado a arquivos {mime}"))
    })?;
    let mut argv: Vec<String> = Vec::new();
    for token in split_exec(&exec) {
        match token.as_str() {
            "%f" | "%F" | "%u" | "%U" => argv.push(path.to_string_lossy().into_owned()),
            "%i" | "%c" | "%k" => {}
            other => {
                if !other.contains('%') {
                    argv.push(other.to_string());
                }
            }
        }
    }
    if argv.is_empty() {
        return Err(AppError::Archive("Exec= invalido no .desktop".into()));
    }
    let program = argv.remove(0);
    let args: Vec<&std::ffi::OsStr> = argv
        .iter()
        .map(|a| std::ffi::OsStr::new(a.as_str()))
        .collect();
    spawn_detached(Path::new(&program), &args)
        .map_err(|_| AppError::Archive(format!("falha ao executar {program}")))
}

/// Tokenizador minimo de Exec= que respeita aspas duplas (subconjunto da
/// especificacao Desktop Entry).
fn split_exec(exec: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => in_quotes = !in_quotes,
            '\\' if in_quotes => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            ' ' | '\t' if !in_quotes => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}
