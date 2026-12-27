//! Bootstrap do binario tasmafile (doc 01, secao 7): resolve XDG, carrega
//! config e o banco de organizacao, registra o `AssetSource` embutido e
//! abre a janela GPUI. O modo headless `--ls` reutiliza o core sem janela.

mod app_state;
mod bus;
mod config;
mod events;
mod input;
mod main_window;
mod navigation;
mod notifications;
mod operations;
mod theme;
mod ui;
mod version {
    include!(concat!(env!("OUT_DIR"), "/version.rs"));
}
mod workers;

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{
    px, size, App, AppContext, AssetSource, Bounds, SharedString, WindowBounds, WindowOptions,
};
use gpui_platform::application;

#[derive(Default, Clone)]
pub struct EmbeddedAssets {
    map: std::sync::Arc<std::sync::RwLock<HashMap<String, Vec<u8>>>>,
}

impl EmbeddedAssets {
    /// Insere um asset de runtime (miniaturas geradas) servido pelo load().
    pub fn insert_asset(&self, key: String, bytes: Vec<u8>) {
        if let Ok(mut map) = self.map.write() {
            map.insert(key, bytes);
        }
    }
}

impl EmbeddedAssets {
    fn build() -> Self {
        let mut map: HashMap<String, Vec<u8>> = [
            (
                "folder.svg",
                include_bytes!("../assets/folder.svg").as_slice(),
            ),
            (
                "folder-blue.svg",
                include_bytes!("../assets/folder-blue.svg").as_slice(),
            ),
            (
                "folder-teal.svg",
                include_bytes!("../assets/folder-teal.svg").as_slice(),
            ),
            (
                "folder-green.svg",
                include_bytes!("../assets/folder-green.svg").as_slice(),
            ),
            (
                "folder-yellow.svg",
                include_bytes!("../assets/folder-yellow.svg").as_slice(),
            ),
            (
                "folder-orange.svg",
                include_bytes!("../assets/folder-orange.svg").as_slice(),
            ),
            (
                "folder-red.svg",
                include_bytes!("../assets/folder-red.svg").as_slice(),
            ),
            (
                "folder-purple.svg",
                include_bytes!("../assets/folder-purple.svg").as_slice(),
            ),
            (
                "folder-pink.svg",
                include_bytes!("../assets/folder-pink.svg").as_slice(),
            ),
            (
                "folder-gray.svg",
                include_bytes!("../assets/folder-gray.svg").as_slice(),
            ),
            (
                "folder-link-blue.svg",
                include_bytes!("../assets/folder-link-blue.svg").as_slice(),
            ),
            (
                "folder-link-teal.svg",
                include_bytes!("../assets/folder-link-teal.svg").as_slice(),
            ),
            (
                "folder-link-green.svg",
                include_bytes!("../assets/folder-link-green.svg").as_slice(),
            ),
            (
                "folder-link-yellow.svg",
                include_bytes!("../assets/folder-link-yellow.svg").as_slice(),
            ),
            (
                "folder-link-orange.svg",
                include_bytes!("../assets/folder-link-orange.svg").as_slice(),
            ),
            (
                "folder-link-red.svg",
                include_bytes!("../assets/folder-link-red.svg").as_slice(),
            ),
            (
                "folder-link-purple.svg",
                include_bytes!("../assets/folder-link-purple.svg").as_slice(),
            ),
            (
                "folder-link-pink.svg",
                include_bytes!("../assets/folder-link-pink.svg").as_slice(),
            ),
            (
                "folder-link-gray.svg",
                include_bytes!("../assets/folder-link-gray.svg").as_slice(),
            ),
            (
                "folder-locked.svg",
                include_bytes!("../assets/folder-locked.svg").as_slice(),
            ),
            (
                "folder-link.svg",
                include_bytes!("../assets/folder-link.svg").as_slice(),
            ),
            ("link.svg", include_bytes!("../assets/link.svg").as_slice()),
            (
                "link-broken.svg",
                include_bytes!("../assets/link-broken.svg").as_slice(),
            ),
            ("file.svg", include_bytes!("../assets/file.svg").as_slice()),
            (
                "file-text.svg",
                include_bytes!("../assets/file-text.svg").as_slice(),
            ),
            (
                "file-image.svg",
                include_bytes!("../assets/file-image.svg").as_slice(),
            ),
            (
                "file-video.svg",
                include_bytes!("../assets/file-video.svg").as_slice(),
            ),
            (
                "file-audio.svg",
                include_bytes!("../assets/file-audio.svg").as_slice(),
            ),
            (
                "file-pdf.svg",
                include_bytes!("../assets/file-pdf.svg").as_slice(),
            ),
            (
                "file-doc.svg",
                include_bytes!("../assets/file-doc.svg").as_slice(),
            ),
            (
                "file-sheet.svg",
                include_bytes!("../assets/file-sheet.svg").as_slice(),
            ),
            (
                "file-slides.svg",
                include_bytes!("../assets/file-slides.svg").as_slice(),
            ),
            (
                "file-code.svg",
                include_bytes!("../assets/file-code.svg").as_slice(),
            ),
            (
                "file-archive.svg",
                include_bytes!("../assets/file-archive.svg").as_slice(),
            ),
            (
                "file-exec.svg",
                include_bytes!("../assets/file-exec.svg").as_slice(),
            ),
            (
                "file-font.svg",
                include_bytes!("../assets/file-font.svg").as_slice(),
            ),
            (
                "device.svg",
                include_bytes!("../assets/device.svg").as_slice(),
            ),
            ("disk.svg", include_bytes!("../assets/disk.svg").as_slice()),
            (
                "trash.svg",
                include_bytes!("../assets/trash.svg").as_slice(),
            ),
            ("home.svg", include_bytes!("../assets/home.svg").as_slice()),
            ("pin.svg", include_bytes!("../assets/pin.svg").as_slice()),
            ("play.svg", include_bytes!("../assets/play.svg").as_slice()),
            (
                "chevron-left.svg",
                include_bytes!("../assets/chevron-left.svg").as_slice(),
            ),
            (
                "chevron-right.svg",
                include_bytes!("../assets/chevron-right.svg").as_slice(),
            ),
            (
                "chevron-up.svg",
                include_bytes!("../assets/chevron-up.svg").as_slice(),
            ),
            (
                "search.svg",
                include_bytes!("../assets/search.svg").as_slice(),
            ),
            ("menu.svg", include_bytes!("../assets/menu.svg").as_slice()),
            ("plus.svg", include_bytes!("../assets/plus.svg").as_slice()),
            (
                "list-icon.svg",
                include_bytes!("../assets/list-icon.svg").as_slice(),
            ),
            (
                "grid-icon.svg",
                include_bytes!("../assets/grid-icon.svg").as_slice(),
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_vec()))
        .collect();
        for (name, bytes) in [
            (
                "app-icon.png",
                include_bytes!("../assets/png/app-icon.png").as_slice(),
            ),
            (
                "device.png",
                include_bytes!("../assets/png/device.png").as_slice(),
            ),
            (
                "disk.png",
                include_bytes!("../assets/png/disk.png").as_slice(),
            ),
            (
                "file-archive.png",
                include_bytes!("../assets/png/file-archive.png").as_slice(),
            ),
            (
                "file-audio.png",
                include_bytes!("../assets/png/file-audio.png").as_slice(),
            ),
            (
                "file-c.png",
                include_bytes!("../assets/png/file-c.png").as_slice(),
            ),
            (
                "file-code.png",
                include_bytes!("../assets/png/file-code.png").as_slice(),
            ),
            (
                "file-cpp.png",
                include_bytes!("../assets/png/file-cpp.png").as_slice(),
            ),
            (
                "file-css.png",
                include_bytes!("../assets/png/file-css.png").as_slice(),
            ),
            (
                "file-doc.png",
                include_bytes!("../assets/png/file-doc.png").as_slice(),
            ),
            (
                "file-exec.png",
                include_bytes!("../assets/png/file-exec.png").as_slice(),
            ),
            (
                "file-font.png",
                include_bytes!("../assets/png/file-font.png").as_slice(),
            ),
            (
                "file-gif.png",
                include_bytes!("../assets/png/file-gif.png").as_slice(),
            ),
            (
                "file-go.png",
                include_bytes!("../assets/png/file-go.png").as_slice(),
            ),
            (
                "file-html.png",
                include_bytes!("../assets/png/file-html.png").as_slice(),
            ),
            (
                "file-image.png",
                include_bytes!("../assets/png/file-image.png").as_slice(),
            ),
            (
                "file-java.png",
                include_bytes!("../assets/png/file-java.png").as_slice(),
            ),
            (
                "file-jpg.png",
                include_bytes!("../assets/png/file-jpg.png").as_slice(),
            ),
            (
                "file-js.png",
                include_bytes!("../assets/png/file-js.png").as_slice(),
            ),
            (
                "file-json.png",
                include_bytes!("../assets/png/file-json.png").as_slice(),
            ),
            (
                "file-kotlin.png",
                include_bytes!("../assets/png/file-kotlin.png").as_slice(),
            ),
            (
                "file-markdown.png",
                include_bytes!("../assets/png/file-markdown.png").as_slice(),
            ),
            (
                "file-pdf.png",
                include_bytes!("../assets/png/file-pdf.png").as_slice(),
            ),
            (
                "file-python.png",
                include_bytes!("../assets/png/file-python.png").as_slice(),
            ),
            (
                "file-ruby.png",
                include_bytes!("../assets/png/file-ruby.png").as_slice(),
            ),
            (
                "file-rust.png",
                include_bytes!("../assets/png/file-rust.png").as_slice(),
            ),
            (
                "file-sheet.png",
                include_bytes!("../assets/png/file-sheet.png").as_slice(),
            ),
            (
                "file-shell.png",
                include_bytes!("../assets/png/file-shell.png").as_slice(),
            ),
            (
                "file-slides.png",
                include_bytes!("../assets/png/file-slides.png").as_slice(),
            ),
            (
                "file-sql.png",
                include_bytes!("../assets/png/file-sql.png").as_slice(),
            ),
            (
                "file-svg.png",
                include_bytes!("../assets/png/file-svg.png").as_slice(),
            ),
            (
                "file-text.png",
                include_bytes!("../assets/png/file-text.png").as_slice(),
            ),
            (
                "file-toml.png",
                include_bytes!("../assets/png/file-toml.png").as_slice(),
            ),
            (
                "file-ts.png",
                include_bytes!("../assets/png/file-ts.png").as_slice(),
            ),
            (
                "file-video.png",
                include_bytes!("../assets/png/file-video.png").as_slice(),
            ),
            (
                "file-xml.png",
                include_bytes!("../assets/png/file-xml.png").as_slice(),
            ),
            (
                "file-yaml.png",
                include_bytes!("../assets/png/file-yaml.png").as_slice(),
            ),
            (
                "file.png",
                include_bytes!("../assets/png/file.png").as_slice(),
            ),
            (
                "folder-blue.png",
                include_bytes!("../assets/png/folder-blue.png").as_slice(),
            ),
            (
                "folder-desktop.png",
                include_bytes!("../assets/png/folder-desktop.png").as_slice(),
            ),
            (
                "folder-documentos.png",
                include_bytes!("../assets/png/folder-documentos.png").as_slice(),
            ),
            (
                "folder-downloads.png",
                include_bytes!("../assets/png/folder-downloads.png").as_slice(),
            ),
            (
                "folder-gray.png",
                include_bytes!("../assets/png/folder-gray.png").as_slice(),
            ),
            (
                "folder-green.png",
                include_bytes!("../assets/png/folder-green.png").as_slice(),
            ),
            (
                "folder-imagens.png",
                include_bytes!("../assets/png/folder-imagens.png").as_slice(),
            ),
            (
                "folder-link-blue.png",
                include_bytes!("../assets/png/folder-link-blue.png").as_slice(),
            ),
            (
                "folder-link-gray.png",
                include_bytes!("../assets/png/folder-link-gray.png").as_slice(),
            ),
            (
                "folder-link-green.png",
                include_bytes!("../assets/png/folder-link-green.png").as_slice(),
            ),
            (
                "folder-link-orange.png",
                include_bytes!("../assets/png/folder-link-orange.png").as_slice(),
            ),
            (
                "folder-link-pink.png",
                include_bytes!("../assets/png/folder-link-pink.png").as_slice(),
            ),
            (
                "folder-link-purple.png",
                include_bytes!("../assets/png/folder-link-purple.png").as_slice(),
            ),
            (
                "folder-link-red.png",
                include_bytes!("../assets/png/folder-link-red.png").as_slice(),
            ),
            (
                "folder-link-teal.png",
                include_bytes!("../assets/png/folder-link-teal.png").as_slice(),
            ),
            (
                "folder-link-yellow.png",
                include_bytes!("../assets/png/folder-link-yellow.png").as_slice(),
            ),
            (
                "folder-link.png",
                include_bytes!("../assets/png/folder-link.png").as_slice(),
            ),
            (
                "folder-locked.png",
                include_bytes!("../assets/png/folder-locked.png").as_slice(),
            ),
            (
                "folder-musicas.png",
                include_bytes!("../assets/png/folder-musicas.png").as_slice(),
            ),
            (
                "folder-orange.png",
                include_bytes!("../assets/png/folder-orange.png").as_slice(),
            ),
            (
                "folder-pink.png",
                include_bytes!("../assets/png/folder-pink.png").as_slice(),
            ),
            (
                "folder-purple.png",
                include_bytes!("../assets/png/folder-purple.png").as_slice(),
            ),
            (
                "folder-red.png",
                include_bytes!("../assets/png/folder-red.png").as_slice(),
            ),
            (
                "folder-teal.png",
                include_bytes!("../assets/png/folder-teal.png").as_slice(),
            ),
            (
                "folder-videos.png",
                include_bytes!("../assets/png/folder-videos.png").as_slice(),
            ),
            (
                "folder-yellow.png",
                include_bytes!("../assets/png/folder-yellow.png").as_slice(),
            ),
            (
                "folder.png",
                include_bytes!("../assets/png/folder.png").as_slice(),
            ),
            (
                "home.png",
                include_bytes!("../assets/png/home.png").as_slice(),
            ),
            (
                "link-broken.png",
                include_bytes!("../assets/png/link-broken.png").as_slice(),
            ),
            (
                "link.png",
                include_bytes!("../assets/png/link.png").as_slice(),
            ),
            (
                "package.png",
                include_bytes!("../assets/png/package.png").as_slice(),
            ),
            (
                "pendrive.png",
                include_bytes!("../assets/png/pendrive.png").as_slice(),
            ),
            (
                "pin.png",
                include_bytes!("../assets/png/pin.png").as_slice(),
            ),
            (
                "trash.png",
                include_bytes!("../assets/png/trash.png").as_slice(),
            ),
        ] {
            map.insert(name.to_string(), bytes.to_vec());
        }
        Self {
            map: std::sync::Arc::new(std::sync::RwLock::new(map)),
        }
    }
}

impl AssetSource for EmbeddedAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(self
            .map
            .read()
            .ok()
            .and_then(|m| m.get(path).cloned())
            .map(Cow::Owned))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(self
            .map
            .read()
            .map(|m| {
                m.keys()
                    .filter(|k| k.starts_with(path))
                    .map(|k| SharedString::from(k.as_str()))
                    .collect()
            })
            .unwrap_or_default())
    }
}

fn run_ls(path: &std::path::Path) {
    match tasma_core::scan_dir_sync(path) {
        Ok(mut entries) => {
            entries.iter_mut().for_each(|e| e.load_metadata());
            use std::io::Write;
            let stdout = std::io::stdout();
            let mut out = stdout.lock();
            for e in &entries {
                let size = e.metadata.map(|m| m.len).unwrap_or(0);
                let _ = writeln!(out, "{}\t{}\t{}", e.kind.label(), size, e.display_name());
            }
        }
        Err(e) => {
            eprintln!("tasmafile: {e}");
            std::process::exit(1);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--ls") {
        let idx = args.iter().position(|a| a == "--ls").unwrap();
        let path = args.get(idx + 1).map(PathBuf::from).unwrap_or_else(|| {
            tasma_platform::xdg::home_dir().unwrap_or_else(|| PathBuf::from("."))
        });
        run_ls(&path);
        return;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("tasmafile - gerenciador de arquivos para Linux (Rust + GPUI)");
        println!("uso: tasmafile [--ls [PASTA]]");
        println!("  --ls [PASTA]   lista PASTA em modo headless (reusa o core)");
        return;
    }

    // diretorio posicional opcional (desktop %U / FileManager1 ShowFolders)
    let initial_dir: Option<PathBuf> = args
        .iter()
        .skip(1)
        .find(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .filter(|p| p.is_dir());

    let assets = EmbeddedAssets::build();
    let assets_handle = assets.clone();
    application().with_assets(assets).run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1100.0), px(720.0)), cx);
        let titlebar = gpui::TitlebarOptions {
            title: Some("tasmafile".into()),
            ..Default::default()
        };
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(titlebar),
                ..Default::default()
            },
            move |window, cx| {
                let view = cx.new(move |cx| {
                    main_window::MainWindow::new_with_initial(
                        cx,
                        initial_dir.clone(),
                        assets_handle.clone(),
                    )
                });
                window.focus(&view.read(cx).focus_handle.clone(), cx);
                view
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

#[cfg(test)]
mod version_sync_tests {
    /// A versao exibida no cartao "Sobre" vem do Cargo.toml; o metadado
    /// do Flatpak (appdata) precisa declarar exatamente a mesma versao.
    #[test]
    fn appdata_version_matches_cargo_version() {
        let xml = include_str!("../../../flatpak/io.github.JohnBrenoF.tasmafile.appdata.xml");
        let want = format!("version=\"{}\"", crate::version::APP_VERSION);
        assert!(xml.contains(&want), "appdata sem release {want}");
    }
}
