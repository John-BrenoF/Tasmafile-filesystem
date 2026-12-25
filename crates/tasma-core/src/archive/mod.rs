//! Extracao de arquivos compactados (doc 03, secao 6): motores embutidos
//! zip/tar/tar.gz, fallback de ferramenta externa para 7z/rar/bz2/xz. Toda
//! entrada passa pelo mesmo funil de validacao antes de qualquer
//! `create`: caminhos absolutos, componentes `..`, travessia com barra
//! invertida (zip), escape por symlink, cadeias link-depois-arquivo,
//! remocao de setuid/setgid, contencao de hardlinks. O espaco e conferido
//! antes do primeiro byte no zip (diretorio central) via `statvfs`.

pub mod compress;

use self::external::extract_external;
use self::extract_tar::extract_tar;
use self::extract_zip::extract_zip;
pub mod external;
pub mod extract_tar;
pub mod extract_zip;

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::copy_move::OpProgress;
use crate::error::{AppError, AppResult};
use crate::mime::sniff_magic;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    SevenZ,
    Rar,
}

fn has_suffix(name: &str, suffixes: &[&str]) -> bool {
    let lower = name.to_lowercase();
    suffixes.iter().any(|s| lower.ends_with(s))
}

/// Detecta o formato: extensao composta primeiro, magic bytes depois (doc 03, 6.1).
pub fn detect_format(path: &Path) -> Option<ArchiveFormat> {
    let name = path.file_name()?.to_string_lossy();
    if has_suffix(&name, &[".tar.gz", ".tgz"]) {
        return Some(ArchiveFormat::TarGz);
    }
    if has_suffix(&name, &[".tar.bz2", ".tbz2"]) {
        return Some(ArchiveFormat::TarBz2);
    }
    if has_suffix(&name, &[".tar.xz", ".txz"]) {
        return Some(ArchiveFormat::TarXz);
    }
    if has_suffix(&name, &[".zip"]) {
        return Some(ArchiveFormat::Zip);
    }
    if has_suffix(&name, &[".tar"]) {
        return Some(ArchiveFormat::Tar);
    }
    if has_suffix(&name, &[".7z"]) {
        return Some(ArchiveFormat::SevenZ);
    }
    if has_suffix(&name, &[".rar"]) {
        return Some(ArchiveFormat::Rar);
    }
    match sniff_magic(path) {
        Some("application/zip") => Some(ArchiveFormat::Zip),
        Some("application/gzip") => Some(ArchiveFormat::TarGz),
        Some("application/x-tar") => Some(ArchiveFormat::Tar),
        Some("application/x-7z-compressed") => Some(ArchiveFormat::SevenZ),
        Some("application/vnd.rar") => Some(ArchiveFormat::Rar),
        _ => None,
    }
}

#[derive(Debug, Clone, Default)]
pub struct ExtractReport {
    pub created: Vec<PathBuf>,
    pub skipped_entries: Vec<String>,
    pub warnings: Vec<String>,
    pub entries_done: u64,
}

/// Espaco livre em `path` (ou no ancestral existente mais proximo) via `statvfs`.
pub fn free_space_at(path: &Path) -> Option<u64> {
    let mut probe = path.to_path_buf();
    loop {
        if probe.exists() {
            break;
        }
        if !probe.pop() {
            probe = PathBuf::from("/");
            break;
        }
    }
    let cpath = std::ffi::CString::new(probe.as_os_str().as_encoded_bytes()).ok()?;
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(cpath.as_ptr(), &mut st) != 0 {
            return None;
        }
        Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
    }
}

/// O funil de validacao (doc 03, secao 6.3, passo 1).
/// `treat_backslash_as_separator` e verdadeiro para entradas zip (escritores Windows).
pub fn validate_entry_path(
    dest_root: &Path,
    raw_name: &str,
    treat_backslash_as_separator: bool,
) -> Result<PathBuf, String> {
    let normalized: String = if treat_backslash_as_separator {
        raw_name.replace('\\', "/")
    } else {
        raw_name.to_string()
    };
    if normalized.starts_with('/') || normalized.starts_with('\\') {
        return Err(format!("entrada absoluta rejeitada: {raw_name}"));
    }
    // padrao de letra de unidade C:...
    let bytes = normalized.as_bytes();
    if bytes.len() > 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return Err(format!("entrada com unidade rejeitada: {raw_name}"));
    }
    let p = Path::new(&normalized);
    let mut out = dest_root.to_path_buf();
    for comp in p.components() {
        match comp {
            Component::Normal(os) => out.push(os),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(format!("travessia '..' rejeitada: {raw_name}"));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("entrada absoluta rejeitada: {raw_name}"));
            }
        }
    }
    if !out.starts_with(dest_root) {
        return Err(format!("entrada escapa do destino: {raw_name}"));
    }
    Ok(out)
}

/// Revalida todo pai existente de `target` sob `dest_root`: um pai que e
/// symlink deve resolver para algum lugar ainda dentro de `dest_root`.
/// Isso bloqueia o zip-slip em dois passos (`a -> /etc`, depois `a/passwd`).
pub(crate) fn revalidate_parents(dest_root: &Path, target: &Path) -> Result<(), String> {
    let dest_canon = fs::canonicalize(dest_root).unwrap_or_else(|_| dest_root.to_path_buf());
    let mut cur = dest_root.to_path_buf();
    let rel = target
        .strip_prefix(dest_root)
        .map_err(|_| "alvo fora do destino".to_string())?;
    let comps: Vec<_> = rel.components().collect();
    for (i, comp) in comps.iter().enumerate() {
        if i + 1 == comps.len() {
            break; // last component is the entry itself
        }
        if let Component::Normal(os) = comp {
            cur.push(os);
            if let Ok(md) = fs::symlink_metadata(&cur) {
                if md.file_type().is_symlink() {
                    let resolved = fs::canonicalize(&cur)
                        .map_err(|_| format!("pai symlink irresolvivel: {}", cur.display()))?;
                    if !resolved.starts_with(&dest_canon) {
                        return Err(format!(
                            "pai symlink aponta para fora do destino: {}",
                            cur.display()
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// O alvo do symlink `link_target`, criado em `link_path`, resolveria
/// (lexicalmente) dentro de `dest_root`?
pub(crate) fn symlink_target_inside(
    dest_root: &Path,
    link_path: &Path,
    link_target: &Path,
) -> bool {
    let resolved = if link_target.is_absolute() {
        link_target.to_path_buf()
    } else {
        let parent = link_path.parent().unwrap_or(dest_root);
        // normalizacao lexical de pai/alvo sem tocar o filesystem
        let joined = parent.join(link_target);
        let mut out = PathBuf::new();
        for comp in joined.components() {
            match comp {
                Component::CurDir => {}
                Component::ParentDir => {
                    out.pop();
                }
                other => out.push(other.as_os_str()),
            }
        }
        out
    };
    let dest_abs = if dest_root.is_absolute() {
        dest_root.to_path_buf()
    } else {
        std::fs::canonicalize(dest_root).unwrap_or_else(|_| dest_root.to_path_buf())
    };
    resolved.starts_with(&dest_abs)
        || fs::canonicalize(dest_root)
            .map(|d| resolved.starts_with(d))
            .unwrap_or(false)
}

pub(crate) fn strip_special_mode(mode: u32) -> u32 {
    mode & 0o777
}

pub(crate) fn ensure_parent_dir(path: &Path) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| AppError::from_io(parent, "criar pasta", e))?;
    }
    Ok(())
}

pub(crate) fn report_progress(
    progress: &mut dyn FnMut(&OpProgress),
    current: &Path,
    files_done: u64,
    bytes_done: u64,
    total_files: Option<u64>,
    total_bytes: Option<u64>,
) {
    progress(&OpProgress {
        current: current.to_path_buf(),
        files_done,
        bytes_done,
        total_bytes,
        total_files,
    });
}

/// Extrai `archive` em `dest_dir` (criado se necessario). Um resultado
/// terminal; entradas ja extraidas permanecem no cancelamento
/// (doc 03, secao 6.3).
pub fn extract_archive(
    archive: &Path,
    dest_dir: &Path,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&OpProgress),
) -> AppResult<ExtractReport> {
    let format = detect_format(archive).ok_or_else(|| {
        AppError::Archive(format!("formato nao reconhecido: {}", archive.display()))
    })?;
    fs::create_dir_all(dest_dir)
        .map_err(|e| AppError::from_io(dest_dir, "criar destino da extracao", e))?;
    // o funil anti zip-slip compara contra um destino absoluto estavel
    let dest_abs = fs::canonicalize(dest_dir).unwrap_or_else(|_| dest_dir.to_path_buf());
    if dest_abs != dest_dir {
        // validate_entry_path junta sobre dest_root; usa o canonico para a
        // revalidacao de pais comparar equivalente com equivalente
        return extract_with_dest(archive, &dest_abs, format, cancelled, progress);
    }
    extract_with_dest(archive, dest_dir, format, cancelled, progress)
}

fn extract_with_dest(
    archive: &Path,
    dest: &Path,
    format: ArchiveFormat,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&OpProgress),
) -> AppResult<ExtractReport> {
    match format {
        ArchiveFormat::Zip => extract_zip(archive, dest, cancelled, progress),
        ArchiveFormat::Tar => {
            let f =
                fs::File::open(archive).map_err(|e| AppError::from_io(archive, "abrir tar", e))?;
            extract_tar(f, dest, cancelled, progress)
        }
        ArchiveFormat::TarGz => {
            let f = fs::File::open(archive)
                .map_err(|e| AppError::from_io(archive, "abrir tar.gz", e))?;
            let gz = flate2::read::GzDecoder::new(f);
            extract_tar(gz, dest, cancelled, progress)
        }
        ArchiveFormat::TarBz2
        | ArchiveFormat::TarXz
        | ArchiveFormat::SevenZ
        | ArchiveFormat::Rar => extract_external(archive, dest, format),
    }
}
