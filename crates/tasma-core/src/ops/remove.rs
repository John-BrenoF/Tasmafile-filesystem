//! Exclusão permanente com walker próprio (doc 03, seção 5.4).

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{AppError, AppResult};

use super::{cancelled_err, OpProgress, OpReport};

/// Remocao permanente com walker proprio (doc 03, secao 5.4). Diretorios
/// somente-leitura sao tornados gravaveis pelo dono quando necessario;
/// falhas sao coletadas por item e nunca abortam os demais.
pub fn remove_tree(
    root: &Path,
    cancelled: &AtomicBool,
    progress: &mut dyn FnMut(&OpProgress),
) -> AppResult<OpReport> {
    let mut report = OpReport::default();
    let mut state = OpProgress {
        current: root.to_path_buf(),
        ..Default::default()
    };

    // coleta em pos-ordem primeiro para o cancelamento reportar o que resta
    let mut all: Vec<crate::entry::FileEntry> = Vec::new();
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    let mut visited: std::collections::HashSet<(u64, u64)> = std::collections::HashSet::new();
    while let Some(p) = stack.pop() {
        if cancelled.load(Ordering::Relaxed) {
            return Err(cancelled_err());
        }
        let md = match fs::symlink_metadata(&p) {
            Ok(m) => m,
            Err(e) => {
                report
                    .failed
                    .push((p.clone(), AppError::from_io(&p, "ler item", e)));
                continue;
            }
        };
        let mut entry = crate::entry::FileEntry::new(p.clone());
        entry.kind = crate::entry::EntryKind::from_mode(md.mode());
        entry.metadata = Some(crate::entry::FileMeta::from_metadata(&md));
        if entry.kind == crate::entry::EntryKind::Directory {
            if !visited.insert((md.dev(), md.ino())) {
                continue;
            }
            if let Ok(rd) = fs::read_dir(&p) {
                for child in rd.filter_map(|e| e.ok()) {
                    stack.push(child.path());
                }
            }
        }
        all.push(entry);
    }

    // mais profundos primeiro
    all.sort_by_key(|e| std::cmp::Reverse(e.path.components().count()));
    for entry in all {
        if cancelled.load(Ordering::Relaxed) {
            return Err(cancelled_err());
        }
        state.current = entry.path.clone();
        progress(&state);
        let res = match entry.kind {
            crate::entry::EntryKind::Directory => {
                // garante escrita para os filhos poderem ser removidos (ja feito)
                let _ = make_writable_dir(&entry.path);
                fs::remove_dir(&entry.path)
            }
            _ => {
                if let Some(parent) = entry.path.parent() {
                    let _ = make_writable_dir(parent);
                }
                fs::remove_file(&entry.path)
            }
        };
        match res {
            Ok(()) => {
                report.created.push(entry.path.clone()); // here: removed paths
                state.files_done += 1;
            }
            Err(e) => report.failed.push((
                entry.path.clone(),
                AppError::from_io(&entry.path, "excluir", e),
            )),
        }
    }
    Ok(report)
}

fn make_writable_dir(dir: &Path) -> std::io::Result<()> {
    let md = fs::metadata(dir)?;
    let mode = md.mode();
    if mode & 0o200 == 0 {
        fs::set_permissions(dir, fs::Permissions::from_mode(mode | 0o200))?;
    }
    Ok(())
}
