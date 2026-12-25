//! Operações de transferência de arquivos (doc 03, seções 4 e 5.4),
//! divididas por responsabilidade: `copy` (cópia e verificação),
//! `move` (rename mesmo-fs e cópia-verifica-apaga entre dispositivos) e
//! `remove` (exclusão permanente com walker próprio). Os tipos
//! compartilhados e os auxiliares ficam aqui.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};
use crate::name_validation::unique_name_in;

pub mod copy;
pub mod r#move;
pub mod remove;

pub use copy::{copy_path, verify_copy};
pub use r#move::move_into;
pub use remove::remove_tree;

pub const BLOCK: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictPolicy {
    /// Primeiro nome livre `(2)` (padrao para colar/duplicar/restaurar/extrair).
    RenameAutomatic,
    /// Sobrescreve arquivos; mescla diretorios recursivamente (secao 4.5).
    Replace,
    /// Pula itens em conflito.
    Skip,
    /// Falha o item com `AlreadyExists`.
    Fail,
}

#[derive(Debug, Clone)]
pub struct CopyOptions {
    pub conflict: ConflictPolicy,
    pub preserve_mode_times: bool,
    /// Teste/escapatória: pula o caminho rapido de `rename` mesmo no mesmo fs.
    pub force_copy: bool,
}

impl Default for CopyOptions {
    fn default() -> Self {
        Self {
            conflict: ConflictPolicy::RenameAutomatic,
            preserve_mode_times: true,
            force_copy: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct OpProgress {
    pub current: PathBuf,
    pub files_done: u64,
    pub bytes_done: u64,
    /// `None` quando uma pre-varredura nao foi feita; nunca inventado (doc 01, secao 5).
    pub total_bytes: Option<u64>,
    pub total_files: Option<u64>,
}

#[derive(Debug, Default)]
pub struct OpReport {
    /// Caminhos de destino criados por esta operacao (para limpeza parcial).
    pub created: Vec<PathBuf>,
    pub skipped: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, AppError)>,
    pub bytes: u64,
}

impl OpReport {
    pub fn ok(&self) -> bool {
        self.failed.is_empty()
    }
}

fn cancelled_err() -> AppError {
    AppError::Cancelled
}

/// Resolve o destino final de `desired_name` em `dest_dir` sob uma
/// politica de conflito. Retorna `None` quando a politica diz pular.
pub(crate) fn resolve_dest(
    dest_dir: &Path,
    desired_name: &str,
    src_is_dir: bool,
    policy: ConflictPolicy,
) -> AppResult<Option<PathBuf>> {
    let desired = dest_dir.join(desired_name);
    let exists = fs::symlink_metadata(&desired).is_ok();
    if !exists {
        return Ok(Some(desired));
    }
    match policy {
        ConflictPolicy::RenameAutomatic => {
            Ok(Some(dest_dir.join(unique_name_in(dest_dir, desired_name))))
        }
        ConflictPolicy::Skip => Ok(None),
        ConflictPolicy::Fail => Err(AppError::AlreadyExists { path: desired }),
        ConflictPolicy::Replace => {
            let dest_is_dir = fs::symlink_metadata(&desired)
                .map(|m| m.file_type().is_dir())
                .unwrap_or(false);
            if !src_is_dir && dest_is_dir {
                // arquivo sobre pasta: nunca (doc 03, secao 4.5)
                return Err(AppError::Other {
                    path: desired,
                    op: "substituir arquivo sobre pasta",
                    source: std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "destino e pasta",
                    ),
                });
            }
            Ok(Some(desired))
        }
    }
}
