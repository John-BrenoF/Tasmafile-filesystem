//! Cópia de arquivos e árvores (doc 03, seção 4.2).

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{AppError, AppResult};
use crate::name_validation::unique_name_in;
use crate::walker::Walker;

use super::{cancelled_err, ConflictPolicy, CopyOptions, OpProgress, OpReport, BLOCK};

#[allow(deprecated)]
fn apply_mode_times(path: &Path, src: &Path, is_dir: bool) {
    if let Ok(md) = fs::symlink_metadata(src) {
        let mode = md.mode() & 0o7777;
        let _ = is_dir;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
        let ft = filetime::FileTime::from_last_modification_time(&md);
        let at = filetime::FileTime::from_last_access_time(&md);
        let _ = filetime::set_file_times(path, at, ft);
    }
}

/// Copia um arquivo regular em blocos de 1 MiB com cancelamento + progresso.
fn copy_file_blocking(
    src: &Path,
    dst: &Path,
    truncate_existing: bool,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&OpProgress),
    state: &mut OpProgress,
) -> AppResult<u64> {
    let mut input = fs::File::open(src).map_err(|e| AppError::from_io(src, "abrir origem", e))?;
    let mut opts = fs::OpenOptions::new();
    opts.write(true);
    if truncate_existing {
        opts.truncate(true);
        // destino somente-leitura: torna gravavel pelo dono antes (doc 03, secao 4.5)
        if let Ok(md) = fs::metadata(dst) {
            if md.permissions().readonly() {
                let mode = md.mode() | 0o200;
                let _ = fs::set_permissions(dst, fs::Permissions::from_mode(mode));
            }
        }
    } else {
        opts.create_new(true);
    }
    let mut output = opts
        .open(dst)
        .map_err(|e| AppError::from_io(dst, "criar destino", e))?;

    let mut buf = vec![0u8; BLOCK];
    let mut copied: u64 = 0;
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err(cancelled_err());
        }
        let n = input
            .read(&mut buf)
            .map_err(|e| AppError::from_io(src, "ler origem", e))?;
        if n == 0 {
            break;
        }
        output
            .write_all(&buf[..n])
            .map_err(|e| AppError::from_io(dst, "escrever destino", e))?;
        copied += n as u64;
        state.bytes_done += n as u64;
        state.current = src.to_path_buf();
        progress(state);
    }
    output.flush().ok();
    Ok(copied)
}

/// Copia um arquivo ou arvore com o walker iterativo. `dest` e o destino
/// final exato (resolucao de conflito uma vez na raiz; dentro de uma
/// arvore mesclada, arquivos regulares sao truncados na semantica
/// `Replace` quando `policy == Replace`, senao renomeados automaticamente).
pub fn copy_path(
    src: &Path,
    dest: &Path,
    opts: &CopyOptions,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&OpProgress),
) -> AppResult<OpReport> {
    let mut report = OpReport::default();
    let mut state = OpProgress {
        current: src.to_path_buf(),
        ..Default::default()
    };

    let root_md = fs::symlink_metadata(src).map_err(|e| AppError::from_io(src, "ler origem", e))?;
    let root_kind = crate::entry::EntryKind::from_mode(root_md.mode());

    if root_kind == crate::entry::EntryKind::File {
        let truncate =
            fs::symlink_metadata(dest).is_ok() && opts.conflict == ConflictPolicy::Replace;
        match copy_file_blocking(src, dest, truncate, cancelled, progress, &mut state) {
            Ok(n) => {
                report.created.push(dest.to_path_buf());
                report.bytes += n;
                if opts.preserve_mode_times {
                    apply_mode_times(dest, src, false);
                }
            }
            Err(AppError::Cancelled) => return Err(cancelled_err()),
            Err(e) => report.failed.push((src.to_path_buf(), e)),
        }
        state.files_done += 1;
        progress(&state);
        return Ok(report);
    }

    if root_kind != crate::entry::EntryKind::Directory {
        // symlink como raiz ou especial: tratado pelo laco do walker abaixo
        // quando src e symlink; raizes especiais sao puladas com registro.
        if root_kind != crate::entry::EntryKind::Symlink {
            report.skipped.push(src.to_path_buf());
            return Ok(report);
        }
    }

    // copia de arvore: pilha de (origem, destino); modos de pasta por ultimo
    let mut dir_modes: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut stack: Vec<(PathBuf, PathBuf)> = vec![(src.to_path_buf(), dest.to_path_buf())];

    while let Some((s, d)) = stack.pop() {
        if cancelled.load(Ordering::Relaxed) {
            return Err(cancelled_err());
        }
        let md = match fs::symlink_metadata(&s) {
            Ok(m) => m,
            Err(e) => {
                report
                    .failed
                    .push((s.clone(), AppError::from_io(&s, "ler origem", e)));
                continue;
            }
        };
        let kind = crate::entry::EntryKind::from_mode(md.mode());

        match kind {
            crate::entry::EntryKind::Directory => {
                if fs::symlink_metadata(&d).is_err() {
                    if let Err(e) = fs::create_dir(&d) {
                        report
                            .failed
                            .push((d.clone(), AppError::from_io(&d, "criar pasta", e)));
                        continue;
                    }
                    report.created.push(d.clone());
                }
                dir_modes.push((s.clone(), d.clone()));
                let rd = match fs::read_dir(&s) {
                    Ok(r) => r,
                    Err(e) => {
                        report
                            .failed
                            .push((s.clone(), AppError::from_io(&s, "ler pasta", e)));
                        continue;
                    }
                };
                for child in rd.filter_map(|e| e.ok()) {
                    let child_name = child.file_name();
                    let child_dest = d.join(&child_name);
                    // conflitos dentro da arvore: substituir trunca/mescla,
                    // qualquer outra politica renomeia automaticamente por item
                    let final_dest = if fs::symlink_metadata(&child_dest).is_ok()
                        && opts.conflict != ConflictPolicy::Replace
                    {
                        match child.file_type() {
                            Ok(ft) if ft.is_dir() => child_dest, // merge dirs even on rename-auto at root?
                            _ => d.join(unique_name_in(&d, &child_name.to_string_lossy())),
                        }
                    } else {
                        child_dest
                    };
                    stack.push((child.path(), final_dest));
                }
            }
            crate::entry::EntryKind::File => {
                let truncate =
                    fs::symlink_metadata(&d).is_ok() && opts.conflict == ConflictPolicy::Replace;
                let target = if truncate {
                    d.clone()
                } else if fs::symlink_metadata(&d).is_ok() {
                    d.parent()
                        .map(|p| {
                            p.join(unique_name_in(
                                p,
                                &d.file_name().unwrap_or_default().to_string_lossy(),
                            ))
                        })
                        .unwrap_or(d.clone())
                } else {
                    d.clone()
                };
                match copy_file_blocking(&s, &target, truncate, cancelled, progress, &mut state) {
                    Ok(n) => {
                        report.created.push(target.clone());
                        report.bytes += n;
                        if opts.preserve_mode_times {
                            apply_mode_times(&target, &s, false);
                        }
                    }
                    Err(AppError::Cancelled) => return Err(cancelled_err()),
                    Err(e) => report.failed.push((s.clone(), e)),
                }
                state.files_done += 1;
                progress(&state);
            }
            crate::entry::EntryKind::Symlink => match fs::read_link(&s) {
                Ok(target) => {
                    if fs::symlink_metadata(&d).is_ok() {
                        if opts.conflict == ConflictPolicy::Replace {
                            let _ = fs::remove_file(&d);
                        } else {
                            continue;
                        }
                    }
                    #[cfg(unix)]
                    match std::os::unix::fs::symlink(&target, &d) {
                        Ok(()) => report.created.push(d.clone()),
                        Err(e) => report
                            .failed
                            .push((d.clone(), AppError::from_io(&d, "criar link", e))),
                    }
                }
                Err(e) => report
                    .failed
                    .push((s.clone(), AppError::from_io(&s, "ler link", e))),
            },
            _ => {
                report.skipped.push(s.clone());
            }
        }
    }

    if opts.preserve_mode_times {
        for (s, d) in dir_modes.iter().rev() {
            apply_mode_times(d, s, true);
        }
    }
    Ok(report)
}

/// Verifica uma copia: todo arquivo regular sob `src` existe sob `dst`
/// com o mesmo tamanho (doc 03, secao 4.3, passo 2).
pub fn verify_copy(src: &Path, dst: &Path) -> AppResult<()> {
    // raiz de arquivo unico: compara tamanhos direto
    if fs::symlink_metadata(src)
        .map(|m| m.file_type().is_file())
        .unwrap_or(false)
    {
        let src_len = fs::symlink_metadata(src).map(|m| m.len()).unwrap_or(0);
        let dst_len = fs::symlink_metadata(dst)
            .map_err(|e| AppError::from_io(dst, "verificar copia", e))?
            .len();
        if src_len != dst_len {
            return Err(AppError::Other {
                path: dst.to_path_buf(),
                op: "verificar copia",
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("tamanho diverge: origem {src_len}, destino {dst_len}"),
                ),
            });
        }
        return Ok(());
    }
    for entry in Walker::new(src.to_path_buf()) {
        if entry.kind != crate::entry::EntryKind::File {
            continue;
        }
        let rel = entry
            .path
            .strip_prefix(src)
            .map_err(|_| AppError::Archive("verificacao fora da raiz".into()))?;
        let twin = dst.join(rel);
        let src_len = entry.metadata.map(|m| m.len).unwrap_or(0);
        let dst_len = fs::symlink_metadata(&twin)
            .map_err(|e| AppError::from_io(&twin, "verificar copia", e))?
            .len();
        if src_len != dst_len {
            return Err(AppError::Other {
                path: twin,
                op: "verificar copia",
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("tamanho diverge: origem {src_len}, destino {dst_len}"),
                ),
            });
        }
    }
    Ok(())
}
