//! Workers de fundo do app: varredura, operacoes, polling de mounts e
//! de apps Flatpak, miniaturas e ponte do watcher. Cada um roda em
//! thread propria e fala com a UI apenas pelo barramento (`bus`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tasma_core::copy_move::OpProgress;
use tasma_core::entry::FileEntry;
use tasma_core::scanner::{scan_dir, ScanEvent};

use crate::bus::{AppEvent, BusSender, OpDone};

/// Dispara uma varredura numa thread dedicada; no sucesso, uma passada de
/// enriquecimento carrega os metadados (stat) de cada entrada fora da
/// thread de UI (doc 01, secao 4, passo 7).
pub fn spawn_scan(
    bus: BusSender,
    path: PathBuf,
    trash_mode: bool,
    generation: u64,
    cancelled: std::sync::Arc<AtomicBool>,
) {
    std::thread::Builder::new()
        .name("tasma-scan".into())
        .spawn(move || {
            if trash_mode {
                let root = home_trash_root();
                let _ = bus.send(AppEvent::Scan(ScanEvent::Started {
                    generation,
                    path: root.join("files"),
                }));
                match tasma_core::trash::list_trash(&root) {
                    Ok(items) => {
                        let mut entries: Vec<FileEntry> =
                            items.into_iter().map(|i| i.entry).collect();
                        for chunk in entries.chunks(512) {
                            if cancelled.load(Ordering::Relaxed) {
                                return;
                            }
                            let _ = bus.send(AppEvent::Scan(ScanEvent::Batch {
                                generation,
                                entries: chunk.to_vec(),
                            }));
                        }
                        let _ = bus.send(AppEvent::Scan(ScanEvent::Finished {
                            generation,
                            total: entries.len(),
                            elapsed: Duration::ZERO,
                        }));
                        for e in entries.drain(..) {
                            let _ = bus.send(AppEvent::Enriched(vec![e]));
                        }
                        let _ = bus.send(AppEvent::EnrichedFinished { generation });
                    }
                    Err(e) => {
                        let _ = bus.send(AppEvent::Scan(ScanEvent::Failed {
                            generation,
                            error: e,
                        }));
                    }
                }
                return;
            }
            let (tx, rx) = std::sync::mpsc::sync_channel(1024);
            let scan_thread = {
                let tx = tx.clone();
                let cancelled = cancelled.clone();
                let path = path.clone();
                std::thread::spawn(move || scan_dir(&path, generation, &cancelled, &tx))
            };
            drop(tx);
            let mut collected: Vec<PathBuf> = Vec::new();
            let mut failed = false;
            for ev in &rx {
                match &ev {
                    ScanEvent::Batch { entries, .. } => {
                        collected.extend(entries.iter().map(|e| e.path.clone()));
                    }
                    ScanEvent::Failed { .. } => failed = true,
                    _ => {}
                }
                if bus.send(AppEvent::Scan(ev)).is_err() {
                    return;
                }
            }
            let _ = scan_thread.join();
            if failed || cancelled.load(Ordering::Relaxed) {
                return;
            }
            // enrichment: metadata + trash info + mime sniff for archives
            let mut batch: Vec<FileEntry> = Vec::with_capacity(512);
            for p in collected {
                if cancelled.load(Ordering::Relaxed) {
                    return;
                }
                let mut entry = FileEntry::new(p);
                entry.load_metadata();
                if trash_mode {
                    // trash_original ja vem preenchido da listagem da lixeira
                }
                if entry.metadata.is_some() {
                    let name = entry.name.to_string_lossy().into_owned();
                    entry.mime = tasma_core::mime::resolve_mime(
                        &entry.path,
                        &name,
                        entry.kind == tasma_core::EntryKind::File,
                    );
                }
                batch.push(entry);
                if batch.len() >= 512
                    && bus
                        .send(AppEvent::Enriched(std::mem::take(&mut batch)))
                        .is_err()
                {
                    return;
                }
            }
            if !batch.is_empty() {
                let _ = bus.send(AppEvent::Enriched(batch));
            }
            let _ = bus.send(AppEvent::EnrichedFinished { generation });
        })
        .ok();
}

/// Dispara uma thread de operacao com progresso coalescido (~10 Hz) e
/// exatamente um evento terminal `OpFinished`. Retorna o token de cancelamento.
pub fn spawn_op<F>(bus: BusSender, id: u64, label: String, work: F) -> std::sync::Arc<AtomicBool>
where
    F: FnOnce(&AtomicBool, &mut dyn FnMut(&OpProgress)) -> Result<OpDone, String> + Send + 'static,
{
    let token = std::sync::Arc::new(AtomicBool::new(false));
    let thread_token = token.clone();
    std::thread::Builder::new()
        .name("tasma-op".into())
        .spawn(move || {
            let mut last_send = Instant::now() - Duration::from_secs(1);
            let mut pending: Option<OpProgress> = None;
            // Ultimo bucket visivel enviado: progresso so emite quando o
            // percentual inteiro (ou a indeterminate) realmente muda,
            // para a UI redesenhar so a barra — nunca a tela toda.
            let mut last_bucket: Option<(u32, bool)> = None;
            let bus_progress = bus.clone();
            let result = {
                let mut cb = |p: &OpProgress| {
                    let bucket = match p.total_bytes {
                        Some(total) if total > 0 => (
                            tasma_platform::icons::percent_bucket(p.bytes_done, total),
                            false,
                        ),
                        _ => (p.bytes_done.min(u32::MAX as u64) as u32, true),
                    };
                    let changed_bucket = last_bucket != Some(bucket);
                    if changed_bucket && last_send.elapsed() >= Duration::from_millis(100) {
                        let _ = bus_progress.send(AppEvent::OpProgress {
                            id,
                            progress: p.clone(),
                        });
                        last_send = Instant::now();
                        last_bucket = Some(bucket);
                        pending = None;
                    } else if changed_bucket {
                        pending = Some(p.clone());
                    }
                };
                work(&thread_token, &mut cb)
            };
            if let Some(p) = pending {
                let _ = bus.send(AppEvent::OpProgress { id, progress: p });
            }
            let done = match result {
                Ok(d) => d,
                Err(msg) => OpDone {
                    message: format!("{label}: {msg}"),
                    errors: vec![msg],
                    refresh: true,
                    remaps: Vec::new(),
                    copy_remaps: Vec::new(),
                    focus_path: None,
                    navigate_to: None,
                },
            };
            let _ = bus.send(AppEvent::OpFinished { id, done });
        })
        .ok();
    token
}

/// Consulta os mounts do usuario a cada 2,5 s (margem do doc 05,
/// secao 7.2) e emite apenas mudancas: pendrive plugado aparece na
/// sidebar sem reiniciar, e a remocao e notada do mesmo jeito. A deteccao
/// mescla /proc/mounts com uma varredura das raizes de automontagem, que
/// e o que funciona dentro do sandbox Flatpak onde mounts do host nao
/// aparecem no /proc/mounts.
pub fn spawn_mounts_poller(bus: BusSender) {
    std::thread::Builder::new()
        .name("tasma-mounts".into())
        .spawn(move || {
            let mut last: Option<Vec<tasma_platform::mounts::Mount>> = None;
            let mut last_apps: Option<Vec<tasma_platform::flatpak::FlatpakApp>> = None;
            loop {
                let current = tasma_platform::mounts::all_user_mounts();
                if last.as_ref() != Some(&current) {
                    last = Some(current.clone());
                    if bus.send(AppEvent::MountsChanged(current)).is_err() {
                        break;
                    }
                }
                let apps = tasma_platform::flatpak::list_flatpak_apps();
                if last_apps.as_ref() != Some(&apps) {
                    last_apps = Some(apps.clone());
                    if bus.send(AppEvent::FlatpakAppsChanged(apps)).is_err() {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(2500));
            }
        })
        .ok();
}

/// Gera/carrega miniaturas sequencialmente numa thread trabalhadora:
/// acertos de cache sao lidos do disco, ausencias geradas com ffmpeg
/// (ver tasma_platform::thumbs). Resultados voltam como eventos ThumbReady.
pub fn spawn_thumbnails(
    bus: BusSender,
    generation: u64,
    items: Vec<(PathBuf, PathBuf, tasma_platform::thumbs::PreviewKind)>,
) {
    std::thread::Builder::new()
        .name("tasma-thumbs".into())
        .spawn(move || {
            for (src, dst, kind) in items {
                let bytes = if dst.exists() {
                    std::fs::read(&dst).ok()
                } else if let Some(parent) = dst.parent() {
                    std::fs::create_dir_all(parent).ok();
                    if tasma_platform::thumbs::generate(&src, &dst, kind) {
                        std::fs::read(&dst).ok()
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(bytes) = bytes {
                    let key = format!(
                        "thumb/{}",
                        dst.file_name().unwrap_or_default().to_string_lossy()
                    );
                    if bus
                        .send(AppEvent::ThumbReady {
                            generation,
                            path: src,
                            key,
                            bytes,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }
        })
        .ok();
}

/// Repassa lotes do watcher da plataforma ao barramento ate o remetente cair.
/// Coalesce rajadas (download escrevendo o arquivo) em um unico lote por
/// janela de 250 ms: a UI nunca recebe dezenas de WatchChanged por segundo.
pub fn spawn_watch_bridge(rx: std::sync::mpsc::Receiver<Vec<PathBuf>>, bus: BusSender) {
    std::thread::Builder::new()
        .name("tasma-watch".into())
        .spawn(move || {
            let mut pending: Vec<PathBuf> = Vec::new();
            let mut last_flush = Instant::now();
            loop {
                let timeout = Duration::from_millis(250).saturating_sub(last_flush.elapsed());
                match rx.recv_timeout(timeout) {
                    Ok(mut batch) => {
                        pending.append(&mut batch);
                        if last_flush.elapsed() >= Duration::from_millis(250) {
                            if bus
                                .send(AppEvent::WatchChanged(std::mem::take(&mut pending)))
                                .is_err()
                            {
                                break;
                            }
                            last_flush = Instant::now();
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        if !pending.is_empty() {
                            if bus
                                .send(AppEvent::WatchChanged(std::mem::take(&mut pending)))
                                .is_err()
                            {
                                break;
                            }
                            last_flush = Instant::now();
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .ok();
}

/// Resolve a raiz da lixeira para `path` usando os mounts da plataforma (doc 03, secao 5.1).
pub fn trash_root_for_path(path: &Path) -> PathBuf {
    let mounts = tasma_platform::mounts::all_user_mounts();
    let home = tasma_platform::xdg::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    let home_trash =
        tasma_platform::xdg::home_trash_dir().unwrap_or_else(|| home.join(".local/share/Trash"));
    tasma_platform::mounts::trash_root_for(path, &mounts, &home_trash, &home)
}

pub fn home_trash_root() -> PathBuf {
    tasma_platform::xdg::home_trash_dir().unwrap_or_else(|| {
        let home = tasma_platform::xdg::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        home.join(".local/share/Trash")
    })
}

/// Varredura da visão virtual por cor: enumera as pastas registradas
/// com a cor escolhida (índice do banco de organização) e as entrega
/// como lotes normais de scan + enriquecimento.
pub fn spawn_color_scan(
    bus: BusSender,
    generation: u64,
    cancelled: std::sync::Arc<AtomicBool>,
    paths: Vec<PathBuf>,
) {
    std::thread::Builder::new()
        .name("tasma-color-scan".into())
        .spawn(move || {
            let _ = bus.send(AppEvent::Scan(ScanEvent::Started {
                generation,
                path: PathBuf::from("cores"),
            }));
            let mut total = 0usize;
            for chunk in paths.chunks(256) {
                if cancelled.load(Ordering::Relaxed) {
                    return;
                }
                let mut batch: Vec<FileEntry> = Vec::with_capacity(chunk.len());
                for p in chunk {
                    if cancelled.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut entry = FileEntry::new(p.clone());
                    entry.load_metadata();
                    batch.push(entry);
                }
                total += batch.len();
                if bus
                    .send(AppEvent::Scan(ScanEvent::Batch {
                        generation,
                        entries: batch.clone(),
                    }))
                    .is_err()
                {
                    return;
                }
                if bus.send(AppEvent::Enriched(batch)).is_err() {
                    return;
                }
            }
            let _ = bus.send(AppEvent::Scan(ScanEvent::Finished {
                generation,
                total,
                elapsed: Duration::ZERO,
            }));
            let _ = bus.send(AppEvent::EnrichedFinished { generation });
        })
        .ok();
}

/// Varredura recursiva de busca: desce a árvore a partir de `root`
/// (sem seguir symlinks de pasta) coletando entradas cujo nome contém
/// `query` (sem caixa). O nome exibido é o caminho relativo à raiz.
pub fn spawn_search_scan(
    bus: BusSender,
    generation: u64,
    cancelled: std::sync::Arc<AtomicBool>,
    root: PathBuf,
    query: String,
) {
    std::thread::Builder::new()
        .name("tasma-search".into())
        .spawn(move || {
            let _ = bus.send(AppEvent::Scan(ScanEvent::Started {
                generation,
                path: root.clone(),
            }));
            let needle = query.to_lowercase();
            let mut batch: Vec<FileEntry> = Vec::with_capacity(256);
            let mut total = 0usize;
            for mut entry in tasma_core::walker::Walker::new(root.clone()) {
                if cancelled.load(Ordering::Relaxed) {
                    return;
                }
                if entry.path == root {
                    continue;
                }
                if !entry
                    .name
                    .to_string_lossy()
                    .to_lowercase()
                    .contains(&needle)
                {
                    continue;
                }
                if let Ok(rel) = entry.path.strip_prefix(&root) {
                    entry.name = rel.as_os_str().to_os_string();
                }
                entry.color = None;
                batch.push(entry);
                total += 1;
                if batch.len() >= 256 {
                    if bus
                        .send(AppEvent::Scan(ScanEvent::Batch {
                            generation,
                            entries: batch.clone(),
                        }))
                        .is_err()
                    {
                        return;
                    }
                    if bus
                        .send(AppEvent::Enriched(std::mem::take(&mut batch)))
                        .is_err()
                    {
                        return;
                    }
                }
            }
            if !batch.is_empty() {
                let _ = bus.send(AppEvent::Scan(ScanEvent::Batch {
                    generation,
                    entries: batch.clone(),
                }));
                let _ = bus.send(AppEvent::Enriched(batch));
            }
            let _ = bus.send(AppEvent::Scan(ScanEvent::Finished {
                generation,
                total,
                elapsed: Duration::ZERO,
            }));
            let _ = bus.send(AppEvent::EnrichedFinished { generation });
        })
        .ok();
}

#[cfg(test)]
mod search_tests {
    use super::*;
    use std::time::Duration as StdDuration;

    #[test]
    fn recursive_search_matches_by_name_with_relative_display() {
        let base = std::env::temp_dir().join(format!("tasma-search-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("sub/inner")).unwrap();
        std::fs::write(base.join("sub/relatorio.txt"), b"x").unwrap();
        std::fs::write(base.join("sub/inner/relatorio-final.md"), b"x").unwrap();
        std::fs::write(base.join("outro.txt"), b"x").unwrap();

        let (bus, rx) = crate::bus::bus();
        let token = std::sync::Arc::new(AtomicBool::new(false));
        spawn_search_scan(bus, 7, token, base.clone(), "RELATORIO".to_string());

        let mut names: Vec<String> = Vec::new();
        let deadline = std::time::Instant::now() + StdDuration::from_secs(10);
        while std::time::Instant::now() < deadline {
            match rx.recv_timeout(StdDuration::from_millis(200)) {
                Ok(AppEvent::Scan(ScanEvent::Batch { entries, .. })) => {
                    for e in entries {
                        names.push(e.name.to_string_lossy().into_owned());
                    }
                }
                Ok(AppEvent::Scan(ScanEvent::Finished { .. })) => break,
                Ok(_) => {}
                Err(_) => {}
            }
        }
        assert!(names.iter().any(|n| n == "sub/relatorio.txt"), "{names:?}");
        assert!(
            names.iter().any(|n| n == "sub/inner/relatorio-final.md"),
            "{names:?}"
        );
        assert!(!names.iter().any(|n| n.contains("outro")), "{names:?}");
        let _ = std::fs::remove_dir_all(&base);
    }
}
