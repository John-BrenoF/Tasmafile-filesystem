const DELETANDO_MP3: &[u8] = include_bytes!("../assets/deletando.mp3");

pub fn play_delete_sound() {
    let path = std::env::temp_dir().join("tasmafile-deletando.mp3");
    let _ = std::fs::write(&path, DELETANDO_MP3);
    let file = path.to_string_lossy().into_owned();
    if crate::host::host_status("paplay", &[&file, "--volume=65536"]) {
        return;
    }
    let _ = crate::host::host_status("pw-play", &[&file]);
}

pub fn play_notification_sound() {
    let sound = "/usr/share/sounds/freedesktop/stereo/bell.oga";
    if crate::host::host_status("paplay", &[sound, "--volume=65536"]) {
        return;
    }
    let _ = crate::host::host_status("pw-play", &[sound]);
}
