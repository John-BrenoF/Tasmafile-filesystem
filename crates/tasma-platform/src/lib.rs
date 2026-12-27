//! tasma-platform: tudo que e substituivel da "natureza Linux" (doc 06):
//! caminhos XDG, /proc/mounts, vigia inotify, xdg-open, permissoes Unix.

pub mod flatpak;
pub(crate) mod host;
pub mod icons;
pub mod mounts;
pub mod notifications;
pub mod open_with;
pub mod perms;
pub mod sound;
pub mod thumbs;
pub mod udisks;
pub mod watcher;
pub mod xdg;
