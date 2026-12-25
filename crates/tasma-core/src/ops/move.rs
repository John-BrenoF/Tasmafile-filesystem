//! Mover: rename no mesmo filesystem ou cópia-verifica-apaga entre
//! dispositivos (doc 03, seções 4.3 e 4.8), nesta ordem e nunca outra.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::error::{AppError, AppResult};

use super::{resolve_dest, CopyOptions, OpProgress};
use crate::ops::copy::{copy_path, verify_copy};
use crate::ops::remove::remove_tree;

/// Move `src` para `dest_dir` (rename no mesmo fs, ou copia-verifica-apaga
/// entre dispositivos). Retorna o caminho de destino final.
pub fn move_into(
    src: &Path,
    dest_dir: &Path,
    opts: &CopyOptions,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&OpProgress),
) -> AppResult<PathBuf> {
    let name_os = src
        .file_name()
        .ok_or_else(|| AppError::Archive("origem sem nome".into()))?
        .to_owned();
    let name = name_os.to_string_lossy().into_owned();
    let src_is_dir = fs::symlink_metadata(src)
        .map(|m| m.file_type().is_dir())
        .unwrap_or(false);
    let dest = resolve_dest(dest_dir, &name, src_is_dir, opts.conflict)?.ok_or_else(|| {
        AppError::InvalidName {
            reason: "item ignorado por conflito de nome".into(),
        }
    })?;

    if !opts.force_copy {
        match fs::rename(src, &dest) {
            Ok(()) => return Ok(dest),
            Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
                // cai para copia-verifica-apaga
            }
            Err(e) => return Err(AppError::from_io(src, "mover", e)),
        }
    }

    // entre dispositivos: copia completa, verifica, so entao apaga a origem
    let report = copy_path(src, &dest, opts, cancelled, progress)?;
    if !report.failed.is_empty() {
        let (_, first) = report.failed.into_iter().next().unwrap();
        return Err(first);
    }
    verify_copy(src, &dest)?;
    remove_tree(src, cancelled, &mut |_| {})?;
    Ok(dest)
}
