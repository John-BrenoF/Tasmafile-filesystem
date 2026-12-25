//! Fallback de ferramenta externa para formatos sem motor embutido
//! (7z/rar/bz2/xz): comandos com argumentos separados, nunca via shell.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::archive::{ArchiveFormat, ExtractReport};
use crate::error::{AppError, AppResult};

/// Fallback de ferramenta externa (7z/unrar/tar) quando o motor embutido
/// nao cobre o formato. Caminhos sao passados como argumentos separados,
/// nunca via shell.
pub(crate) fn extract_external(
    archive: &Path,
    dest: &Path,
    format: ArchiveFormat,
) -> AppResult<ExtractReport> {
    let find = |names: &[&str]| -> Option<PathBuf> {
        names.iter().find_map(|n| {
            std::env::var_os("PATH").and_then(|paths| {
                std::env::split_paths(&paths)
                    .map(|d| d.join(n))
                    .find(|p| p.exists())
            })
        })
    };
    let (program, args): (PathBuf, Vec<String>) = match format {
        ArchiveFormat::SevenZ => match find(&["7z", "7za", "7zr"]) {
            Some(p) => (
                p,
                vec![
                    "x".into(),
                    "-y".into(),
                    format!("-o{}", dest.display()),
                    archive.to_string_lossy().into_owned(),
                ],
            ),
            None => {
                return Err(AppError::Archive(
                    "suporte a 7z requer o p7zip (7z) instalado".into(),
                ))
            }
        },
        ArchiveFormat::Rar => match find(&["unrar"]) {
            Some(p) => (
                p,
                vec![
                    "x".into(),
                    "-y".into(),
                    archive.to_string_lossy().into_owned(),
                ],
            ),
            None => match find(&["7z", "7za"]) {
                Some(p) => (
                    p,
                    vec![
                        "x".into(),
                        "-y".into(),
                        format!("-o{}", dest.display()),
                        archive.to_string_lossy().into_owned(),
                    ],
                ),
                None => {
                    return Err(AppError::Archive(
                        "suporte a RAR requer o unrar ou p7zip instalado".into(),
                    ))
                }
            },
        },
        ArchiveFormat::TarBz2 | ArchiveFormat::TarXz => match find(&["tar"]) {
            Some(p) => (
                p,
                vec![
                    "-xf".into(),
                    archive.to_string_lossy().into_owned(),
                    "-C".into(),
                    dest.to_string_lossy().into_owned(),
                ],
            ),
            None => {
                return Err(AppError::Archive(
                    "ferramenta tar nao encontrada para este formato".into(),
                ))
            }
        },
        _ => unreachable!(),
    };
    fs::create_dir_all(dest).map_err(|e| AppError::from_io(dest, "criar destino", e))?;
    let output = Command::new(&program)
        .args(&args)
        .current_dir(dest)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| AppError::from_io(&program, "executar ferramenta externa", e))?;
    if !output.status.success() {
        return Err(AppError::Archive(format!(
            "ferramenta externa falhou ao extrair {}: {}",
            archive.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let mut report = ExtractReport::default();
    report.warnings.push(format!(
        "extraido com ferramenta externa ({})",
        program.file_name().unwrap_or_default().to_string_lossy()
    ));
    Ok(report)
}
