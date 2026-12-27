//! tasma-core: motor de filesystem do gerenciador tasmafile.
//!
//! No GPUI dependency by design (doc 01): this crate can be tested without
//! opening a window and reused by a future headless mode.

pub mod archive;
pub mod entry;
pub mod error;
pub mod mime;
pub mod name_validation;
pub mod ops;
pub mod organization;
pub mod scanner;
pub mod trash;
pub mod update_check;
pub mod view;
pub mod walker;

pub use ops::{
    copy_path, move_into, remove_tree, ConflictPolicy, CopyOptions, OpProgress, OpReport,
};

/// Fachada de compatibilidade: a API histórica de `copy_move` agora
/// vive em `ops::{copy, move, remove}`.
pub mod copy_move {
    pub use crate::ops::{
        copy_path, move_into, remove_tree, verify_copy, ConflictPolicy, CopyOptions, OpProgress,
        OpReport, BLOCK,
    };
}
pub use entry::{EntryKind, FileEntry, FileMeta, FolderColorId};
pub use error::{AppError, AppResult};
pub use organization::OrganizationStore;
pub use scanner::{scan_dir, scan_dir_sync, ScanEvent};
pub use view::{SelectionState, SortKey, SortParams};
