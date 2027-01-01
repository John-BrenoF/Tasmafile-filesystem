use gpui::prelude::FluentBuilder;
use gpui::MouseMoveEvent;
use gpui::{
    anchored, deferred, div, px, svg, Anchor, Context, InteractiveElement, IntoElement,
    MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
};

use crate::main_window::*;
use crate::theme::*;
use tasma_core::entry::FolderColorId;

impl MainWindow {
    pub(crate) fn menu_item(
        &mut self,
        label: impl Into<String>,
        shortcut: Option<&'static str>,
        enabled: bool,
        danger_item: bool,
        cx: &mut Context<Self>,
        action: fn(&mut Self, &mut Context<Self>),
    ) -> gpui::Stateful<gpui::Div> {
        let label: String = label.into();
        let mut item = div()
            .id(SharedString::from(format!("menu-{label}-{enabled}")))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .rounded_md()
            .text_sm()
            .when(danger_item && enabled, |s| s.text_color(danger()))
            .when(!danger_item && enabled, |s| s.text_color(text_primary()))
            .when(!enabled, |s| s.text_color(text_disabled()))
            .when(enabled, |s| {
                s.hover(|s| s.bg(bg_selected())).cursor_pointer()
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _, cx| {
                    if enabled {
                        let before = this.context_menu.clone();
                        action(this, cx);
                        if this.context_menu == before {
                            this.context_menu = None;
                        }
                    }
                }),
            );
        item = item.child(div().flex_1().child(SharedString::from(label)));
        if let Some(shortcut) = shortcut {
            item = item.child(div().text_xs().text_color(text_disabled()).child(shortcut));
        }
        item
    }

    pub(crate) fn menu_separator() -> gpui::Div {
        div().h(px(1.0)).mx_2().my_1().bg(border_subtle())
    }

    pub(crate) fn submenu_row(
        &mut self,
        label: &'static str,
        open: bool,
        cx: &mut Context<Self>,
        sub: Submenu,
    ) -> gpui::Stateful<gpui::Div> {
        let entity = cx.entity();
        div()
            .id(SharedString::from(format!("submenu-row-{label}")))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .rounded_md()
            .text_sm()
            .text_color(text_primary())
            .when(open, |s| s.bg(bg_selected()))
            .when(!open, |s| s.hover(|s| s.bg(bg_hover())))
            .cursor_pointer()
            .on_hover(move |hovered, _window, cx| {
                if *hovered {
                    entity.update(cx, |this, cx| {
                        if let Some(m) = &mut this.context_menu {
                            m.submenu = Some(sub);
                        }
                        cx.notify();
                    });
                }
            })
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _w, _cx| {
                if let Some(m) = &mut this.context_menu {
                    m.submenu_pos = Some(ev.position);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _, cx| {
                    cx.stop_propagation();
                    if let Some(m) = &mut this.context_menu {
                        m.submenu = if m.submenu == Some(sub) {
                            None
                        } else {
                            Some(sub)
                        };
                    }
                    cx.notify();
                }),
            )
            .child(div().flex_1().child(label))
            .child(
                svg()
                    .path("chevron-right.svg")
                    .size(px(12.0))
                    .text_color(text_secondary()),
            )
    }

    pub(crate) fn color_swatch_row(
        &mut self,
        color: Option<FolderColorId>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let (label, icon) = match color {
            None => ("Sem cor (automatico)".to_string(), "folder.png".to_string()),
            Some(c) => (
                c.label_pt().to_string(),
                format!("folder-{}.png", c.as_str()),
            ),
        };
        div()
            .id(SharedString::from(format!(
                "color-swatch-{}",
                color.map(|c| c.as_str()).unwrap_or("none")
            )))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .text_sm()
            .hover(|s| s.bg(bg_selected()))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _, cx| {
                    let target = match this.context_menu.as_ref().and_then(|m| m.target.clone()) {
                        Some(t) => Some(t),
                        None => this.selection.focus.clone(),
                    };
                    if let Some(t) = target {
                        this.set_folder_color(t, color, cx);
                    }
                    this.context_menu = None;
                    cx.notify();
                }),
            )
            .child(Self::icon_img(&icon, 18.0))
            .child(SharedString::from(label))
    }

    pub(crate) fn render_context_menu(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let menu = self.context_menu.clone()?;
        let in_trash = matches!(self.loc, Loc::Trash);
        let target_entry = menu
            .target
            .as_ref()
            .and_then(|p| self.index.get(p).map(|&ix| self.entries[ix].clone()));
        let target_is_dir = target_entry
            .as_ref()
            .map(|e| e.is_dir() || (e.is_symlink && e.symlink_target_is_dir == Some(true)))
            .unwrap_or(false);
        let target_is_archive = target_entry
            .as_ref()
            .map(|e| tasma_core::mime::is_archive_name(&e.name.to_string_lossy()))
            .unwrap_or(false);
        let sel_count = self.selection.len();

        let mut panel = div()
            .id("context-panel")
            .w(px(280.0))
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_lg()
            .bg(bg_panel())
            .border_1()
            .border_color(border_subtle())
            .shadow_lg()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _, cx| {
                    cx.stop_propagation();
                }),
            );

        fn add_item(
            panel: gpui::Stateful<gpui::Div>,
            item: impl IntoElement,
        ) -> gpui::Stateful<gpui::Div> {
            panel.child(item)
        }

        if menu.source == CtxSource::Sidebar {
            let target = menu.target.clone()?;
            let pinned = self.org.is_pinned(&target);
            panel = add_item(
                panel,
                self.menu_item("Abrir", None, true, false, cx, |this, cx| {
                    let t = this.context_menu.as_ref().and_then(|m| m.target.clone());
                    if let Some(t) = t {
                        this.navigate_to(Loc::Dir(t), true, true);
                    }
                    cx.notify();
                }),
            );
            if target.is_dir() {
                panel = add_item(
                    panel,
                    self.submenu_row(
                        "Cor da pasta",
                        menu.submenu == Some(Submenu::Color),
                        cx,
                        Submenu::Color,
                    ),
                );
            }
            panel = add_item(
                panel,
                self.menu_item(
                    if pinned {
                        "Desafixar"
                    } else {
                        "Fixar na barra lateral"
                    },
                    None,
                    true,
                    false,
                    cx,
                    |this, cx| {
                        let t = this.context_menu.as_ref().and_then(|m| m.target.clone());
                        if let Some(t) = t {
                            if this.org.is_pinned(&t) {
                                this.org.unpin(&t);
                            } else {
                                this.org.pin(&t, None);
                            }
                            this.pin_valid = this
                                .org
                                .pin_paths()
                                .into_iter()
                                .filter(|p| p.exists())
                                .collect();
                            this.persist_org();
                        }
                        cx.notify();
                    },
                ),
            );
            if target_entry.is_some() {
                panel = add_item(
                    panel,
                    self.menu_item("Propriedades", None, true, false, cx, |this, cx| {
                        let t = this.context_menu.as_ref().and_then(|m| m.target.clone());
                        if let Some(t) = t {
                            if let Some(&ix) = this.index.get(&t) {
                                let e2 = this.entries[ix].clone();
                                this.open_properties(e2, cx);
                            }
                        }
                    }),
                );
            }
            let _ = target_is_dir;
        } else if in_trash {
            panel = add_item(
                panel,
                self.menu_item("Restaurar", None, sel_count > 0, false, cx, |this, cx| {
                    this.restore_selection(cx);
                }),
            );
            panel = add_item(
                panel,
                self.menu_item(
                    "Excluir permanentemente...",
                    None,
                    sel_count > 0,
                    true,
                    cx,
                    |this, cx| {
                        this.trash_selection(cx);
                    },
                ),
            );
            panel = add_item(panel, Self::menu_separator());
            panel = add_item(
                panel,
                self.menu_item("Esvaziar lixeira", None, true, true, cx, |this, cx| {
                    this.dialog = Some(Dialog::ConfirmEmptyTrash);
                    cx.notify();
                }),
            );
        } else if menu.target.is_some() {
            let single = sel_count == 1;
            panel = add_item(
                panel,
                self.menu_item("Abrir", Some("Enter"), true, false, cx, |this, cx| {
                    if let Some(f) = this.selection.focus.clone() {
                        this.activate(f, cx);
                    }
                }),
            );
            panel = add_item(panel, Self::menu_separator());
            panel = add_item(
                panel,
                self.menu_item("Copiar", Some("Ctrl+C"), true, false, cx, |this, cx| {
                    this.copy_selection(false);
                    cx.notify();
                }),
            );
            panel = add_item(
                panel,
                self.menu_item("Cortar", Some("Ctrl+X"), true, false, cx, |this, cx| {
                    this.copy_selection(true);
                    cx.notify();
                }),
            );
            panel = add_item(
                panel,
                self.menu_item("Duplicar", None, true, false, cx, |this, cx| {
                    this.duplicate_selection(cx);
                }),
            );
            panel = add_item(
                panel,
                self.menu_item(
                    "Copiar caminho",
                    Some("Ctrl+Shift+C"),
                    true,
                    false,
                    cx,
                    |this, cx| {
                        this.copy_paths_to_clipboard(cx);
                    },
                ),
            );
            if single {
                panel = add_item(
                    panel,
                    self.menu_item("Renomear", Some("F2"), true, false, cx, |this, cx| {
                        this.open_editor(EditorKind::Rename, cx);
                    }),
                );
            }
            panel = add_item(panel, Self::menu_separator());
            panel = add_item(
                panel,
                self.menu_item(
                    "Mover para a lixeira",
                    Some("Del"),
                    true,
                    false,
                    cx,
                    |this, cx| {
                        this.trash_selection(cx);
                    },
                ),
            );
            panel = add_item(
                panel,
                self.menu_item(
                    "Excluir permanentemente...",
                    Some("Shift+Del"),
                    true,
                    true,
                    cx,
                    |this, cx| {
                        let items = this.selected_paths();
                        if !items.is_empty() {
                            this.dialog = Some(Dialog::ConfirmPermanent { items });
                            cx.notify();
                        }
                    },
                ),
            );
            panel = add_item(panel, Self::menu_separator());
            if target_is_archive {
                panel = add_item(
                    panel,
                    self.menu_item(
                        "Extrair aqui (nova pasta)",
                        None,
                        true,
                        false,
                        cx,
                        |this, cx| {
                            if let Some(f) = this.selection.focus.clone() {
                                this.extract_here(f, cx);
                            }
                        },
                    ),
                );
            }
            if target_is_dir {
                panel = add_item(
                    panel,
                    self.submenu_row(
                        "Cor da pasta",
                        menu.submenu == Some(Submenu::Color),
                        cx,
                        Submenu::Color,
                    ),
                );
                panel = add_item(
                    panel,
                    self.menu_item(
                        "Fixar na barra lateral",
                        None,
                        true,
                        false,
                        cx,
                        |this, cx| {
                            if let Some(f) = this.selection.focus.clone() {
                                if this.org.is_pinned(&f) {
                                    this.status_msg = "ja esta fixada".to_string();
                                } else {
                                    let devino = this.index.get(&f).and_then(|&ix| {
                                        this.entries[ix].metadata.map(|m| (m.dev, m.ino))
                                    });
                                    this.org.pin(&f, devino);
                                    this.pin_valid = this
                                        .org
                                        .pin_paths()
                                        .into_iter()
                                        .filter(|p| p.exists())
                                        .collect();
                                    this.persist_org();
                                    this.status_msg = "fixada na barra lateral".to_string();
                                }
                            }
                            cx.notify();
                        },
                    ),
                );
            }
            panel = add_item(
                panel,
                self.submenu_row(
                    "Marcar com tag",
                    menu.submenu == Some(Submenu::Tags),
                    cx,
                    Submenu::Tags,
                ),
            );
            panel = add_item(
                panel,
                self.submenu_row(
                    "Compactar",
                    menu.submenu == Some(Submenu::Compress),
                    cx,
                    Submenu::Compress,
                ),
            );
            panel = add_item(
                panel,
                self.menu_item(
                    "Propriedades",
                    Some("Ctrl+D"),
                    true,
                    false,
                    cx,
                    |this, cx| {
                        if let Some(f) = this.selection.focus.clone() {
                            if let Some(&ix) = this.index.get(&f) {
                                let e = this.entries[ix].clone();
                                this.open_properties(e, cx);
                            }
                        }
                    },
                ),
            );
        } else {
            // empty area
            panel = add_item(
                panel,
                self.menu_item(
                    "Nova pasta",
                    Some("Ctrl+Shift+N"),
                    true,
                    false,
                    cx,
                    |this, cx| {
                        this.open_editor(EditorKind::NewFolder, cx);
                    },
                ),
            );
            panel = add_item(
                panel,
                self.submenu_row(
                    "Novo arquivo",
                    menu.submenu == Some(Submenu::NewFile),
                    cx,
                    Submenu::NewFile,
                ),
            );
            let can_paste = self.clipboard.is_some();
            panel = add_item(
                panel,
                self.menu_item("Colar", Some("Ctrl+V"), can_paste, false, cx, |this, cx| {
                    this.paste(cx);
                }),
            );
            panel = add_item(
                panel,
                self.menu_item(
                    "Selecionar tudo",
                    Some("Ctrl+A"),
                    true,
                    false,
                    cx,
                    |this, cx| {
                        let v = this.visible_paths();
                        this.selection.select_all_visible(&v);
                        cx.notify();
                    },
                ),
            );
            panel = add_item(
                panel,
                self.menu_item(
                    if self.show_hidden {
                        "Ocultar arquivos ocultos"
                    } else {
                        "Mostrar arquivos ocultos"
                    },
                    None,
                    true,
                    false,
                    cx,
                    |this, cx| {
                        this.show_hidden = !this.show_hidden;
                        this.rebuild_view();
                        cx.notify();
                    },
                ),
            );
        }

        // submenu panels, rendered beside the main panel
        let mut wrap = div()
            .id("context-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_move(cx.listener(|_this, _ev, _, cx| {
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _, cx| {
                    cx.stop_propagation();
                    this.context_menu = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _ev, _, cx| {
                    cx.stop_propagation();
                    this.context_menu = None;
                    cx.notify();
                }),
            )
            .child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .position(menu.pos)
                        .snap_to_window_with_margin(px(8.))
                        .child(panel),
                )
                .priority(2),
            );

        if let Some(sub) = menu.submenu {
            let x = menu.pos.x + px(284.0);
            let mut sub_panel = div()
                .id("submenu-panel")
                .w(px(220.0))
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_lg()
                .bg(bg_panel())
                .border_1()
                .border_color(border_subtle())
                .shadow_lg()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_this, _ev, _, cx| {
                        cx.stop_propagation();
                    }),
                );
            match sub {
                Submenu::Color => {
                    sub_panel = sub_panel.child(self.color_swatch_row(None, cx));
                    for c in FolderColorId::ALL {
                        sub_panel = sub_panel.child(self.color_swatch_row(Some(c), cx));
                    }
                }
                Submenu::Tags => {
                    for tag in self.org.data.tags.clone() {
                        let checked = self
                            .selection
                            .selected
                            .iter()
                            .any(|p| self.org.tags_for(p).contains(&tag.id));
                        let label = if checked {
                            format!("✓ {}", tag.name)
                        } else {
                            format!("  {}", tag.name)
                        };
                        let tag_id = tag.id;
                        sub_panel = sub_panel.child(
                            div()
                                .id(SharedString::from(format!("tag-toggle-{tag_id}")))
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .text_sm()
                                .hover(|s| s.bg(bg_selected()))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _ev, _, cx| {
                                        let paths = this.selected_paths();
                                        for p in &paths {
                                            this.org.toggle_tag(p, tag_id);
                                            if let Some(&ix) = this.index.get(p) {
                                                this.entries[ix].tags = this.org.tags_for(p);
                                            }
                                        }
                                        this.persist_org();
                                        this.context_menu = None;
                                        cx.notify();
                                    }),
                                )
                                .child(SharedString::from(label)),
                        );
                    }
                    sub_panel = sub_panel.child(
                        div()
                            .id("tag-new")
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .text_sm()
                            .text_color(text_secondary())
                            .hover(|s| s.bg(bg_selected()))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _ev, _, cx| {
                                    this.context_menu = None;
                                    this.open_editor(EditorKind::NewTag, cx);
                                }),
                            )
                            .child("Nova tag..."),
                    );
                }
                Submenu::NewFile => {
                    sub_panel = sub_panel.child(self.menu_item(
                        "Arquivo vazio",
                        None,
                        true,
                        false,
                        cx,
                        |this, cx| {
                            this.open_editor(EditorKind::NewFile, cx);
                        },
                    ));
                    for tpl in tasma_platform::xdg::template_files() {
                        sub_panel = sub_panel.child(
                            div()
                                .px_3()
                                .py_1()
                                .text_xs()
                                .text_color(text_disabled())
                                .child(format!(
                                    "template: {}",
                                    tpl.file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_default()
                                )),
                        );
                    }
                }
                Submenu::Compress => {
                    for (format, label) in [
                        (tasma_core::archive::ArchiveFormat::Zip, "ZIP (.zip)"),
                        (tasma_core::archive::ArchiveFormat::SevenZ, "7z (.7z)"),
                        (tasma_core::archive::ArchiveFormat::Tar, "TAR (.tar)"),
                        (
                            tasma_core::archive::ArchiveFormat::TarGz,
                            "TAR.GZ (.tar.gz)",
                        ),
                        (
                            tasma_core::archive::ArchiveFormat::TarBz2,
                            "TAR.BZ2 (.tar.bz2)",
                        ),
                        (
                            tasma_core::archive::ArchiveFormat::TarXz,
                            "TAR.XZ (.tar.xz)",
                        ),
                    ] {
                        sub_panel = sub_panel.child(
                            div()
                                .id(SharedString::from(format!("compress-{label}")))
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .text_sm()
                                .hover(|s| s.bg(bg_selected()))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _ev, _, cx| {
                                        this.context_menu = None;
                                        this.compress_selected(format, cx);
                                    }),
                                )
                                .child(label),
                        );
                    }
                }
            }
            let sub_y = menu
                .submenu_pos
                .map(|p| p.y - px(12.0))
                .unwrap_or(menu.pos.y);
            wrap = wrap.child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .position(gpui::point(x, sub_y))
                        .snap_to_window_with_margin(px(8.))
                        .child(sub_panel),
                )
                .priority(3),
            );
        }
        Some(wrap)
    }
}
