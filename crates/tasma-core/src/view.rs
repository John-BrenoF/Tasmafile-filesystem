//! Auxiliares de estado de apresentacao (docs 02, secao 6.1, e 04, secao 4):
//! ordenacao, filtragem e selecao por identidade de caminho. CPU pura
//! sobre dados em memoria — nunca toca o disco.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::entry::{EntryKind, FileEntry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Size,
    Kind,
    Modified,
    Color,
    Tag,
}

#[derive(Debug, Clone, Copy)]
pub struct SortParams {
    pub key: SortKey,
    pub ascending: bool,
    pub folders_first: bool,
}

impl Default for SortParams {
    fn default() -> Self {
        Self {
            key: SortKey::Name,
            ascending: true,
            folders_first: true,
        }
    }
}

fn kind_rank(kind: EntryKind) -> u8 {
    match kind {
        EntryKind::Directory => 0,
        EntryKind::File => 1,
        EntryKind::Symlink => 2,
        _ => 3,
    }
}

fn name_cmp(a: &FileEntry, b: &FileEntry) -> std::cmp::Ordering {
    let la = a.name.to_string_lossy().to_lowercase();
    let lb = b.name.to_string_lossy().to_lowercase();
    la.cmp(&lb).then_with(|| a.name_bytes().cmp(b.name_bytes()))
}

/// Ordena as entradas no lugar. A direcao vale dentro dos grupos; "pastas
/// primeiro" e um interruptor de agrupamento e nunca e invertido pela ordem
/// descendente.
pub fn sort_entries(entries: &mut [FileEntry], params: SortParams) {
    use std::cmp::Ordering;
    entries.sort_by(|a, b| {
        if params.folders_first {
            let ga = kind_rank(a.kind);
            let gb = kind_rank(b.kind);
            let group_a = if ga == 0 { 0 } else { 1 };
            let group_b = if gb == 0 { 0 } else { 1 };
            match group_a.cmp(&group_b) {
                Ordering::Equal => {}
                other => return other,
            }
        }
        let ord = match params.key {
            SortKey::Name => name_cmp(a, b),
            SortKey::Size => {
                let size_of = |e: &FileEntry| match e.kind {
                    EntryKind::File => e.metadata.map(|m| m.len).unwrap_or(0),
                    _ => 0,
                };
                size_of(a).cmp(&size_of(b)).then_with(|| name_cmp(a, b))
            }
            SortKey::Kind => kind_rank(a.kind)
                .cmp(&kind_rank(b.kind))
                .then_with(|| name_cmp(a, b)),
            SortKey::Modified => a
                .metadata
                .map(|m| m.modified)
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
                .cmp(
                    &b.metadata
                        .map(|m| m.modified)
                        .unwrap_or(std::time::SystemTime::UNIX_EPOCH),
                )
                .then_with(|| name_cmp(a, b)),
            SortKey::Color => {
                let ca = a.color.map(|c| c.as_str());
                let cb = b.color.map(|c| c.as_str());
                match (ca, cb) {
                    (Some(x), Some(y)) => x.cmp(y).then_with(|| name_cmp(a, b)),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => name_cmp(a, b),
                }
            }
            SortKey::Tag => {
                let ta = !a.tags.is_empty();
                let tb = !b.tags.is_empty();
                match (ta, tb) {
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    _ => name_cmp(a, b),
                }
            }
        };
        if params.ascending {
            ord
        } else {
            ord.reverse()
        }
    });
}

/// A entrada passa pelo filtro local? Operadores (doc 04, secao 5):
/// substring simples (sem caixa, sobre o nome lossy), `tag:nome`,
/// `type:pdf`, `*.jpg`, `size:>10mb` (bytes/kb/mb/gb, requer metadados).
pub fn matches_filter(
    entry: &FileEntry,
    filter: &str,
    tag_names: &dyn Fn(u64) -> Option<String>,
) -> bool {
    let f = filter.trim();
    if f.is_empty() {
        return true;
    }
    let lower = f.to_lowercase();
    if let Some(tag) = lower.strip_prefix("tag:") {
        return entry.tags.iter().any(|id| {
            tag_names(*id)
                .map(|n| n.to_lowercase().contains(tag))
                .unwrap_or(false)
        });
    }
    if let Some(ext) = lower.strip_prefix("type:") {
        let name = entry.name.to_string_lossy().to_lowercase();
        return name.ends_with(&format!(".{ext}"));
    }
    if let Some(glob) = lower.strip_prefix('*') {
        let name = entry.name.to_string_lossy().to_lowercase();
        return name.ends_with(glob);
    }
    if let Some(spec) = lower.strip_prefix("size:") {
        let (op, num_str) = if let Some(rest) = spec.strip_prefix('>') {
            ('>', rest)
        } else if let Some(rest) = spec.strip_prefix('<') {
            ('<', rest)
        } else {
            return false;
        };
        let mult: u64 = if num_str.ends_with("gb") {
            1 << 30
        } else if num_str.ends_with("mb") {
            1 << 20
        } else if num_str.ends_with("kb") {
            1 << 10
        } else {
            1
        };
        let digits: String = num_str
            .trim_end_matches(|c: char| c.is_ascii_alphabetic())
            .to_string();
        let Ok(value) = digits.parse::<u64>() else {
            return false;
        };
        let Some(len) = entry.metadata.map(|m| m.len) else {
            return false;
        };
        let threshold = value.saturating_mul(mult);
        return if op == '>' {
            len > threshold
        } else {
            len < threshold
        };
    }
    entry.name.to_string_lossy().to_lowercase().contains(&lower)
}

/// Indices das entradas visiveis (filtro de ocultos + filtro de texto), na ordem gravada.
pub fn visible_indices(
    entries: &[FileEntry],
    show_hidden: bool,
    filter: &str,
    tag_names: &dyn Fn(u64) -> Option<String>,
) -> Vec<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| (show_hidden || !e.is_hidden()) && matches_filter(e, filter, tag_names))
        .map(|(i, _)| i)
        .collect()
}

/// Selecao por identidade de caminho (doc 02, secao 6.1): reordenar/filtrar
/// nunca muda silenciosamente o que esta selecionado.
#[derive(Debug, Clone, Default)]
pub struct SelectionState {
    pub selected: HashSet<PathBuf>,
    pub anchor: Option<PathBuf>,
    pub focus: Option<PathBuf>,
}

impl SelectionState {
    pub fn select_only(&mut self, path: PathBuf) {
        self.selected.clear();
        self.selected.insert(path.clone());
        self.anchor = Some(path.clone());
        self.focus = Some(path);
    }

    pub fn toggle(&mut self, path: PathBuf) {
        if self.selected.contains(&path) {
            self.selected.remove(&path);
            if self.focus.as_ref() == Some(&path) {
                self.focus = self.selected.iter().next().cloned();
            }
            if self.selected.is_empty() {
                self.anchor = None;
                self.focus = None;
            }
        } else {
            self.selected.insert(path.clone());
            self.focus = Some(path);
        }
    }

    /// Intervalo na ordem *visual* entre ancora e alvo.
    pub fn select_range(&mut self, visible: &[PathBuf], target: &Path) {
        let Some(anchor) = self.anchor.clone() else {
            self.select_only(target.to_path_buf());
            return;
        };
        let (Some(a), Some(b)) = (
            visible.iter().position(|p| p == &anchor),
            visible.iter().position(|p| p == target),
        ) else {
            self.select_only(target.to_path_buf());
            return;
        };
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        self.selected.clear();
        for p in &visible[lo..=hi] {
            self.selected.insert(p.clone());
        }
        self.focus = Some(target.to_path_buf());
    }

    pub fn select_all_visible(&mut self, visible: &[PathBuf]) {
        self.selected = visible.iter().cloned().collect();
        self.anchor = visible.first().cloned();
        self.focus = visible.first().cloned();
    }

    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.focus = None;
    }

    /// Descarta selecoes que nao existem mais (troca de pasta).
    pub fn prune(&mut self, present: &HashSet<PathBuf>) {
        self.selected.retain(|p| present.contains(p));
        if let Some(f) = &self.focus {
            if !present.contains(f) {
                self.focus = None;
            }
        }
        if let Some(a) = &self.anchor {
            if !present.contains(a) {
                self.anchor = None;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    pub fn len(&self) -> usize {
        self.selected.len()
    }
}

/// Tamanho humano na linguagem da UI em pt-BR (exemplos da barra de status do doc 02).
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit]).replace('.', ",")
    }
}

/// Prioridade de um resultado de busca pelo nome do arquivo:
/// 0 = correspondência exata, 1 = prefixo, 2 = sufixo, 3 = ocorrência
/// no meio. Ambos os textos devem chegar em minúsculas.
pub fn search_tier(query_lower: &str, file_name_lower: &str) -> u8 {
    if file_name_lower == query_lower {
        0
    } else if query_lower.is_empty() {
        3
    } else if file_name_lower.starts_with(query_lower) {
        1
    } else if file_name_lower.ends_with(query_lower) {
        2
    } else {
        3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_order_exact_prefix_suffix_middle() {
        assert_eq!(search_tier("doc", "doc"), 0);
        assert_eq!(search_tier("doc", "documentos"), 1);
        assert_eq!(search_tier("doc", "meudoc"), 2);
        assert_eq!(search_tier("doc", "meudocx"), 3);
        assert_eq!(search_tier("doc", "arquivo"), 3);
        assert_eq!(search_tier("", "arquivo"), 3);
    }
}
