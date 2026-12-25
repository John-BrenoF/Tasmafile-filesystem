//! Operacoes de arquivo disparadas pela UI (doc 03): abrir, copiar,
//! mover, colar, duplicar, lixeira, restaurar, extrair e propriedades.
//! Tudo roda em workers via `start_op`; aqui so a orquestracao.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{ClipboardItem, Context};

use crate::app_state::{home_trash_root, spawn_op, trash_root_for_path, AppEvent, OpDone};
use crate::main_window::*;
use tasma_core::copy_move::{
    copy_path, move_into, remove_tree, ConflictPolicy, CopyOptions, OpProgress,
};
use tasma_core::entry::{EntryKind, FileEntry, FolderColorId};
use tasma_core::error::AppError;

/// Pré-varredura de totais (bytes, arquivos regulares) de uma fonte,
/// para a barra de progresso ser determinada durante copiar/mover.
fn scan_source_totals(source: &Path, cancelled: &AtomicBool) -> (u64, u64) {
    let (mut bytes, mut files) = (0u64, 0u64);
    for entry in tasma_core::walker::Walker::new(source.to_path_buf()) {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        if entry.kind == EntryKind::File {
            bytes += entry.metadata.map(|m| m.len).unwrap_or(0);
            files += 1;
        }
    }
    (bytes, files)
}

impl MainWindow {
    pub(crate) fn activate(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(entry) = self.index.get(&path).map(|&ix| self.entries[ix].clone()) else {
            return;
        };
        if entry.symlink_broken == Some(true) {
            self.status_msg = format!(
                "link quebrado: {} nao resolve para um destino existente",
                entry.display_name()
            );
            cx.notify();
            return;
        }
        let is_dir =
            entry.is_dir() || (entry.is_symlink && entry.symlink_target_is_dir == Some(true));
        if is_dir {
            self.navigate_to(Loc::Dir(path), true, true);
            cx.notify();
            return;
        }
        if entry.metadata.map(|m| m.mode & 0o111 != 0).unwrap_or(false)
            && entry.kind == EntryKind::File
        {
            self.status_msg = format!(
                "{} e executavel: duplo clique nao executa; use Abrir com / Propriedades",
                entry.display_name()
            );
            cx.notify();
            return;
        }
        let label = format!("abrindo {}", entry.display_name());
        let work_path = path.clone();
        self.start_op(&label, move |_token, _progress| {
            tasma_platform::open_with::open_path(&work_path)
                .map(|_| OpDone {
                    refresh: false,
                    ..OpDone::ok("aberto com o aplicativo associado")
                })
                .map_err(|e| e.to_string())
        });
        cx.notify();
    }

    /// Copia os caminhos selecionados (ou o focado) para a area de
    /// transferencia do sistema, um por linha quando ha varios.
    pub(crate) fn copy_paths_to_clipboard(&mut self, cx: &mut Context<Self>) {
        let mut paths = self.selected_paths();
        if paths.is_empty() {
            if let Some(f) = &self.selection.focus {
                paths = vec![f.clone()];
            }
        }
        if paths.is_empty() {
            return;
        }
        let text = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.status_msg = if paths.len() == 1 {
            "caminho copiado para a area de transferencia".to_string()
        } else {
            format!(
                "{} caminhos copiados para a area de transferencia",
                paths.len()
            )
        };
    }

    pub(crate) fn copy_selection(&mut self, cut: bool) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        self.clipboard = Some((paths, cut));
        self.status_msg = if cut {
            "itens cortados para mover".to_string()
        } else {
            "itens copiados".to_string()
        };
    }

    pub(crate) fn paste(&mut self, cx: &mut Context<Self>) {
        let Some((sources, cut)) = self.clipboard.clone() else {
            return;
        };
        let Some(dest_dir) = self.current_dir() else {
            self.status_msg = "nao e possivel colar na lixeira".to_string();
            cx.notify();
            return;
        };
        if cut {
            self.pending_clear_clipboard = true;
        }
        let mode = if cut {
            TransferMode::Move
        } else {
            TransferMode::Copy
        };
        self.transfer_paths(sources, dest_dir, mode, cx);
    }

    pub(crate) fn transfer_paths(
        &mut self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        mode: TransferMode,
        cx: &mut Context<Self>,
    ) {
        if sources.is_empty() {
            return;
        }
        let label = match mode {
            TransferMode::Copy => "copiar itens",
            TransferMode::Move => "mover itens",
            TransferMode::Auto => "soltar itens",
        };
        self.start_op(label, move |token, progress| {
            let opts = CopyOptions {
                conflict: ConflictPolicy::RenameAutomatic,
                ..Default::default()
            };
            // Totais para progresso determinado na barra de status.
            let totals: Vec<(u64, u64)> = sources
                .iter()
                .map(|s| scan_source_totals(s, token))
                .collect();
            let grand_bytes: u64 = totals.iter().map(|x| x.0).sum();
            let grand_files: u64 = totals.iter().map(|x| x.1).sum();
            let mut errors = Vec::new();
            let mut remaps = Vec::new();
            let mut copy_remaps = Vec::new();
            let (mut base_bytes, mut base_files) = (0u64, 0u64);
            for (idx, src) in sources.iter().enumerate() {
                if token.load(Ordering::Relaxed) {
                    return Err("cancelado pelo usuario".to_string());
                }
                let name = src
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let unique_dest = dest_dir.join(tasma_core::name_validation::unique_name_in(
                    &dest_dir, &name,
                ));
                let (src_bytes, src_files) = totals[idx];
                let (res, is_move) = {
                    let mut wrapped = |p: &OpProgress| {
                        progress(&OpProgress {
                            current: p.current.clone(),
                            files_done: base_files + p.files_done,
                            bytes_done: base_bytes + p.bytes_done,
                            total_bytes: Some(grand_bytes),
                            total_files: Some(grand_files),
                        });
                    };
                    match mode {
                        TransferMode::Copy => (
                            copy_path(src, &unique_dest, &opts, token, &mut wrapped)
                                .map(|rep| (src.clone(), unique_dest.clone(), rep.bytes)),
                            false,
                        ),
                        TransferMode::Move => (
                            move_into(src, &dest_dir, &opts, token, &mut wrapped)
                                .map(|dest| (src.clone(), dest, src_bytes)),
                            true,
                        ),
                        TransferMode::Auto => {
                            if same_device(src, &dest_dir) {
                                (
                                    move_into(src, &dest_dir, &opts, token, &mut wrapped)
                                        .map(|dest| (src.clone(), dest, src_bytes)),
                                    true,
                                )
                            } else {
                                (
                                    copy_path(src, &unique_dest, &opts, token, &mut wrapped)
                                        .map(|rep| (src.clone(), unique_dest.clone(), rep.bytes)),
                                    false,
                                )
                            }
                        }
                    }
                };
                match res {
                    Ok((old, new, actual_bytes)) => {
                        base_bytes += actual_bytes;
                        base_files += src_files;
                        if old != new {
                            if is_move {
                                remaps.push((old, new));
                            } else {
                                copy_remaps.push((old, new));
                            }
                        }
                    }
                    Err(AppError::Cancelled) => return Err("cancelado pelo usuario".to_string()),
                    Err(e) => errors.push(format!("{}: {e}", src.display())),
                }
            }
            Ok(OpDone {
                message: match mode {
                    TransferMode::Move => "itens movidos".into(),
                    TransferMode::Copy => "itens copiados".into(),
                    TransferMode::Auto => "itens transferidos".into(),
                },
                errors,
                refresh: true,
                remaps,
                copy_remaps,
                focus_path: None,
                navigate_to: None,
            })
        });
        cx.notify();
    }

    /// Tratador de soltura compartilhado por linhas de pasta, itens da
    /// sidebar, segmentos do breadcrumb e o fundo da area de arquivos.
    pub(crate) fn drop_paths_into(
        &mut self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        mode: TransferMode,
        cx: &mut Context<Self>,
    ) {
        if !dest_dir.is_dir() {
            self.status_msg = format!("destino nao e uma pasta valida: {}", dest_dir.display());
            cx.notify();
            return;
        }
        let filtered: Vec<PathBuf> = sources
            .into_iter()
            .filter(|s| s.parent() != Some(dest_dir.as_path()) && s != &dest_dir)
            .collect();
        if filtered.is_empty() {
            self.status_msg = "os itens ja estao nesta pasta".to_string();
            cx.notify();
            return;
        }
        self.transfer_paths(filtered, dest_dir, mode, cx);
    }

    pub(crate) fn duplicate_selection(&mut self, cx: &mut Context<Self>) {
        let sources = self.selected_paths();
        let Some(dest_dir) = self.current_dir() else {
            return;
        };
        if sources.is_empty() {
            return;
        }
        self.start_op("duplicar", move |token, progress| {
            let opts = CopyOptions::default();
            let mut errors = Vec::new();
            let mut first_dest: Option<PathBuf> = None;
            for src in &sources {
                let name = src
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let dest = dest_dir.join(tasma_core::name_validation::unique_name_in(
                    &dest_dir, &name,
                ));
                match copy_path(src, &dest, &opts, token, progress) {
                    Ok(_) => {
                        if first_dest.is_none() {
                            first_dest = Some(dest);
                        }
                    }
                    Err(AppError::Cancelled) => return Err("cancelado pelo usuario".into()),
                    Err(e) => errors.push(format!("{}: {e}", src.display())),
                }
            }
            Ok(OpDone {
                message: "duplicado".into(),
                errors,
                refresh: true,
                remaps: Vec::new(),
                copy_remaps: Vec::new(),
                focus_path: first_dest,
                navigate_to: None,
            })
        });
        cx.notify();
    }

    pub(crate) fn trash_selection(&mut self, cx: &mut Context<Self>) {
        if matches!(self.loc, Loc::Trash) {
            self.dialog = Some(Dialog::ConfirmPermanent {
                items: self.selected_paths(),
            });
            cx.notify();
            return;
        }
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        self.start_op("mover para a lixeira", move |token, _progress| {
            let mut errors = Vec::new();
            for p in &paths {
                if token.load(Ordering::Relaxed) {
                    return Err("cancelado pelo usuario".into());
                }
                let root = trash_root_for_path(p);
                if let Err(e) = tasma_core::trash::move_to_trash(p, &root) {
                    errors.push(format!("{}: {e}", p.display()));
                }
            }
            Ok(OpDone {
                message: "movido para a lixeira".into(),
                errors,
                refresh: true,
                remaps: Vec::new(),
                copy_remaps: Vec::new(),
                focus_path: None,
                navigate_to: None,
            })
        });
        cx.notify();
    }

    pub(crate) fn confirm_permanent_delete(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::ConfirmPermanent { items }) = self.dialog.take() else {
            return;
        };
        let in_trash = matches!(self.loc, Loc::Trash);
        let root = home_trash_root();
        self.start_op("excluir permanentemente", move |token, progress| {
            let mut errors = Vec::new();
            for p in &items {
                if token.load(Ordering::Relaxed) {
                    return Err("cancelado pelo usuario".into());
                }
                let res = if in_trash {
                    let name = p
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    tasma_core::trash::delete_trashed_permanently(&root, &name)
                } else {
                    remove_tree(p, token, progress).map(|_| ())
                };
                if let Err(e) = res {
                    errors.push(format!("{}: {e}", p.display()));
                }
            }
            Ok(OpDone {
                message: "exclusao permanente concluida".into(),
                errors,
                refresh: true,
                remaps: Vec::new(),
                copy_remaps: Vec::new(),
                focus_path: None,
                navigate_to: None,
            })
        });
        cx.notify();
    }

    pub(crate) fn restore_selection(&mut self, cx: &mut Context<Self>) {
        let entries = self.selected_entries();
        if entries.is_empty() {
            return;
        }
        let root = home_trash_root();
        let pairs: Vec<(String, Option<PathBuf>)> = entries
            .iter()
            .map(|e| {
                (
                    e.name.to_string_lossy().into_owned(),
                    e.trash_original.clone(),
                )
            })
            .collect();
        self.start_op("restaurar", move |token, _progress| {
            let mut errors = Vec::new();
            let mut remaps = Vec::new();
            for (name, original) in &pairs {
                if token.load(Ordering::Relaxed) {
                    return Err("cancelado pelo usuario".into());
                }
                match tasma_core::trash::restore(&root, name) {
                    Ok(dest) => {
                        if let Some(orig) = original {
                            if &dest != orig {
                                remaps.push((orig.clone(), dest));
                            }
                        }
                    }
                    Err(e) => errors.push(format!("{name}: {e}")),
                }
            }
            Ok(OpDone {
                message: "restaurado".into(),
                errors,
                refresh: true,
                remaps,
                copy_remaps: Vec::new(),
                focus_path: None,
                navigate_to: None,
            })
        });
        cx.notify();
    }

    pub(crate) fn empty_trash(&mut self, cx: &mut Context<Self>) {
        let root = home_trash_root();
        self.start_op("esvaziar lixeira", move |token, _progress| {
            if token.load(Ordering::Relaxed) {
                return Err("cancelado pelo usuario".into());
            }
            tasma_core::trash::empty_trash(&root)
                .map(|_| OpDone::ok("lixeira esvaziada"))
                .map_err(|e| e.to_string())
        });
        cx.notify();
    }

    /// Compacta a selecao atual no diretorio corrente, no formato dado.
    pub(crate) fn compress_selected(
        &mut self,
        format: tasma_core::archive::ArchiveFormat,
        cx: &mut Context<Self>,
    ) {
        let sources = self.selected_paths();
        let Some(dir) = self.current_dir() else {
            self.status_msg = "selecione itens dentro de uma pasta para compactar".to_string();
            cx.notify();
            return;
        };
        if sources.is_empty() {
            return;
        }
        let base_name = if sources.len() == 1 {
            sources[0]
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "arquivo".to_string())
        } else {
            dir.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "arquivo".to_string())
        };
        let ext = match format {
            tasma_core::archive::ArchiveFormat::Zip => "zip",
            tasma_core::archive::ArchiveFormat::SevenZ => "7z",
            tasma_core::archive::ArchiveFormat::Tar => "tar",
            tasma_core::archive::ArchiveFormat::TarGz => "tar.gz",
            tasma_core::archive::ArchiveFormat::TarBz2 => "tar.bz2",
            tasma_core::archive::ArchiveFormat::TarXz => "tar.xz",
            tasma_core::archive::ArchiveFormat::Rar => "rar",
        };
        let dest_name =
            tasma_core::name_validation::unique_name_in(&dir, &format!("{base_name}.{ext}"));
        let dest = dir.join(dest_name);
        self.start_op("compactar", move |token, progress| {
            let totals: Vec<(u64, u64)> = sources
                .iter()
                .map(|s| scan_source_totals(s, token))
                .collect();
            let grand_bytes: u64 = totals.iter().map(|x| x.0).sum();
            let grand_files: u64 = totals.iter().map(|x| x.1).sum();
            let mut wrapped = |p: &OpProgress| {
                progress(&OpProgress {
                    current: p.current.clone(),
                    files_done: p.files_done,
                    bytes_done: p.bytes_done,
                    total_bytes: Some(grand_bytes),
                    total_files: Some(grand_files),
                });
            };
            tasma_core::archive::compress::compress_paths(
                &sources,
                &dest,
                format,
                token,
                &mut wrapped,
            )
            .map(|rep| OpDone {
                message: format!(
                    "compactado: {}",
                    dest.file_name().unwrap_or_default().to_string_lossy()
                ),
                errors: rep
                    .failed
                    .iter()
                    .map(|(p, e)| format!("{}: {e}", p.display()))
                    .collect(),
                refresh: true,
                remaps: Vec::new(),
                copy_remaps: Vec::new(),
                focus_path: Some(dest.clone()),
                navigate_to: None,
            })
            .map_err(|e| e.to_string())
        });
        cx.notify();
    }

    pub(crate) fn extract_here(&mut self, archive: PathBuf, cx: &mut Context<Self>) {
        let Some(dest_dir) = self.current_dir() else {
            return;
        };
        let base = archive
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "extraido".to_string());
        let stem = tasma_core::name_validation::split_compound_ext(&base)
            .0
            .to_string();
        let dest_name = tasma_core::name_validation::unique_name_in(&dest_dir, &stem);
        let dest = dest_dir.join(&dest_name);
        self.pending_navigate = Some(dest.clone());
        self.start_op("extrair", move |token, progress| {
            tasma_core::archive::extract_archive(&archive, &dest, token, progress)
                .map(|report| {
                    let mut msg =
                        format!("extraido para {}", crate::main_window::short_path(&dest));
                    if !report.skipped_entries.is_empty() {
                        msg.push_str(&format!(
                            " ({} entradas recusadas)",
                            report.skipped_entries.len()
                        ));
                    }
                    OpDone {
                        message: msg,
                        errors: report.skipped_entries,
                        refresh: false,
                        remaps: Vec::new(),
                        copy_remaps: Vec::new(),
                        focus_path: None,
                        navigate_to: None,
                    }
                })
                .map_err(|e| e.to_string())
        });
        cx.notify();
    }

    pub(crate) fn open_properties(&mut self, entry: FileEntry, cx: &mut Context<Self>) {
        let needs_size = entry.is_dir();
        self.dialog = Some(Dialog::Properties {
            entry: Box::new(entry.clone()),
            dir_size: None,
        });
        if needs_size {
            let path = entry.path.clone();
            let bus = self.bus_tx.clone();
            std::thread::spawn(move || {
                let token = AtomicBool::new(false);
                let size = tasma_core::walker::dir_size(&path, &token);
                let _ = bus.send(AppEvent::DirSize { path, size });
            });
        }
        cx.notify();
    }

    pub(crate) fn set_folder_color(
        &mut self,
        path: PathBuf,
        color: Option<FolderColorId>,
        cx: &mut Context<Self>,
    ) {
        let devino = self
            .index
            .get(&path)
            .and_then(|&ix| self.entries[ix].metadata.map(|m| (m.dev, m.ino)))
            .or_else(|| {
                std::fs::symlink_metadata(&path).ok().map(|m| {
                    use std::os::unix::fs::MetadataExt;
                    (m.dev(), m.ino())
                })
            });
        self.org.set_color(&path, color, devino);
        self.persist_org();
        if let Some(&ix) = self.index.get(&path) {
            self.entries[ix].color = color;
        }
        // sidebar/breadcrumb usam o mesmo banco; repintar basta porque
        // they read org on render
        self.status_msg = match color {
            Some(c) => format!("cor da pasta: {}", c.label_pt()),
            None => "cor da pasta removida".to_string(),
        };
        cx.notify();
    }

    // editores

    pub(crate) fn start_op<F>(&mut self, label: &str, work: F)
    where
        F: FnOnce(&AtomicBool, &mut dyn FnMut(&OpProgress)) -> Result<OpDone, String>
            + Send
            + 'static,
    {
        let id = self.next_op_id();
        let token = spawn_op(self.bus_tx.clone(), id, label.to_string(), work);
        self.op = Some(OpUi {
            id,
            label: label.to_string(),
            progress: OpProgress::default(),
            token,
            started: std::time::Instant::now(),
        });
        self.status_msg = format!("{label}...");
    }

    // operações

    pub(crate) fn next_op_id(&mut self) -> u64 {
        self.next_op_id += 1;
        self.next_op_id
    }
}

#[cfg(test)]
mod totals_tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn scan_totals_counts_regular_files_only() {
        let base = std::env::temp_dir().join(format!("tasma-totals-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("a.bin"), vec![0u8; 100]).unwrap();
        std::fs::write(base.join("sub/b.bin"), vec![0u8; 50]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("a.bin", base.join("link")).unwrap();
        let cancelled = AtomicBool::new(false);
        let (bytes, files) = scan_source_totals(&base, &cancelled);
        assert_eq!(files, 2);
        assert_eq!(bytes, 150);
        let (one_bytes, one_files) = scan_source_totals(&base.join("a.bin"), &cancelled);
        assert_eq!((one_bytes, one_files), (100, 1));
        let _ = std::fs::remove_dir_all(&base);
    }
}
