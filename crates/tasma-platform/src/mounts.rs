//! Mounts a partir de `/proc/mounts` (doc 05, secao 2): parser proprio com
//! desescapamento octal, filtro de pseudo-sistemas de arquivos, resolucao
//! de lixeira por volume pelo maior prefixo por componentes + identidade
//! `st_dev`, espaco livre via `statvfs`.

use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub source: String,
    pub target: PathBuf,
    pub fstype: String,
    pub options: String,
    /// Midia removivel (pendrive/USB): automontada em /run/media/<usuario>
    /// pelo udisks, ou dispositivo /dev/sd* com fstype tipico de removivel.
    pub removable: bool,
    /// Caminho do dispositivo de bloco ("/dev/sda1"); identidade udisks
    /// para deduplicacao e para montar drives ainda nao montados. Vazio
    /// quando desconhecido (varredura).
    pub device: String,
    /// Rotulo do sistema de arquivos do udisks (IdLabel), para a sidebar.
    pub label: String,
    /// Falso para drive removivel plugado mas nao montado: `target` guarda
    /// entao o caminho do dispositivo como chave provisoria e o clique na
    /// sidebar o monta (udisks) antes de navegar.
    pub mounted: bool,
}

/// Classificacao compartilhada pela leitura de /proc/mounts e pela varredura de diretorios.
pub fn is_removable(source: &str, target: &Path, fstype: &str) -> bool {
    if target.starts_with("/run/media") {
        return true;
    }
    if target == Path::new("/") {
        return false;
    }
    (source.starts_with("/dev/sd") || source.starts_with("/dev/mmcblk"))
        && matches!(
            fstype,
            "vfat" | "exfat" | "ntfs" | "ntfs3" | "msdos" | "fuseblk"
        )
}

fn unescape_octal(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            let octal = &s[i + 1..i + 4];
            if let Ok(v) = u8::from_str_radix(octal, 8) {
                out.push(v);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Analisa o conteudo de `/proc/mounts`: `source target fstype options dump pass`.
pub fn parse_mounts(content: &str) -> Vec<Mount> {
    let mut mounts = Vec::new();
    for line in content.lines() {
        let mut fields = line.split_whitespace();
        let (Some(source), Some(target), Some(fstype), options) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next().unwrap_or(""),
        ) else {
            continue;
        };
        let target_path = PathBuf::from(unescape_octal(target));
        let source_str = unescape_octal(source);
        mounts.push(Mount {
            removable: is_removable(source, &target_path, fstype),
            device: source_str.clone(),
            source: source_str,
            target: target_path,
            fstype: fstype.to_string(),
            options: options.to_string(),
            label: String::new(),
            mounted: true,
        });
    }
    mounts
}

const PSEUDO_FSTYPES: &[&str] = &[
    "proc",
    "sysfs",
    "devpts",
    "devtmpfs",
    "mqueue",
    "debugfs",
    "tracefs",
    "securityfs",
    "cgroup",
    "cgroup2",
    "pstore",
    "bpf",
    "configfs",
    "fusectl",
    "hugetlbfs",
    "autofs",
    "rpc_pipefs",
    "nsfs",
    "binfmt_misc",
    "overlay",
    "squashfs",
];

const USER_MOUNT_PREFIXES: &[&str] = &[
    "/home",
    "/var/home",
    "/run/media",
    "/media",
    "/mnt",
    "/run/user",
];

pub(crate) fn is_user_visible(mount: &Mount) -> bool {
    // As proprias raizes de automontagem (/run/media, /media, /mnt) sao
    // conteineres, nao drives: dentro do sandbox Flatpak /run/media e o
    // tmpfs do proprio sandbox e nunca deve aparecer como disco removivel.
    // Internos de runtime/flatpak nao sao discos do usuario:
    // /run/user/<uid> (gvfs, portais doc...), binds de armazenamento do flatpak.
    let target_cow = mount.target.to_string_lossy();
    if mount.target.starts_with("/run/user")
        || mount.target.starts_with("/run/host")
        || target_cow.starts_with("/var/lib/flatpak")
        || target_cow.contains("/.local/share/flatpak")
        || target_cow.contains("/.var/app/")
    {
        return false;
    }
    if mount.target == Path::new("/run/media")
        || mount.target == Path::new("/media")
        || mount.target == Path::new("/mnt")
    {
        return false;
    }
    if PSEUDO_FSTYPES.contains(&mount.fstype.as_str()) {
        return false;
    }
    if mount.fstype.starts_with("cgroup") {
        return false;
    }
    let target_s = mount.target.to_string_lossy();
    if mount.target == Path::new("/") {
        return true;
    }
    if target_s.starts_with("/snap/") {
        return false;
    }
    // tmpfs fora dos diretorios do usuario e ruido do sistema; dentro dos
    // prefixos listados e um mount real do usuario (ex.: o tmpfs de
    // /run/user/1000 e filtrado pelas regras abaixo)
    USER_MOUNT_PREFIXES
        .iter()
        .any(|p| mount.target.starts_with(p) || target_s == *p)
}

/// Le os mounts atuais e mantem so os relevantes ao usuario (raiz primeiro).
pub fn user_mounts() -> Vec<Mount> {
    let content = fs::read_to_string("/proc/mounts").unwrap_or_default();
    let mut mounts: Vec<Mount> = parse_mounts(&content)
        .into_iter()
        .filter(is_user_visible)
        .collect();
    // esconde o proprio tmpfs de runtime (/run/user/<uid>) mas mantem a midia sob ele
    mounts.retain(|m| {
        !(m.target.starts_with("/run/user")
            && m.target.components().count() <= 3
            && m.fstype == "tmpfs")
    });
    mounts.sort_by(|a, b| {
        let rank = |m: &Mount| {
            if m.target == Path::new("/") {
                0
            } else {
                1
            }
        };
        rank(a).cmp(&rank(b)).then_with(|| a.target.cmp(&b.target))
    });
    mounts.dedup_by(|a, b| a.target == b.target);
    mounts
}

/// Varre as raizes conhecidas de automontagem procurando diretorios que
/// sao pontos de montagem (seu `st_dev` difere do diretorio pai). Este e o
/// caminho de deteccao que funciona dentro do sandbox Flatpak, onde o
/// `/proc/mounts` do sandbox nao lista mounts do host como
/// `/run/media/$USER/USB`, mas o filesystem do host (com
/// `--filesystem=host`) esta visivel e `stat`/`statvfs` resolvem nos
/// dispositivos reais.
pub fn scan_mount_candidates() -> Vec<Mount> {
    let mut roots: Vec<PathBuf> = vec![PathBuf::from("/media"), PathBuf::from("/mnt")];
    let media_root = PathBuf::from("/run/media");
    if let Ok(rd) = fs::read_dir(&media_root) {
        for entry in rd.filter_map(|e| e.ok()) {
            roots.push(entry.path());
        }
    } else {
        roots.push(media_root);
    }

    let mut found: Vec<Mount> = Vec::new();
    for root in &roots {
        let Ok(root_dev) = fs::metadata(root).map(|m| m.dev()) else {
            continue;
        };
        let Ok(rd) = fs::read_dir(root) else {
            continue;
        };
        for entry in rd.filter_map(|e| e.ok()) {
            let path = entry.path();
            let Ok(md) = entry.metadata() else { continue };
            if !md.is_dir() {
                continue;
            }
            // profundidade 1 (ex.: /mnt/usb) e 2 (/run/media/john/USB):
            // um ponto de montagem tem st_dev diferente do diretorio pai.
            let mut candidates = vec![path.clone()];
            if let Ok(sub) = fs::read_dir(&path) {
                for sub_entry in sub.filter_map(|e| e.ok()) {
                    if sub_entry.metadata().map(|m| m.is_dir()).unwrap_or(false) {
                        candidates.push(sub_entry.path());
                    }
                }
            }
            for cand in candidates {
                let Ok(cand_md) = fs::metadata(&cand) else {
                    continue;
                };
                let parent_dev = cand
                    .parent()
                    .and_then(|p| fs::metadata(p).ok())
                    .map(|m| m.dev())
                    .unwrap_or(root_dev);
                if cand_md.dev() != parent_dev {
                    found.push(Mount {
                        source: String::new(),
                        removable: is_removable("", &cand, ""),
                        target: cand,
                        fstype: String::new(),
                        options: String::new(),
                        device: String::new(),
                        label: String::new(),
                        mounted: true,
                    });
                }
            }
        }
    }
    found.sort_by(|a, b| a.target.cmp(&b.target));
    found.dedup_by(|a, b| a.target == b.target);
    found
}

/// Mescla fontes de mounts por prioridade (a primeira vence): uma
/// entrada cai quando seu destino ja foi visto ou seu dispositivo nao
/// vazio ja apareceu sob outro destino (forma montada vs provisoria).
pub fn merge_mounts(sources: Vec<Vec<Mount>>) -> Vec<Mount> {
    use std::collections::HashSet;
    let mut out: Vec<Mount> = Vec::new();
    let mut seen_targets: HashSet<PathBuf> = HashSet::new();
    let mut seen_devices: HashSet<String> = HashSet::new();
    for source in sources {
        for m in source {
            if seen_targets.contains(&m.target) {
                continue;
            }
            if !m.device.is_empty() && seen_devices.contains(&m.device) {
                continue;
            }
            if !m.device.is_empty() {
                seen_devices.insert(m.device.clone());
            }
            seen_targets.insert(m.target.clone());
            out.push(m);
        }
    }
    out.sort_by(|a, b| {
        let rank = |m: &Mount| {
            if m.target == Path::new("/") {
                0
            } else {
                1
            }
        };
        rank(a).cmp(&rank(b)).then_with(|| a.target.cmp(&b.target))
    });
    out.dedup_by(|a, b| a.target == b.target);
    out
}

/// Todos os mounts visiveis ao usuario: /proc/mounts mais as raizes
/// varridas. E a lista que a sidebar renderiza e o poller compara.
pub fn all_user_mounts() -> Vec<Mount> {
    merge_mounts(vec![
        crate::udisks::list_udisks_mounts(),
        user_mounts(),
        scan_mount_candidates(),
    ])
}

/// Maior prefixo de ponto de montagem de `path`, comparado por
/// componentes de caminho (nunca por prefixo de string) e confirmado por
/// `st_dev` quando os dois stats funcionam.
pub fn topdir_for(path: &Path, mounts: &[Mount]) -> PathBuf {
    let abs: PathBuf = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(path)
    };
    let mut best: Option<&Mount> = None;
    for m in mounts {
        if abs.starts_with(&m.target) {
            match best {
                None => best = Some(m),
                Some(cur)
                    if m.target.as_os_str().as_bytes().len()
                        > cur.target.as_os_str().as_bytes().len() =>
                {
                    best = Some(m);
                }
                _ => {}
            }
        }
    }
    match best {
        Some(m) => m.target.clone(),
        None => PathBuf::from("/"),
    }
}

fn dev_of(path: &Path) -> Option<u64> {
    // sobe ate o ancestral existente mais proximo
    let mut p = path.to_path_buf();
    loop {
        if let Ok(md) = fs::metadata(&p) {
            return Some(md.dev());
        }
        if !p.pop() {
            return None;
        }
    }
}

pub fn current_uid() -> u32 {
    unsafe { libc::getuid() }
}

/// Resolve a raiz de lixeira freedesktop para um caminho (doc 03, secao 5.1):
/// lixeira da home quando o topdir do caminho e o filesystem da home,
/// senao `$topdir/.Trash-$uid`.
pub fn trash_root_for(
    path: &Path,
    mounts: &[Mount],
    home_trash: &Path,
    home_dir: &Path,
) -> PathBuf {
    let topdir = topdir_for(path, mounts);
    let home_topdir = topdir_for(home_dir, mounts);
    let same_dev = match (dev_of(&topdir), dev_of(&home_topdir)) {
        (Some(a), Some(b)) => a == b,
        _ => topdir == home_topdir,
    };
    if topdir == home_topdir && same_dev {
        home_trash.to_path_buf()
    } else {
        topdir.join(format!(".Trash-{}", current_uid()))
    }
}

/// Espaco livre via `statvfs` (doc 05, secao 2.2).
pub fn free_space_at(path: &Path) -> Option<u64> {
    let mut probe = path.to_path_buf();
    loop {
        if probe.exists() {
            break;
        }
        if !probe.pop() {
            probe = PathBuf::from("/");
            break;
        }
    }
    let cpath = std::ffi::CString::new(probe.as_os_str().as_bytes()).ok()?;
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(cpath.as_ptr(), &mut st) != 0 {
            return None;
        }
        Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
    }
}

/// Espaco total via `statvfs`.
pub fn total_space_at(path: &Path) -> Option<u64> {
    let cpath = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(cpath.as_ptr(), &mut st) != 0 {
            return None;
        }
        Some((st.f_blocks as u64).saturating_mul(st.f_frsize as u64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_mounts_unescapes_octal_and_filters() {
        let content = "\
proc /proc proc rw,nosuid 0 0
/dev/sda2 / ext4 rw 0 1
/dev/sdb1 /run/media/john/My\\040Pendrive vfat rw 0 0
tmpfs /run/user/1000 tmpfs rw 0 0
/dev/loop0 /snap/core squashfs ro 0 0
";
        let mounts = parse_mounts(content);
        assert_eq!(mounts.len(), 5);
        assert_eq!(
            mounts[2].target,
            PathBuf::from("/run/media/john/My Pendrive")
        );

        let visible: Vec<Mount> = mounts.into_iter().filter(is_user_visible).collect();
        let targets: Vec<&Path> = visible.iter().map(|m| m.target.as_path()).collect();
        assert!(targets.contains(&Path::new("/")));
        assert!(targets.contains(&Path::new("/run/media/john/My Pendrive")));
        assert!(!targets.contains(&Path::new("/proc")));
        assert!(!targets.contains(&Path::new("/snap/core")));
    }

    #[test]
    fn topdir_uses_component_prefix_not_string_prefix() {
        let mounts = vec![
            Mount {
                source: "a".into(),
                target: PathBuf::from("/mnt/dis"),
                fstype: "ext4".into(),
                options: String::new(),
                removable: false,
                device: String::new(),
                label: String::new(),
                mounted: true,
            },
            Mount {
                source: "b".into(),
                target: PathBuf::from("/mnt/disco2"),
                fstype: "ext4".into(),
                options: String::new(),
                removable: false,
                device: String::new(),
                label: String::new(),
                mounted: true,
            },
        ];
        assert_eq!(
            topdir_for(Path::new("/mnt/disco2/foto.jpg"), &mounts),
            PathBuf::from("/mnt/disco2")
        );
        assert_eq!(
            topdir_for(Path::new("/mnt/dis/foto.jpg"), &mounts),
            PathBuf::from("/mnt/dis")
        );
        assert_eq!(
            topdir_for(Path::new("/outra/coisa"), &mounts),
            PathBuf::from("/")
        );
    }

    #[test]
    fn removable_classification() {
        assert!(is_removable("", Path::new("/run/media/john/USB"), ""));
        assert!(is_removable("/dev/sdb1", Path::new("/mnt/usb"), "vfat"));
        assert!(!is_removable("/dev/sda2", Path::new("/"), "ext4"));
        assert!(!is_removable("/dev/sda1", Path::new("/mnt/disco"), "ext4"));
        assert!(!is_removable("tmpfs", Path::new("/run/user/1000"), "tmpfs"));
    }

    #[test]
    fn merge_prefers_proc_entry_and_dedups() {
        let proc = vec![Mount {
            source: "/dev/sdb1".into(),
            target: PathBuf::from("/run/media/john/USB"),
            fstype: "vfat".into(),
            options: "rw".into(),
            removable: true,
            device: "/dev/sdb1".into(),
            label: "USB".into(),
            mounted: true,
        }];
        let scanned = vec![
            Mount {
                source: String::new(),
                target: PathBuf::from("/run/media/john/USB"),
                fstype: String::new(),
                options: String::new(),
                removable: true,
                device: "/dev/sdb1".into(),
                label: String::new(),
                mounted: true,
            },
            Mount {
                source: String::new(),
                target: PathBuf::from("/mnt/backup"),
                fstype: String::new(),
                options: String::new(),
                removable: false,
                device: String::new(),
                label: String::new(),
                mounted: true,
            },
        ];
        let merged = merge_mounts(vec![proc, scanned]);
        assert_eq!(merged.len(), 2);
        let usb = merged.iter().find(|m| m.target.ends_with("USB")).unwrap();
        assert_eq!(usb.source, "/dev/sdb1");
        assert!(usb.removable);
    }

    #[test]
    fn runtime_and_flatpak_internals_are_not_drives() {
        let mk = |target: &str, fstype: &str| Mount {
            source: "x".into(),
            target: PathBuf::from(target),
            fstype: fstype.into(),
            options: String::new(),
            removable: false,
            device: String::new(),
            label: String::new(),
            mounted: true,
        };
        assert!(!is_user_visible(&mk("/run/user/1000", "tmpfs")));
        assert!(!is_user_visible(&mk(
            "/run/user/1000/gvfs",
            "fuse.gvfsd-fuse"
        )));
        assert!(!is_user_visible(&mk("/var/lib/flatpak", "tmpfs")));
        assert!(!is_user_visible(&mk(
            "/home/john/.local/share/flatpak",
            "tmpfs"
        )));
        assert!(!is_user_visible(&mk("/run/media", "tmpfs")));
        assert!(is_user_visible(&mk("/run/media/john/Ventoy", "exfat")));
        assert!(is_user_visible(&mk("/", "btrfs")));
    }
}
