//! Extração de TAR/TAR.GZ: funil por entrada, symlinks contidos,
//! hardlinks só internos (doc 03, seção 6.3).

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::archive::{
    ensure_parent_dir, report_progress, revalidate_parents, strip_special_mode,
    symlink_target_inside, validate_entry_path, ExtractReport,
};
use crate::copy_move::{OpProgress, BLOCK};
use crate::error::{AppError, AppResult};

pub(crate) fn extract_tar<R: Read>(
    reader: R,
    dest: &Path,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&OpProgress),
) -> AppResult<ExtractReport> {
    let mut tar = tar::Archive::new(reader);
    let mut report = ExtractReport::default();
    let mut bytes_done: u64 = 0;
    let mut blocked_prefixes: Vec<PathBuf> = Vec::new();
    let mut entries = tar
        .entries()
        .map_err(|e| AppError::Archive(format!("tar invalido: {e}")))?;
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err(AppError::Cancelled);
        }
        let Some(entry) = entries.next() else { break };
        let mut entry = match entry {
            Ok(e) => e,
            Err(e) => {
                report
                    .warnings
                    .push(format!("entrada tar ilegivel, extracao interrompida: {e}"));
                break;
            }
        };
        let header = entry.header().clone();
        let raw_path = match header.path() {
            Ok(p) => p.to_string_lossy().into_owned(),
            Err(_) => continue,
        };
        let target = match validate_entry_path(dest, &raw_path, false) {
            Ok(p) => p,
            Err(reason) => {
                report.skipped_entries.push(format!("{raw_path}: {reason}"));
                continue;
            }
        };
        if blocked_prefixes.iter().any(|b| target.starts_with(b)) {
            report
                .skipped_entries
                .push(format!("{raw_path}: sob symlink externo recusado"));
            continue;
        }
        if let Err(reason) = revalidate_parents(dest, &target) {
            report.skipped_entries.push(format!("{raw_path}: {reason}"));
            continue;
        }
        match header.entry_type() {
            tar::EntryType::Directory => {
                if fs::create_dir_all(&target).is_ok() {
                    report.created.push(target.clone());
                }
            }
            tar::EntryType::Regular | tar::EntryType::Continuous => {
                if ensure_parent_dir(&target).is_err() {
                    continue;
                }
                match fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(&target)
                {
                    Ok(mut out) => {
                        let mut buf = vec![0u8; BLOCK];
                        loop {
                            if cancelled.load(Ordering::Relaxed) {
                                return Err(AppError::Cancelled);
                            }
                            match entry.read(&mut buf) {
                                Ok(0) => break,
                                Ok(n) => {
                                    if out.write_all(&buf[..n]).is_err() {
                                        break;
                                    }
                                    bytes_done += n as u64;
                                }
                                Err(_) => break,
                            }
                        }
                        drop(out);
                        if let Ok(mode) = header.mode() {
                            let _ = fs::set_permissions(
                                &target,
                                fs::Permissions::from_mode(strip_special_mode(mode)),
                            );
                        }
                        report.created.push(target.clone());
                    }
                    Err(e) => report.skipped_entries.push(format!(
                        "{raw_path}: {}",
                        AppError::from_io(&target, "criar arquivo", e)
                    )),
                }
            }
            tar::EntryType::Symlink => {
                let link_target = header
                    .link_name()
                    .ok()
                    .flatten()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_default();
                if symlink_target_inside(dest, &target, &link_target) {
                    if ensure_parent_dir(&target).is_ok() {
                        #[cfg(unix)]
                        if std::os::unix::fs::symlink(&link_target, &target).is_ok() {
                            report.created.push(target.clone());
                        }
                    }
                } else {
                    report
                        .skipped_entries
                        .push(format!("{raw_path}: symlink para fora do destino"));
                    blocked_prefixes.push(target.clone());
                }
            }
            tar::EntryType::Link => {
                // hardlink: so para entrada ja extraida dentro do destino
                let link_raw = header
                    .link_name()
                    .ok()
                    .flatten()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                match validate_entry_path(dest, &link_raw, false) {
                    Ok(link_src) if link_src.exists() => {
                        if ensure_parent_dir(&target).is_ok()
                            && fs::hard_link(&link_src, &target).is_ok()
                        {
                            report.created.push(target.clone());
                        }
                    }
                    _ => report
                        .skipped_entries
                        .push(format!("{raw_path}: hardlink para fora do destino")),
                }
            }
            _ => {
                report
                    .skipped_entries
                    .push(format!("{raw_path}: tipo especial ignorado"));
            }
        }
        report.entries_done += 1;
        report_progress(
            progress,
            &target,
            report.entries_done,
            bytes_done,
            None,
            None,
        );
    }
    Ok(report)
}
