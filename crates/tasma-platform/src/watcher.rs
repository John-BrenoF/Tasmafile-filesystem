//! Vigia de diretorio (doc 05, secao 7): `notify`/inotify apenas sobre o
//! diretorio atual (nunca recursivo), com debounce de janela deslizante
//! (250 ms) e teto rigido para uma rajada de build nao acordar a UI mais
//! rapido que um lote a cada 2 s.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use notify::{EventKind, RecursiveMode, Watcher};

pub type WatchBatch = Vec<PathBuf>;

/// Identificador de uma vigia ativa. Drop-lo encerra a thread da vigia e
/// libera o fd do inotify.
pub struct WatchHandle {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    _watcher: Box<dyn Watcher>,
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Vigia `dir` (nao recursivo). Lotes com debounce dos caminhos alterados
/// sao enviados a `tx`. Retorna `Err(String)` se a instalacao do inotify
/// falhar.
pub fn watch_dir(
    dir: &std::path::Path,
    tx: mpsc::Sender<WatchBatch>,
) -> Result<WatchHandle, String> {
    let (raw_tx, raw_rx) = mpsc::channel::<PathBuf>();
    let mut watcher =
        notify::recommended_watcher(move |res: Result<notify::Event, notify::Error>| {
            if let Ok(event) = res {
                match event.kind {
                    EventKind::Create(_)
                    | EventKind::Remove(_)
                    | EventKind::Modify(_)
                    | EventKind::Any => {
                        for p in event.paths {
                            let _ = raw_tx.send(p);
                        }
                    }
                    _ => {}
                }
            }
        })
        .map_err(|e| format!("inotify indisponivel: {e}"))?;

    watcher
        .watch(dir, RecursiveMode::NonRecursive)
        .map_err(|e| format!("falha ao vigiar {}: {e}", dir.display()))?;

    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = stop.clone();
    let thread = std::thread::spawn(move || {
        let mut pending: HashSet<PathBuf> = HashSet::new();
        let mut last_emit = Instant::now() - Duration::from_secs(2);
        loop {
            if stop_thread.load(Ordering::Relaxed) {
                break;
            }
            match raw_rx.recv_timeout(Duration::from_millis(50)) {
                Ok(path) => {
                    pending.insert(path);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if pending.is_empty() {
                        continue;
                    }
                    // debounce deslizante: emite apos 250 ms de silencio, mas
                    // nunca mais rapido que um lote a cada 2 s em rajada continua
                    let quiet_since_emit_ok = last_emit.elapsed() >= Duration::from_millis(250);
                    let cap_elapsed = last_emit.elapsed() >= Duration::from_secs(2);
                    if quiet_since_emit_ok || cap_elapsed {
                        let batch: Vec<PathBuf> = pending.drain().collect();
                        if tx.send(batch).is_err() {
                            break;
                        }
                        last_emit = Instant::now();
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });

    Ok(WatchHandle {
        stop,
        thread: Some(thread),
        _watcher: Box::new(watcher),
    })
}
