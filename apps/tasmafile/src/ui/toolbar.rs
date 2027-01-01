use std::path::{Path, PathBuf};

use gpui::prelude::FluentBuilder;
use gpui::MouseMoveEvent;
use gpui::{
    anchored, deferred, div, px, svg, Anchor, Context, InteractiveElement, MouseButton,
    MouseDownEvent, ParentElement, SharedString, StatefulInteractiveElement, Styled,
};

use crate::config::save_config;
use crate::main_window::*;
use crate::theme::*;
use crate::ui::file_list::FileDrag;
use tasma_core::view::SortKey;

impl MainWindow {
    pub(crate) fn render_toolbar(&mut self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let can_back = self.nav.can_back();
        let can_fwd = self.nav.can_forward();
        let in_trash = matches!(self.loc, Loc::Trash);

        let mut bar = div()
            .id("toolbar")
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_3()
            .h(px(48.0))
            .bg(bg_sidebar())
            .border_b_1()
            .border_color(border_subtle());

        bar = bar.child(
            self.nav_button("chevron-left.svg", can_back, cx, |this, cx| {
                this.go_back();
                cx.notify();
            }),
        );
        bar = bar.child(
            self.nav_button("chevron-right.svg", can_fwd, cx, |this, cx| {
                this.go_forward();
                cx.notify();
            }),
        );
        bar = bar.child(self.nav_button("chevron-up.svg", true, cx, |this, cx| {
            this.go_up();
            cx.notify();
        }));

        // breadcrumb or location editor
        let editing_location = self
            .editing
            .as_ref()
            .map(|e| e.kind == EditorKind::Location)
            .unwrap_or(false);
        if editing_location {
            let ed = self.editing.as_ref().unwrap();
            bar = bar.child(
                div()
                    .id("location-editor")
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(accent())
                    .bg(bg_window())
                    .child(SharedString::from(format!("{}|", ed.text))),
            );
        } else {
            bar = bar.child(self.render_breadcrumb(cx));
        }

        // search editor (visible only while editing) and active filter chip
        let editing_search = self
            .editing
            .as_ref()
            .map(|e| e.kind == EditorKind::Search)
            .unwrap_or(false);
        if editing_search {
            let ed = self.editing.as_ref().unwrap();
            bar = bar.child(
                div()
                    .id("search-field")
                    .w(px(200.0))
                    .flex_shrink_0()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(accent())
                    .bg(bg_window())
                    .text_sm()
                    .text_color(text_primary())
                    .child(SharedString::from(format!("{}|", ed.text))),
            );
        } else if !self.filter.is_empty() {
            let filter_text = self.filter.clone();
            bar = bar.child(
                div()
                    .id("filter-chip")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .max_w(px(200.0))
                    .rounded_md()
                    .bg(bg_selected())
                    .text_sm()
                    .text_color(text_primary())
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(SharedString::from(filter_text)),
                    )
                    .child(
                        div()
                            .id("filter-clear")
                            .px_1()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(bg_hover()))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _ev, _, cx| {
                                    if matches!(this.loc, Loc::Search { .. }) {
                                        this.exit_search();
                                    } else {
                                        this.filter.clear();
                                        this.rebuild_view();
                                    }
                                    cx.notify();
                                }),
                            )
                            .child("\u{00d7}"),
                    ),
            );
        }

        if in_trash {
            bar = bar.child(
                div()
                    .id("empty-trash-btn")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .text_color(danger())
                    .hover(|s| s.bg(bg_hover()))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _ev, _, cx| {
                            this.dialog = Some(Dialog::ConfirmEmptyTrash);
                            cx.notify();
                        }),
                    )
                    .child("Esvaziar lixeira"),
            );
        }

        // single main menu button: search, new, sort, view, hidden, theme
        let menu_open = self.toolbar_menu.is_some();
        bar = bar.child(
            div()
                .id("main-menu-btn")
                .w(px(32.0))
                .h(px(30.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .when(menu_open, |s| s.bg(bg_selected()))
                .when(!menu_open, |s| s.hover(|s| s.bg(bg_hover())))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus_handle, cx);
                        if this.toolbar_menu.is_some() {
                            this.toolbar_menu = None;
                        } else {
                            this.context_menu = None;
                            this.toolbar_menu = Some(ToolbarMenu {
                                pos: ev.position,
                                submenu: None,
                                submenu_pos: None,
                            });
                        }
                        cx.notify();
                    }),
                )
                .child(
                    svg()
                        .path("menu.svg")
                        .size(px(18.0))
                        .text_color(text_primary()),
                ),
        );
        bar
    }

    pub(crate) fn nav_button(
        &self,
        icon: &'static str,
        enabled: bool,
        cx: &mut Context<Self>,
        action: fn(&mut Self, &mut Context<Self>),
    ) -> gpui::Stateful<gpui::Div> {
        let color = if enabled {
            text_primary()
        } else {
            text_disabled()
        };
        div()
            .id(SharedString::from(format!("nav-{icon}-{enabled}")))
            .w(px(30.0))
            .h(px(30.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .when(enabled, |s| s.hover(|s| s.bg(bg_hover())).cursor_pointer())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _, cx| {
                    if enabled {
                        action(this, cx);
                    }
                }),
            )
            .child(svg().path(icon).size(px(16.0)).text_color(color))
    }

    pub(crate) fn render_breadcrumb(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let mut root = div()
            .id("breadcrumb")
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .overflow_hidden();
        let segments: Vec<PathBuf> = match &self.loc {
            Loc::Dir(p) => {
                let mut v = vec![PathBuf::from("/")];
                let mut cur = PathBuf::from("/");
                for comp in p.components() {
                    if let std::path::Component::Normal(os) = comp {
                        cur = cur.join(os);
                        v.push(cur.clone());
                    }
                }
                v
            }
            Loc::Trash => vec![PathBuf::from("Lixeira")],
            Loc::Color(c) => vec![PathBuf::from(format!("__cor_{}", c.as_str()))],
            Loc::Search { query, root } => {
                vec![PathBuf::from(format!(
                    "__busca_{query}__{}",
                    root.display()
                ))]
            }
        };
        let last = segments.len().saturating_sub(1);
        for (i, seg) in segments.into_iter().enumerate() {
            let is_current = i == last;
            let label = if seg == Path::new("/") {
                "/".to_string()
            } else if matches!(self.loc, Loc::Trash) {
                "Lixeira".to_string()
            } else if let Loc::Color(c) = &self.loc {
                format!("Pasta {}", c.label_pt())
            } else if let Loc::Search { query, root } = &self.loc {
                let home = tasma_platform::xdg::home_dir().unwrap_or_else(|| PathBuf::from("/"));
                if *root == home {
                    format!("Busca global: {query}")
                } else {
                    format!("Busca: {query}")
                }
            } else {
                seg.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "/".to_string())
            };
            let seg_clone = seg.clone();
            let mut item = div()
                .id(SharedString::from(format!("crumb-{i}-{}", seg.display())))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_1()
                .py_1()
                .rounded_md()
                .text_sm()
                .when(is_current, |s| {
                    s.font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(text_primary())
                })
                .when(!is_current, |s| {
                    s.text_color(text_secondary())
                        .hover(|s| s.bg(bg_hover()))
                        .cursor_pointer()
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, _, cx| {
                        if !is_current {
                            if matches!(this.loc, Loc::Trash) || this.loc == Loc::Trash {
                                // leaving trash via breadcrumb segment is a no-op (single segment)
                            } else {
                                this.navigate_to(Loc::Dir(seg_clone.clone()), true, true);
                                cx.notify();
                            }
                        }
                    }),
                );
            {
                let png = match (&self.loc, self.org.color_for(&seg, None)) {
                    (Loc::Color(c), _) => Self::folder_png(Some(*c)),
                    (_, Some(c)) => Self::folder_png(Some(c)),
                    (_, None) => Self::special_folder_png(&label)
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| Self::folder_png(None)),
                };
                item = item.child(Self::icon_img(&png, 14.0));
            }
            if !is_current && matches!(self.loc, Loc::Dir(_)) {
                let dest_a = seg.clone();
                item = item.on_drop(cx.listener(move |this, drag: &FileDrag, _w, cx| {
                    let dest = dest_a.clone();
                    this.drop_paths_into(drag.paths.clone(), dest, TransferMode::Auto, cx);
                }));
                let dest_b = seg.clone();
                item = item.on_drop(cx.listener(
                    move |this, paths: &gpui::ExternalPaths, _w, cx| {
                        let dest = dest_b.clone();
                        this.drop_paths_into(paths.paths().to_vec(), dest, TransferMode::Copy, cx);
                    },
                ));
            }
            item = item.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(label)),
            );
            root = root.child(item);
            if i != last {
                root = root.child(
                    svg()
                        .path("chevron-right.svg")
                        .size(px(10.0))
                        .text_color(text_disabled()),
                );
            }
        }
        root
    }

    pub(crate) fn tb_menu_item(
        &mut self,
        label: String,
        shortcut: Option<&'static str>,
        enabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let mut item = div()
            .id(SharedString::from(format!("tb-menu-{label}-{enabled}")))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .rounded_md()
            .text_sm()
            .when(enabled, |s| {
                s.text_color(text_primary())
                    .hover(|s| s.bg(bg_selected()))
                    .cursor_pointer()
            })
            .when(!enabled, |s| s.text_color(text_disabled()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _, cx| {
                    if enabled {
                        action(this, cx);
                    }
                    this.toolbar_menu = None;
                }),
            );
        item = item.child(div().flex_1().child(SharedString::from(label)));
        if let Some(shortcut) = shortcut {
            item = item.child(div().text_xs().text_color(text_disabled()).child(shortcut));
        }
        item
    }

    pub(crate) fn tb_submenu_row(
        &mut self,
        label: &'static str,
        open: bool,
        cx: &mut Context<Self>,
        sub: TbSubmenu,
    ) -> gpui::Stateful<gpui::Div> {
        let entity = cx.entity();
        div()
            .id(SharedString::from(format!("tb-submenu-row-{label}")))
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
                        if let Some(m) = &mut this.toolbar_menu {
                            m.submenu = Some(sub);
                        }
                        cx.notify();
                    });
                }
            })
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _w, _cx| {
                if let Some(m) = &mut this.toolbar_menu {
                    m.submenu_pos = Some(ev.position);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _, cx| {
                    cx.stop_propagation();
                    if let Some(m) = &mut this.toolbar_menu {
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

    pub(crate) fn render_toolbar_menu(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let menu = self.toolbar_menu.clone()?;
        let in_trash = matches!(self.loc, Loc::Trash);
        let mut panel = div()
            .id("tb-panel")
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
        panel = panel.child(self.tb_menu_item(
            "Buscar".into(),
            Some("Ctrl+F"),
            true,
            cx,
            |this, cx| {
                this.open_editor(EditorKind::Search, cx);
            },
        ));
        panel = panel.child(self.tb_menu_item(
            "Buscar globalmente".into(),
            Some("Ctrl+Shift+F"),
            true,
            cx,
            |this, cx| {
                this.open_global_search(cx);
            },
        ));
        panel = panel.child(self.tb_menu_item(
            "Nova pasta".into(),
            Some("Ctrl+Shift+N"),
            !in_trash,
            cx,
            |this, cx| {
                this.open_editor(EditorKind::NewFolder, cx);
            },
        ));
        panel = panel.child(self.tb_menu_item(
            "Novo arquivo".into(),
            Some("Ctrl+Alt+N"),
            !in_trash,
            cx,
            |this, cx| {
                this.open_editor(EditorKind::NewFile, cx);
            },
        ));
        panel = panel.child(Self::menu_separator());
        panel = panel.child(self.tb_submenu_row(
            "Ordenar",
            menu.submenu == Some(TbSubmenu::Sort),
            cx,
            TbSubmenu::Sort,
        ));
        panel = panel.child(self.tb_submenu_row(
            "Exibir",
            menu.submenu == Some(TbSubmenu::View),
            cx,
            TbSubmenu::View,
        ));
        let hidden_label = format!(
            "{} Mostrar ocultos",
            if self.show_hidden { "\u{2713}" } else { " " }
        );
        panel = panel.child(self.tb_menu_item(hidden_label, None, true, cx, |this, cx| {
            this.show_hidden = !this.show_hidden;
            this.rebuild_view();
            let loc = this.loc.clone();
            save_config(this.show_hidden, this.mode, &loc, this.theme_kind);
            cx.notify();
        }));
        panel = panel.child(Self::menu_separator());
        let theme_label = match self.theme_kind {
            ThemeKind::Dark => "Tema claro",
            ThemeKind::Light => "Tema escuro",
        }
        .to_string();
        panel = panel.child(self.tb_menu_item(theme_label, None, true, cx, |this, cx| {
            this.theme_kind = this.theme_kind.toggled();
            set_theme_kind(this.theme_kind);
            let loc = this.loc.clone();
            save_config(this.show_hidden, this.mode, &loc, this.theme_kind);
            cx.notify();
        }));
        panel = panel.child(
            self.tb_menu_item("Sobre".into(), None, true, cx, |this, cx| {
                this.dialog = Some(Dialog::About);
                cx.notify();
            }),
        );

        let mut wrap = div()
            .id("tb-overlay")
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
                    this.toolbar_menu = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _ev, _, cx| {
                    cx.stop_propagation();
                    this.toolbar_menu = None;
                    cx.notify();
                }),
            )
            .child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopRight)
                        .position(menu.pos)
                        .snap_to_window_with_margin(px(8.))
                        .child(panel),
                )
                .priority(2),
            );

        if let Some(sub) = menu.submenu {
            let mut sub_panel = div()
                .id("tb-submenu-panel")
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
                TbSubmenu::Sort => {
                    for (key, label) in [
                        (SortKey::Name, "Nome"),
                        (SortKey::Size, "Tamanho"),
                        (SortKey::Kind, "Tipo"),
                        (SortKey::Modified, "Data de modificacao"),
                        (SortKey::Color, "Cor"),
                        (SortKey::Tag, "Tag"),
                    ] {
                        let current = self.sort.key == key;
                        let arrow = if current {
                            if self.sort.ascending {
                                " \u{25b2}"
                            } else {
                                " \u{25bc}"
                            }
                        } else {
                            ""
                        };
                        let text = format!(
                            "{} {}{}",
                            if current { "\u{2713}" } else { " " },
                            label,
                            arrow
                        );
                        sub_panel = sub_panel.child(self.tb_menu_item(
                            text,
                            None,
                            true,
                            cx,
                            move |this, cx| {
                                if this.sort.key == key {
                                    this.sort.ascending = !this.sort.ascending;
                                } else {
                                    this.sort.key = key;
                                    this.sort.ascending = true;
                                }
                                this.sort_entries_now();
                                cx.notify();
                            },
                        ));
                    }
                }
                TbSubmenu::View => {
                    for (mode, label, shortcut) in [
                        (ViewMode::Grid, "Icones grandes", "Ctrl+2"),
                        (ViewMode::Details, "Detalhes em colunas", "Ctrl+1"),
                        (ViewMode::List, "Lista compacta", "Ctrl+3"),
                    ] {
                        let current = self.mode == mode;
                        let text = format!("{} {}", if current { "\u{2713}" } else { " " }, label);
                        sub_panel = sub_panel.child(self.tb_menu_item(
                            text,
                            Some(shortcut),
                            true,
                            cx,
                            move |this, cx| {
                                this.set_view_mode(mode, cx);
                            },
                        ));
                    }
                }
            }
            let sub_y = menu
                .submenu_pos
                .map(|p| p.y - px(12.0))
                .unwrap_or(menu.pos.y);
            let sub_pos = gpui::point(menu.pos.x - px(288.0), sub_y);
            wrap = wrap.child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopRight)
                        .position(sub_pos)
                        .snap_to_window_with_margin(px(8.))
                        .child(sub_panel),
                )
                .priority(3),
            );
        }
        Some(wrap)
    }
}
