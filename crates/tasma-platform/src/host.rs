//! Execução de comandos no host (direto ou via `flatpak-spawn --host`).
//!
//! Dentro do sandbox Flatpak não há binários como `gdbus` falando com o
//! barramento do sistema nem `ffmpeg`; o caminho suportado é executar o
//! comando no host via flatpak-spawn (o manifesto carrega os talk-names
//! correspondentes). Fora do sandbox a chamada direta funciona. Toda
//! tentativa usa guarda de `timeout` para um comando travado nunca
//! segurar a thread chamadora.

use std::process::Command;

fn attempt(program: &str, args: &[String], wrap_timeout: bool) -> Option<std::process::Output> {
    let mut cmd = if wrap_timeout {
        let mut c = Command::new("timeout");
        c.arg("6").arg(program).args(args);
        c
    } else {
        let mut c = Command::new(program);
        c.args(args);
        c
    };
    cmd.output().ok()
}

fn run_with_fallbacks(programs: &[(String, Vec<String>)]) -> Option<std::process::Output> {
    for (program, args) in programs {
        if let Some(out) = attempt(program, args, true).or_else(|| attempt(program, args, false)) {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                if !text.trim().is_empty() {
                    return Some(out);
                }
            }
        }
    }
    None
}

/// Roda `program args` no host (direto ou via flatpak-spawn --host) e
/// retorna o stdout em caso de sucesso.
pub(crate) fn host_output(program: &str, args: &[&str]) -> Option<String> {
    let mut spawned: Vec<String> = vec!["--host".to_string(), program.to_string()];
    spawned.extend(args.iter().map(|a| a.to_string()));
    let attempts = vec![
        (
            program.to_string(),
            args.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
        ),
        ("flatpak-spawn".to_string(), spawned),
    ];
    run_with_fallbacks(&attempts).map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Roda `program args` no host e retorna apenas o status de sucesso
/// (a saída é descartada; usado para ffmpeg).
pub(crate) fn host_status(program: &str, args: &[&str]) -> bool {
    // status-only: succeeded when process exits 0 (even with empty stdout,
    // so run_with_fallbacks' non-empty check must not apply here)
    let mut spawned: Vec<String> = vec!["--host".to_string(), program.to_string()];
    spawned.extend(args.iter().map(|a| a.to_string()));
    for (prog, argv) in [
        (
            program.to_string(),
            args.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
        ),
        ("flatpak-spawn".to_string(), spawned),
    ] {
        if let Some(out) = attempt(&prog, &argv, true).or_else(|| attempt(&prog, &argv, false)) {
            if out.status.success() {
                return true;
            }
        }
    }
    false
}
