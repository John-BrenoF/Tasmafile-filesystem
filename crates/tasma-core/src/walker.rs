//! Walker iterativo de arvore (doc 03, secao 4.2): pilha explicita, nunca recursao sem limite,
//! recursion, never follows symlinked directories by default, cycle guard by
//! `(dev, ino)` of visited directories.

use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::entry::{EntryKind, FileEntry};

/// Visita toda entrada sob `root` (incluindo o proprio `root` primeiro).
/// `root` vem primeiro; os filhos seguem em ordem de pilha (LIFO).
pub struct Walker {
    stack: Vec<PathBuf>,
    visited_dirs: HashSet<(u64, u64)>,
    pub follow_symlinks: bool,
}

impl Walker {
    pub fn new(root: PathBuf) -> Self {
        Self {
            stack: vec![root],
            visited_dirs: HashSet::new(),
            follow_symlinks: false,
        }
    }

    pub fn with_follow(mut self, follow: bool) -> Self {
        self.follow_symlinks = follow;
        self
    }
}

impl Iterator for Walker {
    type Item = FileEntry;

    fn next(&mut self) -> Option<FileEntry> {
        loop {
            let path = self.stack.pop()?;
            let md = match std::fs::symlink_metadata(&path) {
                Ok(md) => md,
                Err(_) => continue,
            };
            let mut entry = FileEntry::new(path.clone());
            entry.kind = EntryKind::from_mode(md.mode());
            entry.is_symlink = entry.kind == EntryKind::Symlink;
            entry.metadata = Some(crate::entry::FileMeta::from_metadata(&md));

            let descend = match entry.kind {
                EntryKind::Directory => true,
                EntryKind::Symlink if self.follow_symlinks => std::fs::metadata(&path)
                    .map(|m| m.is_dir())
                    .unwrap_or(false),
                _ => false,
            };

            if descend {
                // guarda de ciclo: nunca descer duas vezes no mesmo diretorio
                let id = (md.dev(), md.ino());
                if !self.visited_dirs.insert(id) {
                    return Some(entry);
                }
                if let Ok(rd) = std::fs::read_dir(&path) {
                    let mut children: Vec<PathBuf> =
                        rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
                    children.reverse();
                    self.stack.extend(children);
                }
            }
            return Some(entry);
        }
    }
}

/// Sum of regular-file lengths under `path` (symlinks not followed).
/// Retorna `None` quando cancelado antes de concluir.
pub fn dir_size(path: &Path, cancelled: &std::sync::atomic::AtomicBool) -> Option<u64> {
    use std::sync::atomic::Ordering;
    let mut total: u64 = 0;
    for entry in Walker::new(path.to_path_buf()) {
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        if entry.kind == EntryKind::File {
            if let Some(meta) = entry.metadata {
                total = total.saturating_add(meta.len);
            }
        }
    }
    Some(total)
}
