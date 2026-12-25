//! Pilha de histórico de navegação (voltar/avançar), pura e testável:
//! sem GPUI, sem I/O — só a lista de caminhos visitados e a posição atual.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub(crate) struct NavigationStack {
    history: Vec<PathBuf>,
    index: usize,
}

impl NavigationStack {
    pub fn new(initial: PathBuf) -> Self {
        Self {
            history: vec![initial],
            index: 0,
        }
    }

    #[cfg(test)]
    pub fn current(&self) -> Option<&Path> {
        self.history.get(self.index).map(|p| p.as_path())
    }

    /// Registra uma navegação nova: trunca o futuro, ignora repetir a
    /// mesma pasta e move a posição para o topo.
    pub fn push(&mut self, path: PathBuf) {
        self.history.truncate(self.index + 1);
        if self.history.last() != Some(&path) {
            self.history.push(path);
        }
        self.index = self.history.len().saturating_sub(1);
    }

    pub fn back(&mut self) -> Option<PathBuf> {
        if self.index > 0 {
            self.index -= 1;
            Some(self.history[self.index].clone())
        } else {
            None
        }
    }

    pub fn forward(&mut self) -> Option<PathBuf> {
        if self.index + 1 < self.history.len() {
            self.index += 1;
            Some(self.history[self.index].clone())
        } else {
            None
        }
    }

    pub fn can_back(&self) -> bool {
        self.index > 0
    }

    pub fn can_forward(&self) -> bool {
        self.index + 1 < self.history.len()
    }

    /// Reescreve entradas iguais a `old` ou sob `old/` para o mesmo
    /// lugar relativo sob `new` (renomear/mover a pasta pelo app).
    pub fn remap_prefix(&mut self, old: &Path, new: &Path) {
        for h in &mut self.history {
            if h == old {
                *h = new.to_path_buf();
            } else if let Ok(rest) = h.strip_prefix(old) {
                *h = new.join(rest);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack() -> NavigationStack {
        let mut s = NavigationStack::new(PathBuf::from("/home/john"));
        s.push(PathBuf::from("/home/john/Documentos"));
        s.push(PathBuf::from("/home/john/Documentos/projetos"));
        s
    }

    #[test]
    fn back_forward_and_bounds() {
        let mut s = stack();
        assert!(s.can_back());
        assert!(!s.can_forward());
        assert_eq!(s.back(), Some(PathBuf::from("/home/john/Documentos")));
        assert_eq!(s.back(), Some(PathBuf::from("/home/john")));
        assert_eq!(s.back(), None);
        assert_eq!(s.forward(), Some(PathBuf::from("/home/john/Documentos")));
        assert_eq!(s.current(), Some(Path::new("/home/john/Documentos")));
    }

    #[test]
    fn push_truncates_future_and_dedups_current() {
        let mut s = stack();
        s.back();
        s.push(PathBuf::from("/home/john/Imagens"));
        assert!(!s.can_forward());
        assert_eq!(s.current(), Some(Path::new("/home/john/Imagens")));
        // repetir a mesma pasta não duplica a entrada
        let before = s.history.len();
        s.push(PathBuf::from("/home/john/Imagens"));
        assert_eq!(s.history.len(), before);
    }

    #[test]
    fn remap_rewrites_prefixes() {
        let mut s = stack();
        s.remap_prefix(
            Path::new("/home/john/Documentos"),
            Path::new("/home/john/Docs"),
        );
        assert_eq!(s.back(), Some(PathBuf::from("/home/john/Docs")));
        assert_eq!(s.forward(), Some(PathBuf::from("/home/john/Docs/projetos")));
    }
}
