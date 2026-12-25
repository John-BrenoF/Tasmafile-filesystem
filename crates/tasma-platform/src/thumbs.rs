//! Previews de imagens e capas de video (modo grade).
//!
//! Miniaturas geradas com ffmpeg (primeiro frame para imagens, um frame
//! em ~1 s para videos) em `$XDG_CACHE_HOME/tasmafile/thumbs/`, nomeadas
//! por hash FNV-1a estavel de (caminho canonico, mtime, len): arquivo
//! alterado regenera e o cache sobrevive a reinicios. Dentro do sandbox
//! Flatpak nao ha binario ffmpeg, entao a geracao roda no host via
//! `flatpak-spawn --host` (o manifesto traz o talk-name correspondente).
//! Qualquer falha degrada silenciosamente para o icone por tipo.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    Image,
    Video,
}

/// Classifica pela extensao (e pelo mapa MIME do core) para elegibilidade de preview.
pub fn preview_kind(name: &str) -> Option<PreviewKind> {
    let lower = name.to_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    if ext == lower {
        return None;
    }
    match ext {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "avif" | "tif" | "tiff" | "ico" => {
            Some(PreviewKind::Image)
        }
        "mp4" | "m4v" | "mkv" | "webm" | "avi" | "mov" | "mpg" | "mpeg" => Some(PreviewKind::Video),
        _ => match tasma_core::mime::mime_from_extension(name) {
            Some(m) if m.starts_with("image/") && m != "image/svg+xml" => Some(PreviewKind::Image),
            Some(m) if m.starts_with("video/") => Some(PreviewKind::Video),
            _ => None,
        },
    }
}

/// FNV-1a 64-bit, deterministico entre execucoes (o DefaultHasher padrao nao e).
pub fn stable_hash(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

pub fn cache_key(source: &Path, mtime_secs: u64, len: u64) -> String {
    let mut buf = Vec::new();
    buf.extend_from_slice(source.as_os_str().as_encoded_bytes());
    buf.extend_from_slice(&mtime_secs.to_le_bytes());
    buf.extend_from_slice(&len.to_le_bytes());
    format!("{:016x}", stable_hash(&buf))
}

pub fn thumbs_dir() -> Option<PathBuf> {
    crate::xdg::cache_dir().map(|d| d.join("tasmafile").join("thumbs"))
}

pub fn cache_path_for(source: &Path) -> Option<(PathBuf, PreviewKind)> {
    let kind = preview_kind(&source.to_string_lossy())?;
    let md = std::fs::metadata(source).ok()?;
    let mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key = cache_key(source, mtime, md.len());
    let dir = thumbs_dir()?;
    Some((dir.join(format!("{key}.png")), kind))
}

fn run_ffmpeg(args: &[&str]) -> bool {
    crate::host::host_status("ffmpeg", args)
}

/// Retorna true quando um preview utilizavel foi produzido.
pub fn generate(source: &Path, dest: &Path, kind: PreviewKind) -> bool {
    let src = source.to_string_lossy().into_owned();
    let dst = dest.to_string_lossy().into_owned();
    let vf = "scale=256:256:force_original_aspect_ratio=decrease:flags=lanczos";
    let ok = match kind {
        PreviewKind::Image => run_ffmpeg(&[
            "-y",
            "-loglevel",
            "error",
            "-i",
            &src,
            "-frames:v",
            "1",
            "-vf",
            vf,
            &dst,
        ]),
        PreviewKind::Video => {
            run_ffmpeg(&[
                "-y",
                "-loglevel",
                "error",
                "-ss",
                "1",
                "-i",
                &src,
                "-frames:v",
                "1",
                "-vf",
                vf,
                &dst,
            ]) || run_ffmpeg(&[
                "-y",
                "-loglevel",
                "error",
                "-i",
                &src,
                "-ss",
                "0.1",
                "-frames:v",
                "1",
                "-vf",
                vf,
                &dst,
            ])
        }
    };
    ok && dest.exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classification_and_stable_key() {
        assert_eq!(preview_kind("foto.JPG"), Some(PreviewKind::Image));
        assert_eq!(preview_kind("foto.png"), Some(PreviewKind::Image));
        assert_eq!(preview_kind("filme.mkv"), Some(PreviewKind::Video));
        assert_eq!(preview_kind("clip.webm"), Some(PreviewKind::Video));
        assert_eq!(preview_kind("vetor.svg"), None);
        assert_eq!(preview_kind("doc.pdf"), None);
        assert_eq!(preview_kind("sem_extensao"), None);

        let a = cache_key(Path::new("/home/john/foto.jpg"), 100, 42);
        let b = cache_key(Path::new("/home/john/foto.jpg"), 100, 42);
        let c = cache_key(Path::new("/home/john/foto.jpg"), 101, 42);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 16);
    }
}
