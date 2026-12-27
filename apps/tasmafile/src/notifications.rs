//! Serviço de notificações do app ("tasma_notifications"): traduz
//! conclusões/falhas de operações e eventos de drives em notificações
//! de desktop, sem spam — operações rápidas e silenciosas por natureza
//! (renomear, criar, abrir) não notificam.

use std::time::Duration;

/// Operações que sempre merecem aviso ao concluir (mesmo rápidas).
const ALWAYS_NOTIFY: [&str; 6] = [
    "mover para a lixeira",
    "esvaziar lixeira",
    "excluir permanentemente",
    "restaurar",
    "compactar",
    "extrair",
];

pub(crate) fn notify_op_finished(label: &str, message: &str, errors: &[String], elapsed: Duration) {
    if errors.is_empty() && (label == "mover para a lixeira" || label == "excluir permanentemente")
    {
        std::thread::spawn(tasma_platform::sound::play_delete_sound);
    }
    if let Some(first) = errors.first() {
        tasma_platform::notifications::send_urgent(
            &format!("Tasmafile: falha em {label}"),
            first,
            true,
        );
    } else if ALWAYS_NOTIFY.contains(&label) || elapsed >= Duration::from_secs(2) {
        tasma_platform::notifications::send(&format!("Tasmafile: {label} concluido"), message);
    }
}

pub(crate) fn notify_mount_connected(label: &str, target: &str) {
    tasma_platform::notifications::send(
        "Pendrive conectado",
        &format!("{label} montado em {target}"),
    );
}
