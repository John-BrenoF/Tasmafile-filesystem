//! Resolucao de MIME (doc 02, secao 4.1): mapa de extensoes com compostos primeiro,
//! magic bytes sob demanda para arquivos regulares legiveis (primeiros 8 KiB,
//! nunca para FIFO/socket/device), o tipo estrutural sempre vence no icone.

use std::fs;
use std::io::Read;
use std::path::Path;

use crate::entry::{EntryKind, FileEntry};

/// Extensao (minuscula, com ponto inicial, compostos primeiro) -> MIME.
pub fn mime_from_extension(name: &str) -> Option<&'static str> {
    let lower = name.to_lowercase();
    const COMPOUND: [(&str, &str); 6] = [
        (".tar.gz", "application/gzip"),
        (".tar.bz2", "application/x-bzip2"),
        (".tar.xz", "application/x-xz"),
        (".tar.zst", "application/zstd"),
        (".tar.lzma", "application/x-lzma"),
        (".tar.7z", "application/x-7z-compressed"),
    ];
    for (ext, mime) in COMPOUND {
        if lower.ends_with(ext) {
            return Some(mime);
        }
    }
    let ext = lower.rsplit('.').next()?;
    if ext == lower {
        return None; // no dot
    }
    Some(match ext {
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "bz2" => "application/x-bzip2",
        "xz" => "application/x-xz",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "tar" => "application/x-tar",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "tiff" | "tif" => "image/tiff",
        "avif" | "heic" | "heif" | "jxl" => "image/avif",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" | "aac" => "audio/mp4",
        "opus" => "audio/ogg",
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "txt" | "text" | "log" | "md" => "text/plain",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "csv" => "text/csv",
        "json" => "application/json",
        "xml" => "application/xml",
        "rs" => "text/rust",
        "py" => "text/x-python",
        "c" | "h" => "text/x-csrc",
        "cpp" | "cc" | "cxx" | "hpp" => "text/x-c++src",
        "js" => "application/javascript",
        "ts" => "application/typescript",
        "sh" => "application/x-shellscript",
        "toml" => "application/toml",
        "yaml" | "yml" => "application/yaml",
        "go" => "text/x-go",
        "rb" => "text/x-ruby",
        "java" => "text/x-java",
        "kt" | "kts" => "text/x-kotlin",
        "sql" => "text/x-sql",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "mpg" | "mpeg" => "video/mpeg",
        "deb" => "application/vnd.debian.binary-package",
        "rpm" => "application/x-rpm",
        "iso" => "application/x-iso9660-image",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "exe" | "dll" | "so" | "o" | "a" => "application/x-executable",
        _ => return None,
    })
}

/// Fareja magic bytes. Le apenas arquivos regulares; retorna `None` para
/// arquivos especiais, ilegiveis e conteudo nao reconhecido.
pub fn sniff_magic(path: &Path) -> Option<&'static str> {
    let md = fs::metadata(path).ok()?;
    if !md.is_file() || md.len() == 0 {
        return None;
    }
    let mut buf = [0u8; 8192];
    let mut f = fs::File::open(path).ok()?;
    let n = f.read(&mut buf).ok()?;
    sniff_bytes(&buf[..n])
}

pub fn sniff_bytes(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if b.starts_with(b"GIF8") {
        return Some("image/gif");
    }
    if b.starts_with(b"%PDF-") {
        return Some("application/pdf");
    }
    if b.starts_with(b"PK\x03\x04") || b.starts_with(b"PK\x05\x06") {
        return Some("application/zip");
    }
    if b.starts_with(&[0x1F, 0x8B]) {
        return Some("application/gzip");
    }
    if b.starts_with(b"7z\xBC\xAF\x27\x1C") {
        return Some("application/x-7z-compressed");
    }
    if b.starts_with(b"Rar!") {
        return Some("application/vnd.rar");
    }
    if b.starts_with(&[0x7F, b'E', b'L', b'F']) {
        return Some("application/x-executable");
    }
    if b.len() > 262 && &b[257..262] == b"ustar" {
        return Some("application/x-tar");
    }
    if b.starts_with(b"ID3") || b.starts_with(&[0xFF, 0xFB]) {
        return Some("audio/mpeg");
    }
    if b.starts_with(b"OggS") {
        return Some("audio/ogg");
    }
    if b.starts_with(b"RIFF") && b.len() > 12 && &b[8..12] == b"WAVE" {
        return Some("audio/wav");
    }
    if b.len() > 8 && &b[4..8] == b"ftyp" {
        return Some("video/mp4");
    }
    // plain text fallback: valid UTF-8 without control bytes (except tab/newline)
    if std::str::from_utf8(b).is_ok() && !b.iter().any(|&c| c < 0x09 || (0x0E..0x20).contains(&c)) {
        return Some("text/plain");
    }
    None
}

/// Resolucao completa: mapa de extensoes, depois magic quando `sniff` e
/// permitido (o chamador passa true so para entradas visiveis enriquecidas sob demanda).
pub fn resolve_mime(path: &Path, name: &str, sniff: bool) -> Option<String> {
    if let Some(m) = mime_from_extension(name) {
        return Some(m.to_string());
    }
    if sniff {
        if let Some(m) = sniff_magic(path) {
            return Some(m.to_string());
        }
    }
    None
}

/// Logical embedded-icon key for an entry (doc 02 sec. 4.1 chain).
/// Variantes de cor de pasta sao resolvidas pelo app (`folder-<color>`).
pub fn icon_key(entry: &FileEntry) -> &'static str {
    if entry.symlink_broken == Some(true) {
        return "link-broken";
    }
    match entry.kind {
        EntryKind::Directory => {
            if entry.is_symlink {
                "folder-link"
            } else if entry.metadata.map(|m| m.mode & 0o400) == Some(0) {
                "folder-locked"
            } else {
                "folder"
            }
        }
        EntryKind::Symlink => "link",
        EntryKind::Fifo | EntryKind::Socket | EntryKind::BlockDevice | EntryKind::CharDevice => {
            "device"
        }
        EntryKind::File | EntryKind::Other => {
            // Extensoes especificas primeiro (icones por linguagem), antes que o
            // generic MIME-text bucket collapses them all into one glyph.
            let lower = entry.name.to_string_lossy().to_lowercase();
            if lower.contains('.') {
                let ext = lower.rsplit('.').next().unwrap_or("");
                let specific = match ext {
                    "py" | "pyw" => Some("file-python"),
                    "c" | "h" => Some("file-c"),
                    "cpp" | "cc" | "cxx" | "c++" | "hpp" | "hh" | "hxx" => Some("file-cpp"),
                    "kt" | "kts" => Some("file-kotlin"),
                    "java" => Some("file-java"),
                    "json" | "jsonc" => Some("file-json"),
                    "html" | "htm" => Some("file-html"),
                    "css" | "scss" => Some("file-css"),
                    "md" | "markdown" => Some("file-markdown"),
                    "js" | "mjs" | "cjs" | "jsx" => Some("file-js"),
                    "ts" | "tsx" => Some("file-ts"),
                    "rs" => Some("file-rust"),
                    "sh" | "bash" | "zsh" | "fish" => Some("file-shell"),
                    "yaml" | "yml" => Some("file-yaml"),
                    "toml" => Some("file-toml"),
                    "xml" | "xsl" => Some("file-xml"),
                    "sql" => Some("file-sql"),
                    "svg" => Some("file-svg"),
                    "go" => Some("file-go"),
                    "jpg" | "jpeg" => Some("file-jpg"),
                    "gif" => Some("file-gif"),
                    "rb" => Some("file-ruby"),
                    "pdf" => Some("file-pdf"),
                    _ => None,
                };
                if let Some(key) = specific {
                    return key;
                }
            }
            let mime = entry.mime.as_deref().unwrap_or("");
            let name = entry.name.to_string_lossy();
            let ext_mime = mime_from_extension(&name).unwrap_or("");
            let m = if mime.is_empty() { ext_mime } else { mime };
            if m.starts_with("image/") {
                "file-image"
            } else if m.starts_with("video/") {
                "file-video"
            } else if m.starts_with("audio/") {
                "file-audio"
            } else if m == "application/pdf" {
                "file-pdf"
            } else if m.starts_with("application/vnd.openxmlformats-officedocument.spreadsheetml")
                || m == "application/vnd.ms-excel"
                || m == "text/csv"
            {
                "file-sheet"
            } else if m.contains("presentation") || m == "application/vnd.ms-powerpoint" {
                "file-slides"
            } else if m == "application/zip"
                || m == "application/gzip"
                || m == "application/x-bzip2"
                || m == "application/x-xz"
                || m == "application/x-7z-compressed"
                || m == "application/vnd.rar"
                || m == "application/x-tar"
            {
                "file-archive"
            } else if m.starts_with("text/") || m.starts_with("application/javascript") {
                let lower = name.to_lowercase();
                if lower.ends_with(".txt") || lower.ends_with(".md") || lower.ends_with(".log") {
                    "file-text"
                } else {
                    "file-code"
                }
            } else if m == "application/x-executable"
                || entry
                    .metadata
                    .map(|md| md.mode & 0o111 != 0)
                    .unwrap_or(false)
            {
                "file-exec"
            } else if m.starts_with("font/") {
                "file-font"
            } else if m.starts_with("application/") {
                "file-doc"
            } else {
                "file"
            }
        }
    }
}

pub fn is_archive_name(name: &str) -> bool {
    matches!(
        mime_from_extension(name),
        Some(
            "application/zip"
                | "application/gzip"
                | "application/x-bzip2"
                | "application/x-xz"
                | "application/x-7z-compressed"
                | "application/vnd.rar"
                | "application/x-tar"
                | "application/zstd"
                | "application/x-lzma"
        )
    )
}

#[cfg(test)]
mod icon_tests {
    use super::*;
    use crate::entry::FileEntry;
    use std::path::PathBuf;

    fn key_for(name: &str) -> &'static str {
        let mut e = FileEntry::new(PathBuf::from("/x").join(name));
        e.kind = EntryKind::File;
        icon_key(&e)
    }

    #[test]
    fn specific_extensions_have_specific_icons() {
        assert_eq!(key_for("a.py"), "file-python");
        assert_eq!(key_for("a.c"), "file-c");
        assert_eq!(key_for("a.cpp"), "file-cpp");
        assert_eq!(key_for("a.kt"), "file-kotlin");
        assert_eq!(key_for("a.java"), "file-java");
        assert_eq!(key_for("a.json"), "file-json");
        assert_eq!(key_for("a.html"), "file-html");
        assert_eq!(key_for("a.css"), "file-css");
        assert_eq!(key_for("a.md"), "file-markdown");
        assert_eq!(key_for("a.txt"), "file-text");
        assert_eq!(key_for("a.pdf"), "file-pdf");
        assert_eq!(key_for("a.jpg"), "file-jpg");
        assert_eq!(key_for("a.jpeg"), "file-jpg");
        assert_eq!(key_for("a.png"), "file-image");
        assert_eq!(key_for("a.gif"), "file-gif");
        assert_eq!(key_for("a.rs"), "file-rust");
        assert_eq!(key_for("a.sh"), "file-shell");
        assert_eq!(key_for("a.yaml"), "file-yaml");
        assert_eq!(key_for("a.toml"), "file-toml");
        assert_eq!(key_for("a.xml"), "file-xml");
        assert_eq!(key_for("a.sql"), "file-sql");
        assert_eq!(key_for("a.svg"), "file-svg");
        assert_eq!(key_for("a.go"), "file-go");
        assert_eq!(key_for("a.rb"), "file-ruby");
        assert_eq!(key_for("a.zip"), "file-archive");
        assert_eq!(key_for("a.mp3"), "file-audio");
        assert_eq!(key_for("a.mp4"), "file-video");
        assert_eq!(key_for("semextensao"), "file");
    }
}
