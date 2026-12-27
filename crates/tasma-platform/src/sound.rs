pub fn play_notification_sound() {
    let sound = "/usr/share/sounds/freedesktop/stereo/bell.oga";
    if crate::host::host_status("paplay", &[sound, "--volume=65536"]) {
        return;
    }
    let _ = crate::host::host_status("pw-play", &[sound]);
}
