//! Aplicacao de eventos dos workers na entidade (doc 01, secao 4):
//! geracoes, enriquecimento, desfecho de operacoes e montagens.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};

use gpui::{Context, ScrollStrategy};

use crate::app_state::{AppEvent, OpDone};
use crate::config::save_config;
use crate::main_window::*;
use tasma_core::copy_move::OpProgress;
use tasma_core::entry::FileEntry;
use tasma_core::scanner::ScanEvent;
use tasma_core::view::{format_size, SortKey};

/// Percentual inteiro do progresso (0..=100) ou -1 quando indeterminado:
/// so muda quando a barra visivel realmente muda.
fn percent_bucket_of(p: &OpProgress) -> i32 {
    match p.total_bytes {
        Some(total) if total > 0 => {
            tasma_platform::icons::percent_bucket(p.bytes_done, total) as i32
        }
        _ => -1,
    }
}

impl MainWindow {
    pub(crate) fn drain_events(
        &mut self,
        rx: &Arc<Mutex<mpsc::Receiver<AppEvent>>>,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        let guard = rx.lock().unwrap();
        loop {
            match guard.try_recv() {
                Ok(AppEvent::Scan(ev)) => {
                    changed = true;
                    self.apply_scan(ev, cx);
                }
                Ok(AppEvent::Enriched(entries)) => {
                    changed = true;
                    self.apply_enriched(entries);
                }
                Ok(AppEvent::EnrichedFinished { generation }) => {
                    if generation == self.generation
                        && matches!(self.sort.key, SortKey::Size | SortKey::Modified)
                    {
                        changed = true;
                        self.sort_entries_now();
                    }
                }
                Ok(AppEvent::DirSize { path, size }) => {
                    if let Some(Dialog::Properties { entry, dir_size }) = &mut self.dialog {
                        if entry.path == path {
                            *dir_size = Some(match size {
                                Some(n) => format_size(n),
                                None => "cancelado".to_string(),
                            });
                            changed = true;
                        }
                    }
                }
                Ok(AppEvent::OpProgress { id, progress }) => {
                    if let Some(op) = &mut self.op {
                        if op.id == id {
                            let prev = percent_bucket_of(&op.progress);
                            let next = percent_bucket_of(&progress);
                            op.progress = progress;
                            // So redesenha se o percentual inteiro mudou
                            // (o worker ja coalesce; isto e a rede de seguranca).
                            if prev != next {
                                changed = true;
                            }
                        }
                    }
                }
                Ok(AppEvent::OpFinished { id, done }) => {
                    changed = true;
                    self.apply_op_finished(id, done, cx);
                }
                Ok(AppEvent::MountsChanged(mounts)) => {
                    if mounts != self.mounts {
                        let prev_targets: HashSet<PathBuf> =
                            self.mounts.iter().map(|m| m.target.clone()).collect();
                        self.mounts = mounts;
                        for m in &self.mounts {
                            if m.mounted && m.removable && !prev_targets.contains(&m.target) {
                                let label = if !m.label.is_empty() {
                                    m.label.clone()
                                } else {
                                    m.target
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| m.target.to_string_lossy().into_owned())
                                };
                                crate::notifications::notify_mount_connected(
                                    &label,
                                    &m.target.to_string_lossy(),
                                );
                            }
                        }
                        self.refresh_volume_stats();
                        changed = true;
                        // volume removido sob nossos pes: sobe para o ancestral
                        // existente mais proximo em vez de uma listagem fantasma
                        if let Loc::Dir(cur) = self.loc.clone() {
                            if !cur.exists() {
                                let mut probe = cur.clone();
                                let mut found = None;
                                while probe.pop() {
                                    if probe.is_dir() {
                                        found = Some(probe.clone());
                                        break;
                                    }
                                }
                                if let Some(anc) = found {
                                    self.status_msg =
                                        format!("volume removido; voce esta em {}", anc.display());
                                    self.navigate_to(Loc::Dir(anc), false, true);
                                }
                            }
                        }
                    }
                }
                Ok(AppEvent::FlatpakAppsChanged(apps)) => {
                    if apps != self.flatpak_apps {
                        self.flatpak_apps = apps;
                        changed = true;
                    }
                }
                Ok(AppEvent::ThumbReady {
                    generation,
                    path,
                    key,
                    bytes,
                }) => {
                    if generation == self.generation {
                        self.assets.insert_asset(key.clone(), bytes);
                        self.thumbs.insert(path, key);
                        changed = true;
                    }
                }
                Ok(AppEvent::WatchChanged(paths)) => {
                    // Durante operacao ou edicao nao tocamos a lista:
                    // o download atualiza o arquivo no lugar (sem
                    // rescan destrutivo) e o OpFinished reconstrói no fim.
                    if self.op.is_some()
                        || self.loading
                        || self.dialog.is_some()
                        || self.editing.is_some()
                        || self.marquee.is_some()
                    {
                        // Marca para o fim do drain; nada de repaint.
                    } else if !paths.is_empty() {
                        self.apply_watch_soft_refresh(&paths);
                        changed = true;
                    }
                }
                Err(_) => break,
            }
        }
        drop(guard);
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn apply_scan(&mut self, ev: ScanEvent, _cx: &mut Context<Self>) {
        if ev.generation() != self.generation {
            return;
        }
        match ev {
            ScanEvent::Started { .. } => {}
            ScanEvent::Batch { entries, .. } => {
                // pastas primeiro em cada lote que chega (doc 02, secao 10)
                let mut batch = entries;
                if !matches!(self.loc, Loc::Trash) {
                    batch.sort_by_key(|e| if e.is_dir() { 0 } else { 1 });
                }
                for mut entry in batch {
                    self.enrich_org(&mut entry);
                    let ix = self.entries.len();
                    self.index.insert(entry.path.clone(), ix);
                    // Ocultos so entram na visao (inclusive na busca) com
                    // a opcao "mostrar ocultos" ativa; as entradas ficam
                    // guardadas para aparecerem ao ativar a opcao.
                    if (self.show_hidden || !entry.is_hidden()) && self.passes_filter(&entry) {
                        self.view.push(ix);
                    }
                    self.entries.push(entry);
                    self.total_seen += 1;
                }
            }
            ScanEvent::Finished { total, .. } => {
                self.loading = false;
                self.total_seen = total;
                match &self.loc {
                    Loc::Trash => self.rebuild_view(),
                    Loc::Search { query, .. } => {
                        let q = query.clone();
                        self.sort_search_results(&q);
                    }
                    _ => self.sort_entries_now(),
                }
                self.selection
                    .prune(&self.entries.iter().map(|e| e.path.clone()).collect());
                if let Some(focus) = self.pending_focus.take() {
                    if let Some(pos) = self
                        .view
                        .iter()
                        .position(|&ix| self.entries[ix].path == focus)
                    {
                        self.selection.select_only(focus);
                        let row = self.row_of_view_pos(pos);
                        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
                    }
                }
                let loc = self.loc.clone();
                save_config(self.show_hidden, self.mode, &loc, self.theme_kind);
                self.maybe_spawn_thumbs();
                self.refresh_volume_stats();
            }
            ScanEvent::Failed { error, .. } => {
                self.loading = false;
                self.scan_error = Some(error.to_string());
            }
        }
    }

    /// Atualizacao suave da pasta atual: rele os filhos do `Loc::Dir`
    /// (ou `files/` da lixeira) e mescla no lugar — sem limpar a lista,
    /// sem perder selecao/foco/rolagem. Entradas sumidas sao podadas;
    /// existentes soh trocam metadados; novas entram no fim e a view e
    /// reordenada. Usada no fim de operacoes e pelo watcher (fora de
    /// operacao), para o download nunca redesenhar a tela toda.
    pub(crate) fn soft_refresh_current(&mut self) {
        let dir = match &self.loc {
            Loc::Dir(p) => p.clone(),
            Loc::Trash => crate::app_state::home_trash_root().join("files"),
            // Busca/cor sao visoes derivadas: nao ha pasta para reler aqui.
            Loc::Color(_) | Loc::Search { .. } => return,
        };
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return;
        };
        let mut fresh: Vec<FileEntry> = Vec::new();
        for de in rd.flatten() {
            let path = de.path();
            let Some(ft) = de.file_type().ok() else {
                continue;
            };
            let mut e = FileEntry::cheap(path.clone(), de.file_name(), ft);
            e.load_metadata();
            if e.metadata.is_some() {
                let name = e.name.to_string_lossy().into_owned();
                e.mime = tasma_core::mime::resolve_mime(
                    &e.path,
                    &name,
                    e.kind == tasma_core::EntryKind::File,
                );
            }
            if matches!(self.loc, Loc::Trash) {
                if let Some(key) = e.path.file_name().and_then(|n| n.to_str()) {
                    if let Ok(items) =
                        tasma_core::trash::list_trash(&crate::app_state::home_trash_root())
                    {
                        if let Some(item) = items.iter().find(|i| i.file_name == key) {
                            e.trash_original = item.original.clone();
                            e.trash_deleted = item.deleted.clone();
                        }
                    }
                }
            }
            fresh.push(e);
        }
        let fresh_paths: HashSet<PathBuf> = fresh.iter().map(|e| e.path.clone()).collect();
        // Podar sumidos (de tras para frente para os indices valerem).
        let mut ix = self.entries.len();
        while ix > 0 {
            ix -= 1;
            if !fresh_paths.contains(&self.entries[ix].path) {
                self.entries.remove(ix);
            }
        }
        self.index = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.path.clone(), i))
            .collect();
        for mut entry in fresh {
            if let Some(&slot_ix) = self.index.get(&entry.path) {
                let slot = &mut self.entries[slot_ix];
                slot.kind = entry.kind;
                slot.metadata = entry.metadata;
                slot.mime = entry.mime;
                slot.symlink_broken = entry.symlink_broken;
                slot.symlink_target_is_dir = entry.symlink_target_is_dir;
                slot.is_symlink = entry.is_symlink;
                let devino = slot.metadata.map(|m| (m.dev, m.ino));
                slot.color = self.org.color_for(&slot.path, devino);
                slot.tags = self.org.tags_for(&slot.path);
            } else {
                self.enrich_org(&mut entry);
                let ix = self.entries.len();
                self.index.insert(entry.path.clone(), ix);
                self.entries.push(entry);
            }
        }
        match &self.loc {
            Loc::Trash => self.rebuild_view(),
            Loc::Search { query, .. } => {
                let q = query.clone();
                self.sort_search_results(&q);
            }
            _ => self.sort_entries_now(),
        }
        self.total_seen = self.entries.len();
        self.selection
            .prune(&self.entries.iter().map(|e| e.path.clone()).collect());
        self.maybe_spawn_thumbs();
    }

    /// Refresh suave disparado pelo watcher: soh atualiza metadados dos
    /// caminhos alterados (o arquivo em download muda de tamanho no
    /// lugar) e poda/entra apenas o necessario, sem reordenar a tela.
    pub(crate) fn apply_watch_soft_refresh(&mut self, paths: &[PathBuf]) {
        let mut changed_now = false;
        for p in paths {
            if let Some(&ix) = self.index.get(p) {
                let mut probe = FileEntry::new(p.clone());
                probe.load_metadata();
                if probe.metadata.is_some() {
                    let slot = &mut self.entries[ix];
                    slot.metadata = probe.metadata;
                    slot.mime = probe.mime;
                    changed_now = true;
                }
            }
        }
        if changed_now {
            // Mesma ordem, mesmos indices: soh os tamanhos mudam.
            let names = self.tags_map();
            let show_hidden = self.show_hidden;
            self.view = (0..self.entries.len())
                .filter(|&ix| {
                    let e = &self.entries[ix];
                    (show_hidden || !e.is_hidden())
                        && tasma_core::view::matches_filter(e, &self.filter, &|id| {
                            names.get(&id).cloned()
                        })
                })
                .collect();
        }
    }

    pub(crate) fn apply_enriched(&mut self, entries: Vec<FileEntry>) {
        for incoming in entries {
            let Some(&ix) = self.index.get(&incoming.path) else {
                continue;
            };
            let slot = &mut self.entries[ix];
            slot.metadata = incoming.metadata;
            slot.symlink_broken = incoming.symlink_broken;
            slot.symlink_target_is_dir = incoming.symlink_target_is_dir;
            slot.mime = incoming.mime;
            slot.kind = incoming.kind;
            slot.is_symlink = incoming.is_symlink;
            // lazy (dev,ino) validation of a displayed color (doc 04 1.2)
            let devino = slot.metadata.map(|m| (m.dev, m.ino));
            slot.color = self.org.color_for(&slot.path, devino);
        }
    }

    pub(crate) fn apply_op_finished(&mut self, id: u64, done: OpDone, cx: &mut Context<Self>) {
        let op_info = self
            .op
            .as_ref()
            .filter(|o| o.id == id)
            .map(|o| (o.label.clone(), o.started.elapsed()));
        if self.op.as_ref().map(|o| o.id) == Some(id) {
            self.op = None;
        }
        for (old, new) in &done.remaps {
            self.org.remap_prefix(old, new);
            self.pin_valid = self
                .org
                .pin_paths()
                .into_iter()
                .filter(|p| p.exists())
                .collect();
            self.apply_remap_to_nav(old, new);
        }
        for (old, new) in &done.copy_remaps {
            self.org.copy_prefix(old, new);
        }
        if !done.remaps.is_empty() || !done.copy_remaps.is_empty() {
            self.persist_org();
        }
        let mut msg = done.message.clone();
        if !done.errors.is_empty() {
            msg = format!("{} ({})", done.message, done.errors.join("; "));
        }
        if self.pending_clear_clipboard {
            self.pending_clear_clipboard = false;
            if done.errors.is_empty() {
                if let Some((_, true)) = &self.clipboard {
                    self.clipboard = None;
                }
            }
        }
        self.status_msg = msg;
        if let Some((label, elapsed)) = &op_info {
            crate::notifications::notify_op_finished(label, &done.message, &done.errors, *elapsed);
        }
        if let Some(p) = done.focus_path.clone() {
            self.pending_focus = Some(p);
        }
        if let Some(dest) = done.navigate_to.clone() {
            self.pending_navigate = Some(dest);
        }
        if done.refresh && self.pending_navigate.is_none() {
            // Atualizacao suave no lugar (sem limpar a lista): preserva
            // selecao/foco/rolagem e nao pisca a tela ao concluir.
            self.soft_refresh_current();
            if let Some(focus) = self.pending_focus.clone() {
                if let Some(pos) = self
                    .view
                    .iter()
                    .position(|&ix| self.entries[ix].path == focus)
                {
                    self.selection.select_only(focus);
                    let row = self.row_of_view_pos(pos);
                    self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
                }
            }
        }
        if let Some(dest) = self.pending_navigate.take() {
            self.navigate_to(Loc::Dir(dest), true, true);
        }
        let _ = cx;
    }

    pub(crate) fn apply_remap_to_nav(&mut self, old: &Path, new: &Path) {
        fn remap(p: &Path, old: &Path, new: &Path) -> PathBuf {
            if p == old {
                new.to_path_buf()
            } else if let Ok(rest) = p.strip_prefix(old) {
                new.join(rest)
            } else {
                p.to_path_buf()
            }
        }
        self.nav.remap_prefix(old, new);
        if let Loc::Dir(cur) = &mut self.loc {
            *cur = remap(cur, old, new);
        }
    }

    // navegação
}
