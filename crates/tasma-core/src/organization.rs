//! Banco de metadados de organizacao (doc 04): cores de pasta, tags e pins
//! vivem em um unico arquivo JSON central em XDG_DATA_HOME — nunca como
//! user's folders. Keyed by `path_key(path)` plus `(dev, ino)` validation;
//! prefixed remapping on rename/move done through the app (sec. 1.2).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::entry::{key_to_path, path_key, FolderColorId};
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderColorRecord {
    pub path: String,
    pub dev: u64,
    pub ino: u64,
    pub color: FolderColorIdSerde,
    pub updated_at: u64,
}

/// Serde-friendly stable string form of `FolderColorId` (doc 04 sec. 1.4:
/// stored as `"blue"`, never as an opaque integer).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FolderColorIdSerde(pub String);

impl From<FolderColorId> for FolderColorIdSerde {
    fn from(c: FolderColorId) -> Self {
        Self(c.as_str().to_string())
    }
}

impl FolderColorIdSerde {
    pub fn to_color(&self) -> Option<FolderColorId> {
        FolderColorId::from_str(&self.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tag {
    pub id: u64,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pin {
    pub path: String,
    pub label: String,
    #[serde(default)]
    pub dev_ino: Option<(u64, u64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OrganizationData {
    pub version: u32,
    #[serde(default)]
    pub colors: HashMap<String, FolderColorRecord>,
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// path_key -> tag ids
    #[serde(default)]
    pub tag_links: HashMap<String, Vec<u64>>,
    #[serde(default)]
    pub pins: Vec<Pin>,
    #[serde(default)]
    pub next_tag_id: u64,
}

#[derive(Debug, Clone)]
pub struct OrganizationStore {
    pub data: OrganizationData,
}

impl Default for OrganizationStore {
    fn default() -> Self {
        Self {
            data: OrganizationData {
                version: 1,
                ..Default::default()
            },
        }
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl OrganizationStore {
    /// Tolerant load: missing or corrupt file degrades to defaults (doc 01).
    pub fn load(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str::<OrganizationData>(&text)
                .map(|data| Self { data })
                .unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    /// Escrita atomica: arquivo temporario no mesmo diretorio + rename (doc 01, secao 6).
    pub fn save_atomic(&self, path: &Path) -> AppResult<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| AppError::from_io(parent, "criar pasta de dados", e))?;
        }
        let text = serde_json::to_string_pretty(&self.data)
            .map_err(|e| AppError::Archive(format!("serializar organizacao: {e}")))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, text).map_err(|e| AppError::from_io(&tmp, "gravar organizacao", e))?;
        fs::rename(&tmp, path).map_err(|e| AppError::from_io(path, "gravar organizacao", e))?;
        Ok(())
    }

    // ---- folder colors -------------------------------------------------

    pub fn set_color(
        &mut self,
        path: &Path,
        color: Option<FolderColorId>,
        dev_ino: Option<(u64, u64)>,
    ) {
        let key = path_key(path);
        match color {
            None => {
                self.data.colors.remove(&key);
            }
            Some(c) => {
                let (dev, ino) = dev_ino.unwrap_or((0, 0));
                self.data.colors.insert(
                    key.clone(),
                    FolderColorRecord {
                        path: key,
                        dev,
                        ino,
                        color: c.into(),
                        updated_at: now_secs(),
                    },
                );
            }
        }
    }

    /// Cor de um caminho, validada contra `(dev, ino)` quando conhecida:
    /// divergencia de inode significa pasta apagada e recriada — a cor
    /// antiga nao deve pintar a pasta nova (doc 04, secao 1.2).
    pub fn color_for(&self, path: &Path, dev_ino: Option<(u64, u64)>) -> Option<FolderColorId> {
        let rec = self.data.colors.get(&path_key(path))?;
        if let (Some((dev, ino)), true) = (dev_ino, rec.ino != 0) {
            if dev != rec.dev || ino != rec.ino {
                return None;
            }
        }
        rec.color.to_color()
    }

    // ---- tags ----------------------------------------------------------

    pub fn add_tag(&mut self, name: &str, color: Option<FolderColorId>) -> Tag {
        let name = name.trim().to_string();
        if let Some(existing) = self.data.tags.iter().find(|t| t.name == name) {
            return existing.clone();
        }
        self.data.next_tag_id += 1;
        let tag = Tag {
            id: self.data.next_tag_id,
            name,
            color: color.map(|c| c.as_str().to_string()),
        };
        self.data.tags.push(tag.clone());
        tag
    }

    pub fn tag_by_id(&self, id: u64) -> Option<&Tag> {
        self.data.tags.iter().find(|t| t.id == id)
    }

    pub fn toggle_tag(&mut self, path: &Path, tag_id: u64) {
        let key = path_key(path);
        let entry = self.data.tag_links.entry(key).or_default();
        if let Some(pos) = entry.iter().position(|&t| t == tag_id) {
            entry.remove(pos);
        } else {
            entry.push(tag_id);
        }
    }

    pub fn add_tag_to(&mut self, path: &Path, tag_id: u64) {
        let entry = self.data.tag_links.entry(path_key(path)).or_default();
        if !entry.contains(&tag_id) {
            entry.push(tag_id);
        }
    }

    pub fn remove_tag_from(&mut self, path: &Path, tag_id: u64) {
        if let Some(entry) = self.data.tag_links.get_mut(&path_key(path)) {
            entry.retain(|&t| t != tag_id);
        }
    }

    pub fn tags_for(&self, path: &Path) -> Vec<u64> {
        self.data
            .tag_links
            .get(&path_key(path))
            .cloned()
            .unwrap_or_default()
    }

    // ---- pins ----------------------------------------------------------

    /// Fixa um caminho. Retorna `false` quando ja estava fixado (sem duplicar).
    pub fn pin(&mut self, path: &Path, dev_ino: Option<(u64, u64)>) -> bool {
        let key = path_key(path);
        if self.data.pins.iter().any(|p| p.path == key) {
            return false;
        }
        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| key.clone());
        self.data.pins.push(Pin {
            path: key,
            label,
            dev_ino,
        });
        true
    }

    pub fn unpin(&mut self, path: &Path) {
        let key = path_key(path);
        self.data.pins.retain(|p| p.path != key);
    }

    pub fn is_pinned(&self, path: &Path) -> bool {
        let key = path_key(path);
        self.data.pins.iter().any(|p| p.path == key)
    }

    pub fn move_pin(&mut self, path: &Path, up: bool) {
        let key = path_key(path);
        let Some(pos) = self.data.pins.iter().position(|p| p.path == key) else {
            return;
        };
        if up && pos > 0 {
            self.data.pins.swap(pos, pos - 1);
        } else if !up && pos + 1 < self.data.pins.len() {
            self.data.pins.swap(pos, pos + 1);
        }
    }

    pub fn pin_paths(&self) -> Vec<PathBuf> {
        self.data
            .pins
            .iter()
            .map(|p| key_to_path(&p.path))
            .collect()
    }

    // ---- remapping -----------------------------------------------------

    /// Reescreve todo caminho gravado igual ou sob `old_prefix` para o
    /// matching path under `new_prefix` (doc 04 sec. 1.2). Colors, tag
    /// os links de tags e pins se movem juntos.
    pub fn remap_prefix(&mut self, old_prefix: &Path, new_prefix: &Path) {
        fn remap_key(key: &str, old: &Path, new: &Path) -> Option<String> {
            let p = key_to_path(key);
            if p == old {
                Some(path_key(new))
            } else if let Ok(rest) = p.strip_prefix(old) {
                Some(path_key(&new.join(rest)))
            } else {
                None
            }
        }

        let mut colors: HashMap<String, FolderColorRecord> = HashMap::new();
        for (k, mut rec) in self.data.colors.drain() {
            if let Some(new_key) = remap_key(&k, old_prefix, new_prefix) {
                rec.path = new_key.clone();
                colors.insert(new_key, rec);
            } else {
                colors.insert(k, rec);
            }
        }
        self.data.colors = colors;

        let mut links: HashMap<String, Vec<u64>> = HashMap::new();
        for (k, v) in self.data.tag_links.drain() {
            let new_key = remap_key(&k, old_prefix, new_prefix).unwrap_or(k);
            links.insert(new_key, v);
        }
        self.data.tag_links = links;

        for pin in &mut self.data.pins {
            if let Some(new_key) = remap_key(&pin.path, old_prefix, new_prefix) {
                pin.path = new_key;
            }
        }
    }

    /// Duplicate every color/tag record under `old_prefix` onto
    /// `new_prefix` (mantendo os originais) — usado quando o app copia
    /// uma arvore: a copia herda a cor da pasta, a origem fica com a dela.
    pub fn copy_prefix(&mut self, old_prefix: &Path, new_prefix: &Path) {
        fn remap_key(key: &str, old: &Path, new: &Path) -> Option<String> {
            let p = key_to_path(key);
            if p == old {
                Some(path_key(new))
            } else if let Ok(rest) = p.strip_prefix(old) {
                Some(path_key(&new.join(rest)))
            } else {
                None
            }
        }
        let mut new_colors: Vec<(String, FolderColorRecord)> = Vec::new();
        for (k, rec) in &self.data.colors {
            if let Some(new_key) = remap_key(k, old_prefix, new_prefix) {
                let mut copy = rec.clone();
                copy.path = new_key.clone();
                copy.dev = 0;
                copy.ino = 0;
                copy.updated_at = now_secs();
                new_colors.push((new_key, copy));
            }
        }
        for (k, v) in new_colors {
            self.data.colors.insert(k, v);
        }
        let mut new_links: Vec<(String, Vec<u64>)> = Vec::new();
        for (k, v) in &self.data.tag_links {
            if let Some(new_key) = remap_key(k, old_prefix, new_prefix) {
                new_links.push((new_key, v.clone()));
            }
        }
        for (k, v) in new_links {
            self.data.tag_links.insert(k, v);
        }
    }

    /// Drop color records whose path no longer exists (orphan sweep at load).
    pub fn prune_orphan_colors(&mut self) {
        let colors = &mut self.data.colors;
        colors.retain(|k, _| key_to_path(k).exists());
    }
}
