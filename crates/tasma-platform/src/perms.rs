//! Formatacao de permissoes Unix e resolucao de nomes uid/gid
//! (doc 05, secao 3): `rwxr-xr-x` incluindo os bits especiais
//! `s`/`S`/`t`/`T`; nomes lidos de `/etc/passwd` e `/etc/group` com cache;
//! ids desconhecidos mostram o numero.

use std::collections::HashMap;
use std::fs;
use std::sync::OnceLock;

pub fn format_mode(mode: u32) -> String {
    let mut s = String::with_capacity(10);
    let type_char = match mode & 0o170000 {
        0o100000 => '-',
        0o040000 => 'd',
        0o120000 => 'l',
        0o010000 => 'p',
        0o140000 => 's',
        0o060000 => 'b',
        0o020000 => 'c',
        _ => '?',
    };
    s.push(type_char);
    let bits = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    for (i, (bit, ch)) in bits.iter().enumerate() {
        let present = mode & bit != 0;
        let mut c = if present { *ch } else { '-' };
        // bits especiais substituem as posicoes de execucao
        if i == 2 {
            if mode & 0o4000 != 0 {
                c = if present { 's' } else { 'S' };
            }
        } else if i == 5 {
            if mode & 0o2000 != 0 {
                c = if present { 's' } else { 'S' };
            }
        } else if i == 8 && mode & 0o1000 != 0 {
            c = if present { 't' } else { 'T' };
        }
        s.push(c);
    }
    s
}

fn parse_id_names(path: &str) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    if let Ok(text) = fs::read_to_string(path) {
        for line in text.lines() {
            let mut fields = line.split(':');
            let Some(name) = fields.next() else { continue };
            let Some(id) = fields.next() else { continue };
            if let Ok(id) = id.parse::<u32>() {
                map.insert(id, name.to_string());
            }
        }
    }
    map
}

fn passwd() -> &'static HashMap<u32, String> {
    static MAP: OnceLock<HashMap<u32, String>> = OnceLock::new();
    MAP.get_or_init(|| parse_id_names("/etc/passwd"))
}

fn group() -> &'static HashMap<u32, String> {
    static MAP: OnceLock<HashMap<u32, String>> = OnceLock::new();
    MAP.get_or_init(|| parse_id_names("/etc/group"))
}

pub fn user_name(uid: u32) -> String {
    passwd()
        .get(&uid)
        .cloned()
        .unwrap_or_else(|| uid.to_string())
}

pub fn group_name(gid: u32) -> String {
    group()
        .get(&gid)
        .cloned()
        .unwrap_or_else(|| gid.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_formatting_includes_special_bits() {
        assert_eq!(format_mode(0o100644), "-rw-r--r--");
        assert_eq!(format_mode(0o40755), "drwxr-xr-x");
        assert_eq!(format_mode(0o120777), "lrwxrwxrwx");
        assert_eq!(format_mode(0o104755), "-rwsr-xr-x");
        assert_eq!(format_mode(0o41777), "drwxrwxrwt"); // /tmp style sticky
        assert_eq!(format_mode(0o100640), "-rw-r-----");
    }
}
