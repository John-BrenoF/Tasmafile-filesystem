//! Barramento de eventos do app (doc 01): canal limitado entre os
//! workers de fundo e o loop de polling da UI. Os workers recebem
//! apenas caminhos/opcoes e um remetente — nunca entidades GPUI.

use std::path::PathBuf;
use std::sync::mpsc::SyncSender;

use tasma_core::copy_move::OpProgress;
use tasma_core::entry::FileEntry;
use tasma_core::scanner::ScanEvent;

/// Tudo que o loop de polling da UI drena do barramento.
pub enum AppEvent {
    Scan(ScanEvent),
    /// Lotes (path, entrada com metadados carregados) do enriquecimento.
    Enriched(Vec<FileEntry>),
    EnrichedFinished {
        generation: u64,
    },
    DirSize {
        path: PathBuf,
        size: Option<u64>,
    },
    MountsChanged(Vec<tasma_platform::mounts::Mount>),
    FlatpakAppsChanged(Vec<tasma_platform::flatpak::FlatpakApp>),
    ThumbReady {
        generation: u64,
        path: PathBuf,
        key: String,
        bytes: Vec<u8>,
    },
    OpProgress {
        id: u64,
        progress: OpProgress,
    },
    OpFinished {
        id: u64,
        done: OpDone,
    },
    WatchChanged(Vec<PathBuf>),
}

/// Desfecho de uma operacao de fundo (exatamente um por operacao).
#[derive(Debug, Clone)]
pub struct OpDone {
    pub message: String,
    pub errors: Vec<String>,
    /// Atualiza a listagem atual quando a operacao a tocou.
    pub refresh: bool,
    /// Remapeamentos de prefixo `(antigo, novo)` para o banco de organizacao.
    pub remaps: Vec<(PathBuf, PathBuf)>,
    /// Copias de prefixo (a copia herda cores/tags; a origem mantem as dela).
    pub copy_remaps: Vec<(PathBuf, PathBuf)>,
    /// Path to select/focus after refresh (e.g. duplicate target).
    pub focus_path: Option<PathBuf>,
    /// Navega para este caminho quando a operacao termina (ex.: o
    /// mountpoint retornado ao montar um drive removivel).
    pub navigate_to: Option<PathBuf>,
}

impl OpDone {
    pub fn ok(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            errors: Vec::new(),
            refresh: true,
            remaps: Vec::new(),
            copy_remaps: Vec::new(),
            focus_path: None,
            navigate_to: None,
        }
    }
}

pub type BusSender = SyncSender<AppEvent>;

pub fn bus() -> (BusSender, std::sync::mpsc::Receiver<AppEvent>) {
    std::sync::mpsc::sync_channel(1024)
}
