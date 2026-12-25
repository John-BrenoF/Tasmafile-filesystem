//! Extração de ZIP: pré-voo de espaço/bomba, funil por entrada e
//! revalidação de pais symlink (doc 03, seção 6.3).

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::archive::{
    ensure_parent_dir, free_space_at, report_progress, revalidate_parents, strip_special_mode,
    symlink_target_inside, validate_entry_path, ExtractReport,
};
use crate::copy_move::{OpProgress, BLOCK};
use crate::error::{AppError, AppResult};

pub(crate) fn extract_zip(
    archive: &Path,
    dest: &Path,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&OpProgress),
) -> AppResult<ExtractReport> {
    let file = fs::File::open(archive)
        .map_err(|e| AppError::from_io(archive, "abrir arquivo compactado", e))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| AppError::Archive(format!("zip invalido em {}: {e}", archive.display())))?;

    // pre-voo: tamanho expandido total + espaco livre (aviso de zip bomb tambem)
    let mut total_size: u64 = 0;
    for i in 0..zip.len() {
        if let Ok(entry) = zip.by_index(i) {
            total_size = total_size.saturating_add(entry.size());
        }
    }
    let mut report = ExtractReport::default();
    if let Some(free) = free_space_at(dest) {
        if total_size > free {
            return Err(AppError::Archive(format!(
                "espaco insuficiente: extracao precisa de {} bytes, livres {}",
                crate::view::format_size(total_size),
                crate::view::format_size(free)
            )));
        }
    }
    let compressed = fs::metadata(archive).map(|m| m.len()).unwrap_or(0);
    if compressed > 0 && total_size > compressed.saturating_mul(100) && total_size > 500_000_000 {
        report.warnings.push(format!(
            "este arquivo se expande para {} a partir de {}",
            crate::view::format_size(total_size),
            crate::view::format_size(compressed)
        ));
    }

    let total_files = zip.len() as u64;
    let mut bytes_done: u64 = 0;
    // nomes de symlinks externos rejeitados: entradas posteriores sob
    // eles sao rejeitadas como travessia em vez de recriar o prefixo como pasta
    let mut blocked_prefixes: Vec<PathBuf> = Vec::new();
    for i in 0..zip.len() {
        if cancelled.load(Ordering::Relaxed) {
            return Err(AppError::Cancelled);
        }
        let mut entry = zip
            .by_index(i)
            .map_err(|e| AppError::Archive(format!("entrada zip invalida: {e}")))?;
        let raw_name = entry.name().to_string();
        let is_dir = entry.is_dir();
        let target = match validate_entry_path(dest, &raw_name, true) {
            Ok(p) => p,
            Err(reason) => {
                report.skipped_entries.push(format!("{raw_name}: {reason}"));
                continue;
            }
        };
        if is_dir {
            if let Err(reason) = ensure_parent_dir(&target) {
                let reason = reason.to_string();
                report.skipped_entries.push(format!("{raw_name}: {reason}"));
                continue;
            }
            match fs::create_dir_all(&target) {
                Ok(()) => report.created.push(target.clone()),
                Err(e) => report.skipped_entries.push(format!(
                    "{raw_name}: {}",
                    AppError::from_io(&target, "criar pasta", e)
                )),
            }
            report.entries_done += 1;
            continue;
        }
        if blocked_prefixes.iter().any(|b| target.starts_with(b)) {
            report
                .skipped_entries
                .push(format!("{raw_name}: sob symlink externo recusado"));
            continue;
        }
        if let Err(reason) = revalidate_parents(dest, &target) {
            report.skipped_entries.push(format!("{raw_name}: {reason}"));
            continue;
        }
        let unix_mode = entry.unix_mode();
        let is_symlink = unix_mode
            .map(|m| m & libc::S_IFMT == libc::S_IFLNK)
            .unwrap_or(false);
        if is_symlink {
            let mut link_target = String::new();
            let _ = entry.read_to_string(&mut link_target);
            let lt = Path::new(&link_target);
            if symlink_target_inside(dest, &target, lt) {
                if ensure_parent_dir(&target).is_ok() {
                    #[cfg(unix)]
                    if std::os::unix::fs::symlink(lt, &target).is_ok() {
                        report.created.push(target.clone());
                    }
                }
            } else {
                report
                    .skipped_entries
                    .push(format!("{raw_name}: symlink para fora do destino"));
                blocked_prefixes.push(target.clone());
            }
            report.entries_done += 1;
            continue;
        }
        if let Err(e) = ensure_parent_dir(&target) {
            report.skipped_entries.push(format!("{raw_name}: {e}"));
            continue;
        }
        let truncating = fs::symlink_metadata(&target).is_ok();
        let mut out = match fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&target)
        {
            Ok(f) => f,
            Err(e) => {
                report.skipped_entries.push(format!(
                    "{raw_name}: {}",
                    AppError::from_io(&target, "criar arquivo", e)
                ));
                continue;
            }
        };
        let _ = truncating;
        let mut buf = vec![0u8; BLOCK];
        let mut failed = false;
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return Err(AppError::Cancelled);
            }
            match entry.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if let Err(e) = out.write_all(&buf[..n]) {
                        report.skipped_entries.push(format!(
                            "{raw_name}: {}",
                            AppError::from_io(&target, "escrever arquivo", e)
                        ));
                        failed = true;
                        break;
                    }
                    bytes_done += n as u64;
                }
                Err(e) => {
                    report
                        .skipped_entries
                        .push(format!("{raw_name}: leitura do zip falhou: {e}"));
                    failed = true;
                    break;
                }
            }
        }
        drop(out);
        if !failed {
            if let Some(mode) = unix_mode {
                let kind = mode & libc::S_IFMT;
                if kind == libc::S_IFREG {
                    let _ = fs::set_permissions(
                        &target,
                        fs::Permissions::from_mode(strip_special_mode(mode)),
                    );
                }
            }
            report.created.push(target.clone());
        }
        report.entries_done += 1;
        report_progress(
            progress,
            &target,
            report.entries_done,
            bytes_done,
            Some(total_files),
            Some(total_size),
        );
    }
    Ok(report)
}
