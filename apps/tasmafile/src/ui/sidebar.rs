use std::path::{Path, PathBuf};

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, Context, InteractiveElement, MouseButton, MouseDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window,
};

use crate::app_state::OpDone;
use crate::main_window::*;
use crate::theme::*;
use crate::ui::file_list::FileDrag;
use tasma_core::entry::FolderColorId;
use tasma_core::view::format_size;

impl MainWindow {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sidebar_item(
        &mut self,
        id: SharedString,
        label: String,
        icon: String,
        active: bool,
        broken: bool,
        target: Option<Loc>,
        path_for_menu: Option<PathBuf>,
        drop_dest: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let mut d = div()
            .id(id)
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .text_sm()
            .when(active, |s| s.bg(bg_selected()))
            .when(!active, |s| s.hover(|s| s.bg(bg_hover())))
            .when(broken, |s| s.text_color(text_disabled()).opacity(0.55))
            .when(!broken, |s| s.text_color(text_primary()))
            .cursor_pointer();
        if let Some(dest) = &drop_dest {
            let dest_a = dest.clone();
            d = d.on_drop(cx.listener(move |this, drag: &FileDrag, _w, cx| {
                let dest = dest_a.clone();
                this.drop_paths_into(drag.paths.clone(), dest, TransferMode::Auto, cx);
            }));
            let dest_b = dest.clone();
            d = d.on_drop(
                cx.listener(move |this, paths: &gpui::ExternalPaths, _w, cx| {
                    let dest = dest_b.clone();
                    this.drop_paths_into(paths.paths().to_vec(), dest, TransferMode::Copy, cx);
                }),
            );
        }
        d = d.child(Self::icon_img(&icon, 16.0));
        d = d.child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(SharedString::from(label)),
        );
        if broken {
            d = d.child(
                div()
                    .text_xs()
                    .text_color(text_disabled())
                    .child("indisponivel"),
            );
        }
        let target_loc = target.clone();
        d = d.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, _, cx| {
                if let Some(loc) = &target_loc {
                    match loc {
                        Loc::Dir(p) if this.mounts.iter().any(|m| &m.target == p && !m.mounted) => {
                            let device = this
                                .mounts
                                .iter()
                                .find(|m| &m.target == p && !m.mounted)
                                .map(|m| m.device.clone())
                                .unwrap_or_default();
                            this.start_op("montar pendrive", move |_token, _progress| {
                                tasma_platform::udisks::mount_device(&device).map(|mp| OpDone {
                                    message: format!("montado em {mp}"),
                                    errors: Vec::new(),
                                    refresh: true,
                                    remaps: Vec::new(),
                                    copy_remaps: Vec::new(),
                                    focus_path: None,
                                    navigate_to: Some(PathBuf::from(mp)),
                                })
                            });
                        }
                        Loc::Dir(p) if !p.exists() => {
                            // broken pin: nearest existing ancestor (doc 04 3.1)
                            let mut probe = p.clone();
                            let mut found = None;
                            while probe.pop() {
                                if probe.is_dir() {
                                    found = Some(probe.clone());
                                    break;
                                }
                            }
                            this.status_msg = format!("caminho fixado nao existe: {}", p.display());
                            if let Some(anc) = found {
                                this.navigate_to(Loc::Dir(anc), true, true);
                            }
                        }
                        _ => this.navigate_to(loc.clone(), true, true),
                    }
                    cx.notify();
                }
            }),
        );
        if let Some(menu_path) = path_for_menu {
            d = d.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    this.open_context_menu(
                        ev.position,
                        Some(menu_path.clone()),
                        CtxSource::Sidebar,
                        cx,
                    );
                }),
            );
        }
        d
    }

    pub(crate) fn render_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let _ = window;
        let mut col = div()
            .id("sidebar")
            .w(px(232.0))
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .py_2()
            .bg(bg_sidebar())
            .border_r_1()
            .border_color(border_subtle())
            .overflow_y_scroll();

        let section = |label: &'static str| {
            div()
                .px_2()
                .pt_2()
                .pb_1()
                .text_xs()
                .text_color(text_secondary())
                .child(label)
        };

        col = col.child(section("LOCAIS"));
        for (label, path) in self.places.clone() {
            let active = self.loc == Loc::Dir(path.clone());
            let icon = if label == "Home" {
                "home.png".to_string()
            } else if self.org.color_for(&path, None).is_some() {
                Self::folder_png(self.org.color_for(&path, None))
            } else if let Some(special) = Self::special_folder_png(&label) {
                special.to_string()
            } else {
                Self::folder_png(self.org.color_for(&path, None))
            };
            let drop_dest = Some(path.clone());
            col = col.child(self.sidebar_item(
                SharedString::from(format!("place-{label}")),
                label,
                icon,
                active,
                false,
                Some(Loc::Dir(path.clone())),
                Some(path),
                drop_dest,
                cx,
            ));
        }
        // trash
        let trash_loc = Loc::Trash;
        let trash_active = matches!(self.loc, Loc::Trash);
        col = col.child(self.sidebar_item(
            SharedString::from("place-trash"),
            "Lixeira".to_string(),
            "trash.png".to_string(),
            trash_active,
            false,
            Some(trash_loc),
            None,
            None,
            cx,
        ));

        col = col.child(section("FIXADOS"));
        if self.org.data.pins.is_empty() {
            col = col.child(
                div()
                    .px_2()
                    .text_xs()
                    .text_color(text_disabled())
                    .child("nenhum item fixado"),
            );
        }
        for pin in self.org.data.pins.clone() {
            let path = tasma_core::entry::key_to_path(&pin.path);
            let broken = !self.pin_valid.contains(&path);
            let active = self.loc == Loc::Dir(path.clone());
            let icon = Self::folder_png(self.org.color_for(&path, None));
            let drop_dest = Some(path.clone());
            col = col.child(self.sidebar_item(
                SharedString::from(format!("pin-{}", pin.path)),
                pin.label.clone(),
                icon,
                active,
                broken,
                Some(Loc::Dir(path.clone())),
                Some(path),
                drop_dest,
                cx,
            ));
        }

        col = col.child(section("DISCOS"));
        for m in self.mounts.clone() {
            let active = matches!(&self.loc, Loc::Dir(p) if p.starts_with(&m.target));
            let label = if !m.label.is_empty() {
                m.label.clone()
            } else if m.target == Path::new("/") {
                "Sistema (/)".to_string()
            } else {
                m.target
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| m.target.to_string_lossy().into_owned())
            };
            let free = if m.mounted {
                tasma_platform::mounts::free_space_at(&m.target).map(format_size)
            } else {
                None
            };
            let label = match free {
                Some(f) => format!("{label} \u{00b7} {f} livres"),
                None => label,
            };
            let icon = match self.org.color_for(&m.target, None) {
                Some(c) => format!("folder-{}.png", c.as_str()),
                None if m.removable => "pendrive.png".to_string(),
                None => "disk.png".to_string(),
            };
            let drop_dest = if m.mounted {
                Some(m.target.clone())
            } else {
                None
            };
            col = col.child(self.sidebar_item(
                SharedString::from(format!("mount-{}", m.target.display())),
                label,
                icon,
                active,
                false,
                Some(Loc::Dir(m.target.clone())),
                Some(m.target.clone()),
                drop_dest,
                cx,
            ));
        }

        col = col.child(section("CORES"));
        let active_color = match &self.loc {
            Loc::Color(c) => Some(*c),
            _ => None,
        };
        let mut dots = div()
            .id("color-dots")
            .flex()
            .flex_row()
            .gap_1()
            .px_2()
            .py_1();
        let entity_base = cx.entity();
        for c in FolderColorId::ALL {
            let entity = entity_base.clone();
            let is_active = active_color == Some(c);
            dots = dots.child(
                div()
                    .id(SharedString::from(format!("color-dot-{}", c.as_str())))
                    .w(px(18.0))
                    .h(px(18.0))
                    .rounded_full()
                    .bg(crate::theme::hex_hsla(c.hex()))
                    .border_1()
                    .border_color(if is_active { accent() } else { border_subtle() })
                    .when(is_active, |s| s.border_2())
                    .cursor_pointer()
                    .on_hover(move |hovered, _window, cx| {
                        entity.update(cx, |this, cx| {
                            if *hovered {
                                this.hovered_color = Some(c);
                                this.hover_token += 1;
                                let token = this.hover_token;
                                this.hover_task = Some(cx.spawn(async move |this, cx| {
                                    cx.background_executor()
                                        .timer(std::time::Duration::from_millis(800))
                                        .await;
                                    this.update(cx, |this, cx| {
                                        if this.hover_token == token
                                            && this.hovered_color == Some(c)
                                        {
                                            this.preview_color = Some(c);
                                            cx.notify();
                                        }
                                    })
                                    .ok();
                                }));
                            } else if this.hovered_color == Some(c) {
                                this.hovered_color = None;
                                this.preview_color = None;
                                this.hover_token += 1;
                                this.hover_task = None;
                                cx.notify();
                            }
                        });
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _, cx| {
                            if matches!(this.loc, Loc::Color(cur) if cur == c) {
                                let home = tasma_platform::xdg::home_dir()
                                    .unwrap_or_else(|| PathBuf::from("/"));
                                this.navigate_to(Loc::Dir(home), true, true);
                            } else {
                                this.navigate_to(Loc::Color(c), true, true);
                            }
                            cx.notify();
                        }),
                    ),
            );
        }
        col = col.child(dots);

        if let Some(c) = self.preview_color {
            let folders = self.folders_of_color(c);
            let total = folders.len();
            let mut preview = div()
                .id("color-preview")
                .mx_2()
                .mb_2()
                .p_2()
                .flex()
                .flex_col()
                .gap_1()
                .rounded_md()
                .bg(bg_panel())
                .border_1()
                .border_color(border_subtle());
            preview =
                preview.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .w(px(10.0))
                                .h(px(10.0))
                                .rounded_full()
                                .bg(crate::theme::hex_hsla(c.hex())),
                        )
                        .child(div().text_sm().text_color(text_primary()).child(
                            SharedString::from(format!(
                                "{}: {} {}",
                                c.label_pt(),
                                total,
                                if total == 1 { "pasta" } else { "pastas" }
                            )),
                        )),
                );
            if total == 0 {
                preview = preview.child(
                    div()
                        .text_xs()
                        .text_color(text_secondary())
                        .child("Nenhuma pasta com esta cor"),
                );
            }
            for folder in folders.iter().take(6) {
                let name = folder
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| folder.to_string_lossy().into_owned());
                let parent = folder
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                preview = preview.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(Self::icon_img(&Self::folder_png(Some(c)), 16.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_sm()
                                .child(SharedString::from(name)),
                        )
                        .child(
                            div()
                                .max_w(px(110.0))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_xs()
                                .text_color(text_disabled())
                                .child(SharedString::from(parent)),
                        ),
                );
            }
            if total > 6 {
                preview = preview.child(
                    div()
                        .text_xs()
                        .text_color(text_disabled())
                        .child(format!("+{} mais", total - 6)),
                );
            }
            col = col.child(preview);
        }

        if !self.flatpak_apps.is_empty() {
            col = col.child(section("FLATPAK"));
            let current = self.current_dir();
            for app in self.flatpak_apps.clone() {
                let app_id = app.id.clone();
                let is_active = current
                    .as_ref()
                    .map(|cur| {
                        tasma_platform::flatpak::app_files_candidates(&app_id)
                            .iter()
                            .any(|p| p == cur)
                    })
                    .unwrap_or(false);
                col = col.child(
                    div()
                        .id(SharedString::from(format!("flatpak-{}", app.id)))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .text_sm()
                        .text_color(text_primary())
                        .when(is_active, |s| s.bg(bg_selected()))
                        .when(!is_active, |s| s.hover(|s| s.bg(bg_hover())))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _ev, _, cx| {
                                if let Some(dir) =
                                    tasma_platform::flatpak::existing_files_dir(&app_id)
                                {
                                    this.navigate_to(Loc::Dir(dir), true, true);
                                } else {
                                    let launch_id = app_id.clone();
                                    this.start_op(
                                        "abrir aplicativo flatpak",
                                        move |_token, _progress| {
                                            tasma_platform::flatpak::launch_app(&launch_id).map(
                                                |_| OpDone {
                                                    message: format!("abrindo {launch_id}"),
                                                    errors: Vec::new(),
                                                    refresh: false,
                                                    remaps: Vec::new(),
                                                    copy_remaps: Vec::new(),
                                                    focus_path: None,
                                                    navigate_to: None,
                                                },
                                            )
                                        },
                                    );
                                }
                                cx.notify();
                            }),
                        )
                        .child(Self::icon_img("package.png", 16.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(SharedString::from(app.name.clone())),
                        ),
                );
            }
        }
        col
    }
}
