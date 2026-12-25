//! Especificacao de lixeira freedesktop (doc 03, secao 5): raizes de
//! lixeira por volume, `files/` + `info/*.trashinfo` com `Path` em URL
//! encoding e `DeletionDate` local em ISO 8601, sufixo de colisao `(2)`,
//! restauracao para o caminho original recriando pais, nunca sobrescrevendo
//! em silencio.

use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::copy_move::{remove_tree, CopyOptions};
use crate::entry::{path_key, EntryKind, FileEntry};
use crate::error::{AppError, AppResult};
use crate::name_validation::unique_name_in;
use crate::scanner::scan_dir_sync;

const BLOCKED: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-";

fn percent_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if BLOCKED.contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn percent_decode(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// Codifica um caminho absoluto para o `Path=` do `.trashinfo` (bytes
/// UTF-8 percent-encoded; bytes nao-UTF8 tambem, limitacao documentada da spec).
pub fn encode_info_path(path: &Path) -> String {
    percent_encode(path.as_os_str().as_bytes())
}

pub fn decode_info_path(s: &str) -> PathBuf {
    PathBuf::from(std::ffi::OsString::from_vec(percent_decode(s)))
}

/// Hora local `YYYY-MM-DDTHH:MM:SS` via `localtime_r` do libc.
pub fn format_local_datetime(t: SystemTime) -> String {
    let secs = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs() as libc::time_t;
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&secs, &mut tm);
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec,
        )
    }
}

pub fn trash_files_dir(trash_root: &Path) -> PathBuf {
    trash_root.join("files")
}

pub fn trash_info_dir(trash_root: &Path) -> PathBuf {
    trash_root.join("info")
}

fn ensure_trash_dirs(trash_root: &Path) -> AppResult<()> {
    fs::create_dir_all(trash_files_dir(trash_root))
        .map_err(|e| AppError::from_io(trash_root, "criar lixeira", e))?;
    fs::create_dir_all(trash_info_dir(trash_root))
        .map_err(|e| AppError::from_io(trash_root, "criar lixeira", e))?;
    Ok(())
}

struct TrashInfo {
    original: PathBuf,
    deleted: String,
}

fn write_trashinfo(trash_root: &Path, file_name: &str, original: &Path) -> AppResult<PathBuf> {
    let info_path = trash_info_dir(trash_root).join(format!("{file_name}.trashinfo"));
    let content = format!(
        "[Trash Info]\nPath={}\nDeletionDate={}\n",
        encode_info_path(original),
        format_local_datetime(SystemTime::now())
    );
    fs::write(&info_path, content)
        .map_err(|e| AppError::from_io(&info_path, "gravar .trashinfo", e))?;
    Ok(info_path)
}

fn read_trashinfo(trash_root: &Path, file_name: &str) -> Option<TrashInfo> {
    let path = trash_info_dir(trash_root).join(format!("{file_name}.trashinfo"));
    let text = fs::read_to_string(&path).ok()?;
    let mut original = None;
    let mut deleted = String::new();
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("Path=") {
            original = Some(decode_info_path(v.trim()));
        } else if let Some(v) = line.strip_prefix("DeletionDate=") {
            deleted = v.trim().to_string();
        }
    }
    original.map(|original| TrashInfo { original, deleted })
}

/// Move `item` para `trash_root` (ja resolvido por volume pelo chamador).
/// O `.trashinfo` so e gravado depois que o item esta seguro em `files/`
/// (doc 03, secao 5.2); em falha o movimento e desfeito quando possivel.
pub fn move_to_trash(item: &Path, trash_root: &Path) -> AppResult<PathBuf> {
    ensure_trash_dirs(trash_root)?;
    let name = item
        .file_name()
        .ok_or_else(|| AppError::InvalidName {
            reason: "item sem nome".into(),
        })?
        .to_string_lossy()
        .into_owned();
    let final_name = unique_name_in(&trash_files_dir(trash_root), &name);
    let dest = trash_files_dir(trash_root).join(&final_name);

    let absolute = if item.is_absolute() {
        item.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| AppError::from_io(item, "resolver caminho", e))?
            .join(item)
    };

    let moved = match fs::rename(item, &dest) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            let opts = CopyOptions::default();
            let cancelled = std::sync::atomic::AtomicBool::new(false);
            crate::copy_move::copy_path(item, &dest, &opts, &cancelled, &mut |_| {}).and_then(
                |report| {
                    if report.failed.is_empty() {
                        crate::copy_move::verify_copy(item, &dest)
                            .and_then(|_| remove_tree(item, &cancelled, &mut |_| {}).map(|_| ()))
                    } else {
                        Err(report.failed.into_iter().next().unwrap().1)
                    }
                },
            )
        }
        Err(e) => Err(AppError::from_io(item, "mover para a lixeira", e)),
    };

    match moved {
        Ok(()) => match write_trashinfo(trash_root, &final_name, &absolute) {
            Ok(_) => Ok(dest),
            Err(e) => {
                // desfaz: nunca deixar item na lixeira sem metadado
                // quando ainda da para devolve-lo
                let _ = fs::rename(&dest, item);
                Err(e)
            }
        },
        Err(e) => Err(e),
    }
}

#[derive(Debug, Clone)]
pub struct TrashItem {
    pub entry: FileEntry,
    pub file_name: String,
    pub original: Option<PathBuf>,
    pub deleted: Option<String>,
}

/// Lista `files/` enriquecido com `.trashinfo`. Infos orfas (sem arquivo)
/// sao puladas em silencio; arquivos sem info aparecem com `original: None`.
pub fn list_trash(trash_root: &Path) -> AppResult<Vec<TrashItem>> {
    let files_dir = trash_files_dir(trash_root);
    if !files_dir.exists() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    for mut entry in scan_dir_sync(&files_dir)? {
        entry.load_metadata();
        let file_name = entry.name.to_string_lossy().into_owned();
        let info = read_trashinfo(trash_root, &file_name);
        entry.trash_original = info.as_ref().map(|i| i.original.clone());
        entry.trash_deleted = info.as_ref().map(|i| i.deleted.clone());
        items.push(TrashItem {
            entry,
            file_name,
            original: info.as_ref().map(|i| i.original.clone()),
            deleted: info.map(|i| i.deleted),
        });
    }
    items.sort_by(|a, b| b.deleted.cmp(&a.deleted));
    Ok(items)
}

/// Restaura um item pelo nome em `files/`. Recria o diretorio-pai original
/// (doc 03, secao 5.3); destino ocupado ganha o sufixo `(2)` em vez de ser
/// sobrescrito. Apaga o `.trashinfo` so apos mover com sucesso.
pub fn restore(trash_root: &Path, file_name: &str) -> AppResult<PathBuf> {
    let src = trash_files_dir(trash_root).join(file_name);
    let info = read_trashinfo(trash_root, file_name).ok_or_else(|| AppError::NotFound {
        path: src.clone(),
        op: "restaurar (sem .trashinfo)",
    })?;
    let original = info.original;
    if let Some(parent) = original.parent() {
        if parent.exists() && !parent.is_dir() {
            return Err(AppError::NotDir {
                path: parent.to_path_buf(),
                op: "restaurar",
            });
        }
        fs::create_dir_all(parent)
            .map_err(|e| AppError::from_io(parent, "recriar pasta original", e))?;
    }
    let parent = original.parent().unwrap_or(Path::new("/"));
    let base = original
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_name.to_string());
    let dest = if fs::symlink_metadata(&original).is_ok() {
        parent.join(unique_name_in(parent, &base))
    } else {
        original.clone()
    };
    match fs::rename(&src, &dest) {
        Ok(()) => {}
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            let cancelled = std::sync::atomic::AtomicBool::new(false);
            let opts = CopyOptions::default();
            crate::copy_move::copy_path(&src, &dest, &opts, &cancelled, &mut |_| {})?;
            crate::copy_move::verify_copy(&src, &dest)?;
            remove_tree(&src, &cancelled, &mut |_| {})?;
        }
        Err(e) => return Err(AppError::from_io(&src, "restaurar", e)),
    }
    let _ = path_key(&dest); // keep key helper exercised for callers
    let _ = fs::remove_file(trash_info_dir(trash_root).join(format!("{file_name}.trashinfo")));
    Ok(dest)
}

/// Exclui permanentemente um item da lixeira mais seu arquivo info.
pub fn delete_trashed_permanently(trash_root: &Path, file_name: &str) -> AppResult<()> {
    let src = trash_files_dir(trash_root).join(file_name);
    if src.exists() || fs::symlink_metadata(&src).is_ok() {
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        remove_tree(&src, &cancelled, &mut |_| {})?;
    }
    let _ = fs::remove_file(trash_info_dir(trash_root).join(format!("{file_name}.trashinfo")));
    Ok(())
}

/// Esvazia uma raiz de lixeira (arquivos + infos). Outros volumes nao sao
/// tocados: o chamador passa exatamente uma raiz (doc 03, secao 5.5).
pub fn empty_trash(trash_root: &Path) -> AppResult<()> {
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    for item in list_trash(trash_root)? {
        delete_trashed_permanently(trash_root, &item.file_name)?;
        let _ = &cancelled;
    }
    let _ = EntryKind::File;
    Ok(())
}
