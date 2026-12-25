//! Notificações de desktop via `notify-send` (libnotify): direto no
//! host ou via `flatpak-spawn --host` dentro do sandbox. O envio roda
//! numa thread destacada para nunca bloquear quem chama (a UI).

/// Envia uma notificação sem esperar o resultado (fire-and-forget).
/// `critical=true` usa urgência crítica do servidor de notificações.
pub fn send_urgent(title: &str, body: &str, critical: bool) {
    let title = title.to_string();
    let body = body.to_string();
    std::thread::Builder::new()
        .name("tasma-notify".into())
        .spawn(move || {
            let urgency = if critical { "critical" } else { "normal" };
            let args_owned: Vec<String> = vec![
                "-a".into(),
                "Tasmafile".into(),
                "-u".into(),
                urgency.into(),
                title,
                body,
            ];
            let args: Vec<&str> = args_owned.iter().map(|s| s.as_str()).collect();
            // Direto primeiro; dentro do sandbox o binário não existe e
            // o fallback via host dispara a mesma chamada fora do sandbox.
            let _ = crate::host::host_status("notify-send", &args);
        })
        .ok();
}

/// Envia uma notificação de urgência normal com título e corpo.
pub fn send(title: &str, body: &str) {
    send_urgent(title, body, false);
}
