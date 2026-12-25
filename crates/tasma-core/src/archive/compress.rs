//! Compactação de arquivos/pastas (doc 03, seção 6): ZIP e TAR/TAR.GZ
//! com motores puros e progresso por bloco; 7Z/TAR.BZ2/TAR.XZ via
//! ferramenta externa do sistema, com cancelamento por encerramento do
//! processo filho. Caminhos sempre como argumentos separados, nunca
//! via shell.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::archive::ArchiveFormat;
use crate::copy_move::{OpProgress, OpReport, BLOCK};
use crate::entry::EntryKind;
use crate::error::{AppError, AppResult};
use crate::walker::Walker;

/// Base comum (por componentes) dos pais das fontes: os caminhos dentro
/// do archive são relativos a ela.
fn common_base(sources: &[PathBuf]) -> PathBuf {
    let parents: Vec<PathBuf> = sources
        .iter()
        .map(|s| {
            s.parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("/"))
        })
        .collect();
    let mut base = parents[0].clone();
    for other in &parents[1..] {
        let mut common = PathBuf::from("/");
        for (a, b) in base.components().zip(other.components()) {
            if a == b {
                common.push(a.as_os_str());
            } else {
                break;
            }
        }
        base = common;
    }
    base
}

fn rel_name(base: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(base).unwrap_or(path).to_path_buf()
}

fn cancelled_err() -> AppError {
    AppError::Cancelled
}

/// Comprime `sources` em `dest` no formato dado. Progresso coalescido
/// fica a cargo do chamador (o worker emite no máximo ~10 Hz).
pub fn compress_paths(
    sources: &[PathBuf],
    dest: &Path,
    format: ArchiveFormat,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&OpProgress),
) -> AppResult<OpReport> {
    if sources.is_empty() {
        return Err(AppError::Archive("nada selecionado para compactar".into()));
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| AppError::from_io(parent, "criar pasta", e))?;
    }
    match format {
        ArchiveFormat::Zip => compress_zip(sources, dest, cancelled, progress),
        ArchiveFormat::Tar => compress_tar(sources, dest, false, cancelled, progress),
        ArchiveFormat::TarGz => compress_tar(sources, dest, true, cancelled, progress),
        ArchiveFormat::TarBz2 | ArchiveFormat::TarXz | ArchiveFormat::SevenZ => {
            compress_external(sources, dest, format, cancelled, progress)
        }
        ArchiveFormat::Rar => Err(AppError::Archive(
            "criar arquivos RAR não é suportado (formato proprietário)".into(),
        )),
    }
}

fn compress_zip(
    sources: &[PathBuf],
    dest: &Path,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&OpProgress),
) -> AppResult<OpReport> {
    let base = common_base(sources);
    let file = fs::File::create(dest).map_err(|e| AppError::from_io(dest, "criar archive", e))?;
    let mut writer = zip::ZipWriter::new(file);
    let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut report = OpReport::default();
    let mut state = OpProgress::default();

    for src in sources {
        for entry in Walker::new(src.clone()) {
            if cancelled.load(Ordering::Relaxed) {
                drop(writer);
                let _ = fs::remove_file(dest);
                return Err(cancelled_err());
            }
            let rel = rel_name(&base, &entry.path);
            let rel_str = rel.to_string_lossy().into_owned();
            match entry.kind {
                EntryKind::Directory => {
                    let dir_name = format!("{rel_str}/");
                    if let Err(e) = writer.add_directory(dir_name, options) {
                        report
                            .failed
                            .push((entry.path.clone(), AppError::Archive(e.to_string())));
                    }
                }
                EntryKind::File => {
                    let mode = entry.metadata.map(|m| m.mode).unwrap_or(0o644);
                    let opts = options.unix_permissions(mode & 0o777);
                    let mut input = match fs::File::open(&entry.path) {
                        Ok(f) => f,
                        Err(e) => {
                            report.failed.push((
                                entry.path.clone(),
                                AppError::from_io(&entry.path, "ler origem", e),
                            ));
                            continue;
                        }
                    };
                    match writer.start_file(rel_str.clone(), opts) {
                        Ok(()) => {}
                        Err(e) => {
                            report
                                .failed
                                .push((entry.path.clone(), AppError::Archive(e.to_string())));
                            continue;
                        }
                    }
                    let mut buf = vec![0u8; BLOCK];
                    let mut failed = false;
                    loop {
                        if cancelled.load(Ordering::Relaxed) {
                            drop(writer);
                            let _ = fs::remove_file(dest);
                            return Err(cancelled_err());
                        }
                        match input.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                if let Err(e) = writer.write_all(&buf[..n]) {
                                    report.failed.push((
                                        entry.path.clone(),
                                        AppError::Archive(e.to_string()),
                                    ));
                                    failed = true;
                                    break;
                                }
                                state.bytes_done += n as u64;
                                state.current = entry.path.clone();
                                progress(&state);
                            }
                            Err(e) => {
                                report.failed.push((
                                    entry.path.clone(),
                                    AppError::from_io(&entry.path, "ler origem", e),
                                ));
                                failed = true;
                                break;
                            }
                        }
                    }
                    if !failed {
                        report.bytes += entry.metadata.map(|m| m.len).unwrap_or(0);
                    }
                    state.files_done += 1;
                    progress(&state);
                }
                EntryKind::Symlink => {
                    if let Ok(target) = fs::read_link(&entry.path) {
                        let target_str = target.to_string_lossy().into_owned();
                        if let Err(e) = writer.add_symlink(rel_str, target_str, options) {
                            report
                                .failed
                                .push((entry.path.clone(), AppError::Archive(e.to_string())));
                        }
                    }
                }
                _ => {
                    report.skipped.push(entry.path.clone());
                }
            }
        }
    }
    writer
        .finish()
        .map_err(|e| AppError::Archive(format!("falha ao finalizar zip: {e}")))?;
    report.created.push(dest.to_path_buf());
    Ok(report)
}

fn compress_tar(
    sources: &[PathBuf],
    dest: &Path,
    gzip: bool,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&OpProgress),
) -> AppResult<OpReport> {
    let base = common_base(sources);
    let file = fs::File::create(dest).map_err(|e| AppError::from_io(dest, "criar archive", e))?;
    let mut report = OpReport::default();
    let mut state = OpProgress::default();

    if gzip {
        let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut builder = tar::Builder::new(gz);
        match fill_tar(
            &mut builder,
            sources,
            &base,
            cancelled,
            progress,
            &mut report,
            &mut state,
        ) {
            Ok(()) => {
                let inner = builder
                    .into_inner()
                    .map_err(|e| AppError::Archive(format!("falha ao finalizar tar: {e}")))?;
                inner
                    .finish()
                    .map_err(|e| AppError::Archive(format!("falha ao finalizar gzip: {e}")))?;
            }
            Err(AppError::Cancelled) => {
                let _ = fs::remove_file(dest);
                return Err(cancelled_err());
            }
            Err(e) => return Err(e),
        }
    } else {
        let mut builder = tar::Builder::new(file);
        match fill_tar(
            &mut builder,
            sources,
            &base,
            cancelled,
            progress,
            &mut report,
            &mut state,
        ) {
            Ok(()) => {
                builder
                    .finish()
                    .map_err(|e| AppError::Archive(format!("falha ao finalizar tar: {e}")))?;
            }
            Err(AppError::Cancelled) => {
                let _ = fs::remove_file(dest);
                return Err(cancelled_err());
            }
            Err(e) => return Err(e),
        }
    }
    report.created.push(dest.to_path_buf());
    Ok(report)
}

fn fill_tar<W: Write + Send>(
    builder: &mut tar::Builder<W>,
    sources: &[PathBuf],
    base: &Path,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&OpProgress),
    report: &mut OpReport,
    state: &mut OpProgress,
) -> AppResult<()> {
    for src in sources {
        for entry in Walker::new(src.clone()) {
            if cancelled.load(Ordering::Relaxed) {
                return Err(cancelled_err());
            }
            let rel = rel_name(base, &entry.path);
            match entry.kind {
                EntryKind::Directory => {
                    if let Err(e) = builder.append_dir(&rel, &entry.path) {
                        report
                            .failed
                            .push((entry.path.clone(), AppError::Archive(e.to_string())));
                    }
                }
                EntryKind::File => {
                    let mut f = match fs::File::open(&entry.path) {
                        Ok(f) => f,
                        Err(e) => {
                            report.failed.push((
                                entry.path.clone(),
                                AppError::from_io(&entry.path, "ler origem", e),
                            ));
                            continue;
                        }
                    };
                    if let Err(e) = builder.append_file(&rel, &mut f) {
                        report
                            .failed
                            .push((entry.path.clone(), AppError::Archive(e.to_string())));
                    } else {
                        report.bytes += entry.metadata.map(|m| m.len).unwrap_or(0);
                    }
                    state.files_done += 1;
                    state.current = entry.path.clone();
                    progress(state);
                }
                EntryKind::Symlink => {
                    if let Ok(target) = fs::read_link(&entry.path) {
                        let mut header = tar::Header::new_gnu();
                        header.set_entry_type(tar::EntryType::Symlink);
                        header
                            .set_link_name(&target)
                            .map_err(|e| AppError::Archive(format!("link invalido: {e}")))?;
                        header.set_size(0);
                        if let Err(e) = builder.append_data(&mut header, &rel, std::io::empty()) {
                            report
                                .failed
                                .push((entry.path.clone(), AppError::Archive(e.to_string())));
                        }
                    }
                }
                _ => report.skipped.push(entry.path.clone()),
            }
        }
    }
    builder
        .finish()
        .map_err(|e| AppError::Archive(format!("falha ao finalizar tar: {e}")))?;
    Ok(())
}

fn run_cancelable(
    mut child: std::process::Child,
    dest: &Path,
    cancelled: &AtomicBool,
) -> AppResult<()> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                let _ = fs::remove_file(dest);
                return Err(AppError::Archive(format!(
                    "ferramenta externa falhou (status {status}) ao criar {}",
                    dest.display()
                )));
            }
            Ok(None) => {
                if cancelled.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = fs::remove_file(dest);
                    return Err(cancelled_err());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => {
                let _ = fs::remove_file(dest);
                return Err(AppError::from_io(dest, "aguardar ferramenta externa", e));
            }
        }
    }
}

fn compress_external(
    sources: &[PathBuf],
    dest: &Path,
    format: ArchiveFormat,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&OpProgress),
) -> AppResult<OpReport> {
    let base = common_base(sources);
    let rels: Vec<String> = sources
        .iter()
        .map(|s| rel_name(&base, s).to_string_lossy().into_owned())
        .collect();
    let dest_str = dest.to_string_lossy().into_owned();

    let mut cmd = match format {
        ArchiveFormat::SevenZ => {
            let mut c = Command::new("7z");
            c.args(["a", "-t7z", &dest_str]).args(&rels);
            c
        }
        ArchiveFormat::TarBz2 => {
            let mut c = Command::new("tar");
            c.args(["-cjf", &dest_str, "-C"]).arg(&base).args(&rels);
            c
        }
        ArchiveFormat::TarXz => {
            let mut c = Command::new("tar");
            c.args(["-cJf", &dest_str, "-C"]).arg(&base).args(&rels);
            c
        }
        _ => unreachable!(),
    };
    cmd.current_dir(&base)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(_) => {
            // sandbox: tenta no host via flatpak-spawn
            let host_cmd = cmd.get_program().to_string_lossy().into_owned();
            let mut args = vec!["--host".to_string(), host_cmd];
            args.extend(cmd.get_args().map(|a| a.to_string_lossy().into_owned()));
            match Command::new("flatpak-spawn")
                .args(&args)
                .current_dir(&base)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(c) => c,
                Err(e) => {
                    let tool = match format {
                        ArchiveFormat::SevenZ => "7z (p7zip)",
                        _ => "tar",
                    };
                    return Err(AppError::Archive(format!(
                        "ferramenta {tool} nao encontrada: {e}"
                    )));
                }
            }
        }
    };
    progress(&OpProgress {
        current: sources[0].clone(),
        files_done: 0,
        bytes_done: 0,
        total_bytes: None,
        total_files: None,
    });
    run_cancelable(child, dest, cancelled)?;
    Ok(OpReport {
        created: vec![dest.to_path_buf()],
        ..Default::default()
    })
}
