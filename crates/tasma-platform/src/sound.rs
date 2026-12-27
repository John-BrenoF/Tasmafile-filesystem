const DELETANDO_MP3: &[u8] = include_bytes!("../assets/deletando.mp3");

pub fn play_delete_sound() {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(
            std::path::Path::new(&home)
                .join(".cache")
                .join("tasmafile-deletando.mp3"),
        );
    }
    if let Some(cache) = std::env::var_os("XDG_CACHE_HOME") {
        candidates.push(std::path::Path::new(&cache).join("tasmafile-deletando.mp3"));
    }
    candidates.push(std::env::temp_dir().join("tasmafile-deletando.mp3"));
    for path in &candidates {
        let _ = std::fs::write(path, DELETANDO_MP3);
    }
    for path in &candidates {
        let file = path.to_string_lossy().into_owned();
        if crate::host::host_status("paplay", &[&file, "--volume=65536"]) {
            return;
        }
        if crate::host::host_status("pw-play", &[&file]) {
            return;
        }
    }
}

pub fn play_notification_sound() {
    let sound = "/usr/share/sounds/freedesktop/stereo/bell.oga";
    if crate::host::host_status("paplay", &[sound, "--volume=65536"]) {
        return;
    }
    let _ = crate::host::host_status("pw-play", &[sound]);
}
