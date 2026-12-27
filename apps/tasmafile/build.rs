use std::path::PathBuf;

fn main() {
    let out_dir = std::env::var_os("OUT_DIR").expect("OUT_DIR ausente");
    let version = std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION ausente");
    let dest = PathBuf::from(out_dir).join("version.rs");
    std::fs::write(
        &dest,
        format!("pub(crate) const APP_VERSION: &str = \"{version}\";\n"),
    )
    .expect("nao foi possivel escrever version.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
}
