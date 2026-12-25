//! Enumeracao via udisks2 (doc 05, secao 2, fonte de verdade n. 1).
//!
//! Este e o caminho de deteccao que funciona em todo lugar: no host e
//! dentro do sandbox Flatpak (com `--talk-name=org.freedesktop.UDisks2`)
//! o daemon reporta drives removiveis mesmo quando nada os montou —
//! o caso comum num desktop tiling sem automontador. A sidebar lista
//! esses drives; clicar monta e o app navega para o mountpoint retornado.
//!
//! O transporte e a ferramenta `gdbus` (presente no host e no runtime
//! freedesktop) com guarda de `timeout` de 5 s; a saida em texto de
//! variantes e analisada por `parse_managed_objects`, testada contra o
//! formato real. Falha (sem daemon, sem permissao) degrada para lista
//! vazia — /proc/mounts + varredura ainda cobrem midias montadas.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::mounts::{is_removable, is_user_visible, Mount};

fn gdbus_call(args: &[&str]) -> Option<String> {
    crate::host::host_output("gdbus", args)
}

fn prop_str(segment: &str, key: &str) -> Option<String> {
    let needle = format!("'{key}': <'");
    let start = segment.find(&needle)? + needle.len();
    let end = segment[start..].find('\'')? + start;
    Some(segment[start..end].to_string())
}

fn prop_objectpath(segment: &str, key: &str) -> Option<String> {
    let needle = format!("'{key}': <objectpath '");
    let start = segment.find(&needle)? + needle.len();
    let end = segment[start..].find('\'')? + start;
    Some(segment[start..end].to_string())
}

fn prop_byte_str(segment: &str, key: &str) -> Option<String> {
    let needle = format!("'{key}': <b'");
    let start = segment.find(&needle)? + needle.len();
    let end = segment[start..].find('\'')? + start;
    Some(segment[start..end].to_string())
}

fn prop_bool(segment: &str, key: &str) -> Option<bool> {
    let needle = format!("'{key}': <");
    let start = segment.find(&needle)? + needle.len();
    let rest = &segment[start..];
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

/// Analisa `'MountPoints': <[b'/caminho', ...]>` (ou `<@aay []>` quando vazio).
fn parse_mountpoints(segment: &str) -> Vec<String> {
    let Some(key_at) = segment.find("'MountPoints'") else {
        return Vec::new();
    };
    let Some(lt) = segment[key_at..].find('<').map(|i| key_at + i) else {
        return Vec::new();
    };
    let rest = &segment[lt + 1..];
    if rest.starts_with('@') {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut s = rest;
    while let Some(p) = s.find("b'") {
        let after = &s[p + 2..];
        let Some(e) = after.find('\'') else { break };
        out.push(after[..e].to_string());
        s = &after[e + 1..];
        if s.starts_with(']') {
            break;
        }
    }
    out
}

/// Converte o texto de variantes do GetManagedObjects em entradas Mount.
/// Sistemas montados mantem so pontos visiveis ao usuario; desmontados
/// so ficam quando o drive e removivel (pendrives aparecem na sidebar
/// antes de qualquer automontagem).
pub fn parse_managed_objects(text: &str) -> Vec<Mount> {
    // divide em segmentos por objeto a partir dos marcadores de caminho
    let marker = "'/org/freedesktop/UDisks2/";
    let mut starts: Vec<usize> = Vec::new();
    let mut from = 0;
    while let Some(p) = text[from..].find(marker) {
        let at = from + p;
        // Cabecalhos de objeto sao seguidos de "': {"; referencias dentro
        // de um valor de propriedade sao seguidas de "'>" e nao dividem.
        // (O primeiro objeto vem como "objectpath '/org/...': {", que a
        // heuristica antiga de separador perdia por completo.)
        let after = &text[at + marker.len()..];
        let is_header = after
            .find('\'')
            .map(|close| after[close..].starts_with("': {"))
            .unwrap_or(false);
        if is_header {
            starts.push(at);
        }
        from = at + marker.len();
    }
    let mut segments: Vec<(String, &str)> = Vec::new();
    for (i, start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(text.len());
        let seg = &text[*start..end];
        let path_end = seg[1..].find('\'').map(|i| i + 1).unwrap_or(0);
        let path = seg[1..path_end].to_string();
        segments.push((path, seg));
    }

    let mut drive_removable: HashMap<String, bool> = HashMap::new();
    for (path, seg) in &segments {
        if path.contains("/drives/") && seg.contains("org.freedesktop.UDisks2.Drive") {
            let removable = prop_bool(seg, "Removable").unwrap_or(false)
                || prop_bool(seg, "MediaRemovable").unwrap_or(false);
            drive_removable.insert(path.clone(), removable);
        }
    }

    let mut out = Vec::new();
    for (path, seg) in &segments {
        if !path.contains("/block_devices/") {
            continue;
        }
        if !seg.contains("org.freedesktop.UDisks2.Filesystem") {
            continue;
        }
        let Some(device) = prop_byte_str(seg, "Device") else {
            continue;
        };
        let drive_path = prop_objectpath(seg, "Drive").unwrap_or_default();
        let drive_is_removable = drive_removable.get(&drive_path).copied().unwrap_or(false);
        let label = prop_str(seg, "IdLabel").unwrap_or_default();
        let mountpoints = parse_mountpoints(seg);

        if let Some(mp) = mountpoints.first() {
            let target = PathBuf::from(mp);
            let removable = drive_is_removable || is_removable(&device, &target, "");
            let mount = Mount {
                source: device.clone(),
                target,
                fstype: String::new(),
                options: String::new(),
                removable,
                device: device.clone(),
                label,
                mounted: true,
            };
            if removable || is_user_visible(&mount) {
                out.push(mount);
            }
        } else if drive_is_removable {
            out.push(Mount {
                source: device.clone(),
                target: PathBuf::from(&device),
                fstype: String::new(),
                options: String::new(),
                removable: true,
                device,
                label,
                mounted: false,
            });
        }
    }
    out
}

/// Enumera drives/sistemas de arquivos do udisks2 como entradas Mount.
/// Vetor vazio em qualquer falha (sem daemon, sem permissao D-Bus).
pub fn list_udisks_mounts() -> Vec<Mount> {
    let Some(text) = gdbus_call(&[
        "call",
        "--system",
        "--dest",
        "org.freedesktop.UDisks2",
        "--object-path",
        "/org/freedesktop/UDisks2",
        "--method",
        "org.freedesktop.DBus.ObjectManager.GetManagedObjects",
    ]) else {
        return Vec::new();
    };
    parse_managed_objects(&text)
}

/// Monta um dispositivo de bloco via udisks2; retorna o caminho montado.
pub fn mount_device(device: &str) -> Result<String, String> {
    let name = device.rsplit('/').next().unwrap_or(device);
    let object = format!("/org/freedesktop/UDisks2/block_devices/{name}");
    let out = gdbus_call(&[
        "call",
        "--system",
        "--dest",
        "org.freedesktop.UDisks2",
        "--object-path",
        &object,
        "--method",
        "org.freedesktop.UDisks2.Filesystem.Mount",
        "{}",
    ])
    .ok_or_else(|| format!("udisks2 recusou montar {device} (sem daemon ou sem permissao)"))?;
    // a saida vem como: ('/run/media/john/Ventoy',)
    let start = out.find('\'').ok_or("resposta inesperada do udisks2")? + 1;
    let end = out[start..]
        .find('\'')
        .ok_or("resposta inesperada do udisks2")?
        + start;
    let mp = &out[start..end];
    if mp.is_empty() || !Path::new(mp).is_dir() {
        return Err(format!("mountpoint invalido retornado: {mp}"));
    }
    Ok(mp.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Formato real, enxuto, da saida do GetManagedObjects via gdbus.
    const SAMPLE: &str = "({objectpath '/org/freedesktop/UDisks2/drives/Mass_Storage': {'org.freedesktop.UDisks2.Drive': {'Removable': <true>, 'MediaRemovable': <true>}}, '/org/freedesktop/UDisks2/block_devices/sda1': {'org.freedesktop.UDisks2.Filesystem': {'MountPoints': <[b'/run/media/john/Ventoy']>}, 'org.freedesktop.UDisks2.Block': {'Device': <b'/dev/sda1'>, 'Drive': <objectpath '/org/freedesktop/UDisks2/drives/Mass_Storage'>, 'IdLabel': <'Ventoy'>}}, '/org/freedesktop/UDisks2/block_devices/sda2': {'org.freedesktop.UDisks2.Filesystem': {'MountPoints': <@aay []>}, 'org.freedesktop.UDisks2.Block': {'Device': <b'/dev/sda2'>, 'Drive': <objectpath '/org/freedesktop/UDisks2/drives/Mass_Storage'>, 'IdLabel': <'VTOYEFI'>}}, '/org/freedesktop/UDisks2/block_devices/nvme0n1p2': {'org.freedesktop.UDisks2.Filesystem': {'MountPoints': <[b'/', b'/home']>}, 'org.freedesktop.UDisks2.Block': {'Device': <b'/dev/nvme0n1p2'>, 'Drive': <objectpath '/org/freedesktop/UDisks2/drives/NVMe'>, 'IdLabel': <''>}}, '/org/freedesktop/UDisks2/drives/NVMe': {'org.freedesktop.UDisks2.Drive': {'Removable': <false>}}}";

    #[test]
    fn parses_mounted_and_unmounted_removable() {
        let mounts = parse_managed_objects(SAMPLE);
        let ventoy = mounts
            .iter()
            .find(|m| m.device == "/dev/sda1")
            .expect("sda1 mounted");
        assert!(ventoy.mounted);
        assert!(ventoy.removable);
        assert_eq!(ventoy.target, PathBuf::from("/run/media/john/Ventoy"));
        assert_eq!(ventoy.label, "Ventoy");

        let vtoyefi = mounts
            .iter()
            .find(|m| m.device == "/dev/sda2")
            .expect("sda2 unmounted removable is listed");
        assert!(!vtoyefi.mounted);
        assert!(vtoyefi.removable);
        assert_eq!(vtoyefi.label, "VTOYEFI");

        let root = mounts
            .iter()
            .find(|m| m.device == "/dev/nvme0n1p2")
            .expect("system disk mounted");
        assert!(root.mounted);
        assert!(!root.removable);
        assert_eq!(root.target, PathBuf::from("/"));
    }
}
