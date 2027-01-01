use std::collections::HashSet;
use std::path::PathBuf;

use gpui::prelude::FluentBuilder;
use gpui::{
    div, hsla, px, svg, uniform_list, AppContext, Context, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Window,
};

use crate::main_window::*;
use crate::theme::*;
use tasma_core::entry::{EntryKind, FileEntry};
use tasma_core::view::{format_size, SortKey};

impl MainWindow {
    pub(crate) fn drag_payload_for(&self, entry: &FileEntry) -> FileDrag {
        let paths = if self.selection.selected.contains(&entry.path) {
            self.selected_paths()
        } else {
            vec![entry.path.clone()]
        };
        FileDrag {
            paths,
            icon: Self::icon_path(entry),
        }
    }

    pub(crate) fn entry_is_dir_like(entry: &FileEntry) -> bool {
        entry.is_dir() || (entry.is_symlink && entry.symlink_target_is_dir == Some(true))
    }

    pub(crate) fn render_list_row(
        &mut self,
        view_pos: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let entry = self.entries[self.view[view_pos]].clone();
        let selected = self.selection.selected.contains(&entry.path);
        let focused = self.selection.focus.as_ref() == Some(&entry.path);
        let menu_open = self.context_menu.is_some() || self.toolbar_menu.is_some();
        let details = self.mode == ViewMode::Details;
        let row_h = 34.0;

        let mut row = div()
            .id(SharedString::from(format!("row-{view_pos}")))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2()
            .w_full()
            .h(px(row_h))
            .when(selected, |s| s.bg(bg_selected()))
            .when(!selected && !menu_open, |s| s.hover(|s| s.bg(bg_hover())))
            .when(focused, |s| s.border_1().border_color(accent()))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev, window, cx| {
                    if this.context_menu.is_some() || this.toolbar_menu.is_some() {
                        cx.stop_propagation();
                        return;
                    }
                    window.focus(&this.focus_handle, cx);
                    this.on_row_mouse_down(view_pos, ev, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev, window, cx| {
                    if this.context_menu.is_some() || this.toolbar_menu.is_some() {
                        cx.stop_propagation();
                        return;
                    }
                    window.focus(&this.focus_handle, cx);
                    this.on_row_mouse_down(view_pos, ev, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(move |this, ev, window, cx| {
                if this.context_menu.is_some() || this.toolbar_menu.is_some() {
                    cx.stop_propagation();
                    return;
                }
                this.on_row_mouse_move(view_pos, ev, window, cx);
            }));

        let drag = self.drag_payload_for(&entry);
        row = row
            .on_drag(drag.clone(), |drag: &FileDrag, position, _w, cx| {
                cx.new(|_| FileDragGhost {
                    drag: drag.clone(),
                    position,
                })
            })
            .external_drag_payload(|drag: &FileDrag, _w, _cx| {
                Some(gpui::ExternalDragPayload::Files(gpui::FileDragPaths::new(
                    drag.paths
                        .iter()
                        .map(|p| (p.clone(), p.is_dir()))
                        .collect::<Vec<_>>(),
                )))
            });
        if Self::entry_is_dir_like(&entry) {
            let dest_a = entry.path.clone();
            let dest_b = entry.path.clone();
            row = row
                .on_drop(cx.listener(move |this, drag: &FileDrag, _w, cx| {
                    let dest = dest_a.clone();
                    this.drop_paths_into(drag.paths.clone(), dest, TransferMode::Auto, cx);
                }))
                .on_drop(
                    cx.listener(move |this, paths: &gpui::ExternalPaths, _w, cx| {
                        let dest = dest_b.clone();
                        this.drop_paths_into(paths.paths().to_vec(), dest, TransferMode::Copy, cx);
                    }),
                );
        }
        row = row.child(Self::icon_img(&Self::icon_path(&entry), 20.0));
        let mut name = div()
            .flex_1()
            .min_w(px(120.0))
            .overflow_hidden()
            .text_sm()
            .whitespace_nowrap()
            .text_ellipsis()
            .when(entry.is_hidden(), |s| s.opacity(0.75))
            .when(entry.symlink_broken == Some(true), |s| {
                s.text_color(text_disabled())
            });
        if focused || selected {
            name = name.font_weight(gpui::FontWeight::SEMIBOLD);
        }
        row = row.child(name.child(SharedString::from(entry.display_name())));
        if !entry.tags.is_empty() {
            let names = self.tags_map();
            let labels: Vec<String> = entry
                .tags
                .iter()
                .filter_map(|id| names.get(id).cloned())
                .collect();
            row = row.child(
                div()
                    .text_xs()
                    .text_color(text_secondary())
                    .child(SharedString::from(labels.join(", "))),
            );
        }
        if details {
            let size_s = match entry.kind {
                EntryKind::File => entry
                    .metadata
                    .map(|m| format_size(m.len))
                    .unwrap_or_else(|| "\u{2014}".to_string()),
                _ => "\u{2014}".to_string(),
            };
            row = row.child(
                div()
                    .w(px(80.0))
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_sm()
                    .text_color(text_secondary())
                    .child(size_s),
            );
            row = row.child(
                div()
                    .w(px(150.0))
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_sm()
                    .text_color(text_secondary())
                    .child(SharedString::from(match entry.metadata {
                        Some(m) => format_modified(m.modified),
                        None => "\u{2014}".to_string(),
                    })),
            );
            let type_label = match entry.kind {
                EntryKind::Directory => "pasta".to_string(),
                EntryKind::Symlink => {
                    if entry.symlink_broken == Some(true) {
                        "link quebrado".to_string()
                    } else {
                        "link".to_string()
                    }
                }
                EntryKind::File => entry
                    .mime
                    .as_deref()
                    .and_then(|m| m.rsplit('/').next())
                    .map(|s| s.to_uppercase())
                    .or_else(|| {
                        entry
                            .name
                            .to_string_lossy()
                            .rsplit('.')
                            .next()
                            .filter(|e| !e.is_empty() && *e != entry.name.to_string_lossy())
                            .map(|e| e.to_uppercase())
                    })
                    .unwrap_or_else(|| "arquivo".to_string()),
                other => other.label().to_string(),
            };
            row = row.child(
                div()
                    .w(px(110.0))
                    .min_w_0()
                    .text_sm()
                    .text_color(text_secondary())
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(type_label),
            );
            row = row.child(
                div()
                    .w(px(100.0))
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_sm()
                    .text_color(text_secondary())
                    .child(SharedString::from(match entry.metadata {
                        Some(m) => tasma_platform::perms::format_mode(m.mode),
                        None => "\u{2014}".to_string(),
                    })),
            );
        } else {
            let meta = match entry.kind {
                EntryKind::File => entry
                    .metadata
                    .map(|m| format_size(m.len))
                    .unwrap_or_default(),
                EntryKind::Directory => "pasta".to_string(),
                _ => entry.kind.label().to_string(),
            };
            row = row.child(div().text_sm().text_color(text_secondary()).child(meta));
        }
        row
    }

    pub(crate) fn render_grid_cell(
        &mut self,
        view_pos: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let entry = self.entries[self.view[view_pos]].clone();
        let icon_el: gpui::AnyElement = if let Some(key) = self.thumbs.get(&entry.path).cloned() {
            let is_video = tasma_platform::thumbs::preview_kind(&entry.name.to_string_lossy())
                == Some(tasma_platform::thumbs::PreviewKind::Video);
            div()
                .relative()
                .w(px(self.cell_w - 16.0))
                .h(px(76.0))
                .rounded_md()
                .overflow_hidden()
                .bg(bg_panel())
                .child(
                    gpui::img(key)
                        .w_full()
                        .h_full()
                        .object_fit(gpui::ObjectFit::Cover),
                )
                .when(is_video, |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom(px(4.0))
                            .right(px(4.0))
                            .w(px(22.0))
                            .h(px(22.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(hsla(0.0, 0.0, 0.0, 0.55))
                            .child(
                                svg()
                                    .path("play.svg")
                                    .size(px(12.0))
                                    .text_color(gpui::white()),
                            ),
                    )
                })
                .into_any_element()
        } else {
            Self::icon_img(&Self::icon_path(&entry), 48.0).into_any_element()
        };
        let selected = self.selection.selected.contains(&entry.path);
        let focused = self.selection.focus.as_ref() == Some(&entry.path);
        let menu_open = self.context_menu.is_some() || self.toolbar_menu.is_some();
        let mut cell = div()
            .id(SharedString::from(format!("cell-{view_pos}")))
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .p(px(8.0))
            .w(px(self.cell_w))
            .h(px(176.0))
            .rounded_md()
            .when(selected, |s| s.bg(bg_selected()))
            .when(!selected && !menu_open, |s| s.hover(|s| s.bg(bg_hover())))
            .when(focused, |s| s.border_1().border_color(accent()))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev, window, cx| {
                    if this.context_menu.is_some() || this.toolbar_menu.is_some() {
                        cx.stop_propagation();
                        return;
                    }
                    window.focus(&this.focus_handle, cx);
                    this.on_row_mouse_down(view_pos, ev, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev, window, cx| {
                    if this.context_menu.is_some() || this.toolbar_menu.is_some() {
                        cx.stop_propagation();
                        return;
                    }
                    window.focus(&this.focus_handle, cx);
                    this.on_row_mouse_down(view_pos, ev, window, cx);
                }),
            )
            .child(icon_el)
            .child(
                div()
                    .w_full()
                    .line_clamp(4)
                    .overflow_hidden()
                    .text_sm()
                    .text_center()
                    .when(entry.is_hidden(), |s| s.opacity(0.75))
                    .when(entry.symlink_broken == Some(true), |s| {
                        s.text_color(text_disabled())
                    })
                    .child(SharedString::from(entry.display_name())),
            );
        let drag = self.drag_payload_for(&entry);
        cell = cell
            .on_drag(drag.clone(), |drag: &FileDrag, position, _w, cx| {
                cx.new(|_| FileDragGhost {
                    drag: drag.clone(),
                    position,
                })
            })
            .external_drag_payload(|drag: &FileDrag, _w, _cx| {
                Some(gpui::ExternalDragPayload::Files(gpui::FileDragPaths::new(
                    drag.paths
                        .iter()
                        .map(|p| (p.clone(), p.is_dir()))
                        .collect::<Vec<_>>(),
                )))
            });
        if Self::entry_is_dir_like(&entry) {
            let dest_a = entry.path.clone();
            let dest_b = entry.path.clone();
            cell = cell
                .on_drop(cx.listener(move |this, drag: &FileDrag, _w, cx| {
                    let dest = dest_a.clone();
                    this.drop_paths_into(drag.paths.clone(), dest, TransferMode::Auto, cx);
                }))
                .on_drop(
                    cx.listener(move |this, paths: &gpui::ExternalPaths, _w, cx| {
                        let dest = dest_b.clone();
                        this.drop_paths_into(paths.paths().to_vec(), dest, TransferMode::Copy, cx);
                    }),
                );
        }
        cell
    }

    pub(crate) fn render_file_area(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let mut area = div()
            .id("file-area")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(bg_window())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    if this.context_menu.is_some() || this.toolbar_menu.is_some() {
                        cx.stop_propagation();
                        return;
                    }
                    window.focus(&this.focus_handle, cx);
                    this.open_context_menu(ev.position, None, CtxSource::List, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    if this.context_menu.is_some() || this.toolbar_menu.is_some() {
                        cx.stop_propagation();
                        return;
                    }
                    window.focus(&this.focus_handle, cx);
                    this.drag_anchor_row = None;
                    if this.editing.is_none() {
                        this.marquee = Some(Marquee {
                            start: ev.position,
                            current: ev.position,
                            snapshot: this.selection.clone(),
                            additive: ev.modifiers.control || ev.modifiers.shift,
                        });
                    }
                }),
            );

        area = area.on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _w, cx| {
            if let Some(dir) = this.current_dir() {
                this.drop_paths_into(paths.paths().to_vec(), dir, TransferMode::Copy, cx);
            }
        }));

        if let Some(editor_bar) = self.render_editor_bar(cx) {
            area = area.child(editor_bar);
        }

        if let Some(err) = self.scan_error.clone() {
            let panel = div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(Self::icon_img("folder-locked.png", 48.0))
                .child(div().text_base().child(SharedString::from(err)))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            div()
                                .id("err-retry")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .bg(bg_selected())
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _ev, _, cx| {
                                        this.refresh();
                                        cx.notify();
                                    }),
                                )
                                .child("Tentar novamente"),
                        )
                        .child(
                            div()
                                .id("err-back")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(border_subtle())
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _ev, _, cx| {
                                        this.go_back();
                                        cx.notify();
                                    }),
                                )
                                .child("Voltar"),
                        ),
                );
            return area.child(panel);
        }

        if self.view.is_empty() && !self.loading {
            let in_trash = matches!(self.loc, Loc::Trash);
            let mut panel = div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(Self::icon_img(
                    if in_trash { "trash.png" } else { "folder.png" },
                    48.0,
                ))
                .child(
                    div()
                        .text_base()
                        .text_color(text_secondary())
                        .child(if in_trash {
                            "A lixeira esta vazia"
                        } else {
                            "Esta pasta esta vazia"
                        }),
                );
            if !in_trash {
                panel = panel.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            div()
                                .id("empty-new-folder")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .bg(bg_selected())
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _ev, _, cx| {
                                        this.open_editor(EditorKind::NewFolder, cx);
                                    }),
                                )
                                .child("Nova pasta"),
                        )
                        .child(
                            div()
                                .id("empty-paste")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(border_subtle())
                                .when(self.clipboard.is_none(), |s| s.opacity(0.45))
                                .when(self.clipboard.is_some(), |s| s.cursor_pointer())
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _ev, _, cx| {
                                        if this.clipboard.is_some() {
                                            this.paste(cx);
                                        }
                                    }),
                                )
                                .child("Colar aqui"),
                        ),
                );
            }
            return area.child(panel);
        }

        let viewport = window.viewport_size();
        let approx_width = f32::from(viewport.width) - 232.0;
        let cols = ((approx_width / self.cell_w).floor() as usize).max(1);
        self.last_cols = cols;
        self.last_page_rows = (((f32::from(viewport.height) - 120.0) / 34.0) as usize).max(3);

        match self.mode {
            ViewMode::Grid => {
                let cols = self.last_cols.max(1);
                let rows = self.view.len().div_ceil(cols);
                let list = uniform_list(
                    "grid-list",
                    rows,
                    cx.processor(|this, range, _window, cx| {
                        let mut out = Vec::new();
                        for row_ix in range {
                            let mut cells = Vec::new();
                            for col in 0..this.last_cols.max(1) {
                                let pos = row_ix * this.last_cols.max(1) + col;
                                if pos < this.view.len() {
                                    cells.push(this.render_grid_cell(pos, cx));
                                }
                            }
                            out.push(
                                div()
                                    .id(SharedString::from(format!("grid-row-{row_ix}")))
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .px_2()
                                    .h(px(182.0))
                                    .children(cells),
                            );
                        }
                        out
                    }),
                )
                .track_scroll(&self.scroll)
                .h_full();
                let entity = cx.entity();
                area = area.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .on_children_prepainted(move |bounds, _window, cx| {
                            if let Some(b) = bounds.first().copied() {
                                entity.update(cx, |this, _cx| {
                                    this.list_bounds = Some(b);
                                });
                            }
                        })
                        .child(list),
                );
            }
            ViewMode::List | ViewMode::Details => {
                if self.mode == ViewMode::Details {
                    area = area.child(self.render_details_header(cx));
                }
                let count = self.view.len();
                let list = uniform_list(
                    "list",
                    count,
                    cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                        range
                            .map(|pos| this.render_list_row(pos, cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .h_full();
                let entity = cx.entity();
                area = area.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .on_children_prepainted(move |bounds, _window, cx| {
                            if let Some(b) = bounds.first().copied() {
                                entity.update(cx, |this, _cx| {
                                    this.list_bounds = Some(b);
                                });
                            }
                        })
                        .child(list),
                );
            }
        }
        area
    }

    pub(crate) fn render_details_header(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let mut head = div()
            .id("details-header")
            .w_full()
            .overflow_hidden()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2()
            .h(px(28.0))
            .border_b_1()
            .border_color(border_subtle())
            .text_xs()
            .text_color(text_secondary());
        let make = |this: &mut Self,
                    label: &'static str,
                    key: SortKey,
                    w: Option<f32>,
                    cx: &mut Context<Self>| {
            let active = this.sort.key == key;
            let arrow = if active {
                if this.sort.ascending {
                    " ▲"
                } else {
                    " ▼"
                }
            } else {
                ""
            };
            let mut d = div()
                .id(SharedString::from(format!("sort-{label}")))
                .px_1()
                .py_1()
                .rounded_md()
                .hover(|s| s.bg(bg_hover()))
                .cursor_pointer()
                .when(active, |s| s.text_color(text_primary()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, _, cx| {
                        cx.stop_propagation();
                        if this.sort.key == key {
                            this.sort.ascending = !this.sort.ascending;
                        } else {
                            this.sort.key = key;
                            this.sort.ascending = true;
                        }
                        this.sort_entries_now();
                        cx.notify();
                    }),
                )
                .child(SharedString::from(format!("{label}{arrow}")));
            if let Some(w) = w {
                d = d.w(px(w)).flex_shrink_0();
            } else {
                d = d.flex_1().min_w(px(120.0));
            }
            d
        };
        head = head.child(make(self, "Nome", SortKey::Name, None, cx));
        head = head.child(make(self, "Tamanho", SortKey::Size, Some(80.0), cx));
        head = head.child(make(self, "Modificado", SortKey::Modified, Some(150.0), cx));
        head = head.child(make(self, "Tipo", SortKey::Kind, Some(110.0), cx));
        head = head.child(
            div()
                .id("details-header-perms")
                .w(px(100.0))
                .flex_shrink_0()
                .px_1()
                .py_1()
                .child("Permissoes"),
        );
        head
    }

    /// Live marquee preview: intersect the drag rectangle with the
    /// deterministic item geometry (fixed row height / grid cells),
    /// accounting for the list bounds and the uniform_list scroll offset.
    pub(crate) fn update_marquee(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let (start, additive, snapshot) = {
            let Some(mq) = &mut self.marquee else { return };
            mq.current = pos;
            (mq.start, mq.additive, mq.snapshot.clone())
        };
        let Some(bounds) = self.list_bounds else {
            return;
        };
        let x0 = start.x.min(pos.x);
        let x1 = start.x.max(pos.x);
        let y0 = start.y.min(pos.y);
        let y1 = start.y.max(pos.y);
        let scroll_y = f32::from(self.scroll.0.borrow().base_handle.offset().y);
        let left = f32::from(bounds.left());
        let top = f32::from(bounds.top());
        let rel_l = f32::from(x0) - left;
        let rel_r = f32::from(x1) - left;
        let rel_t = f32::from(y0) - top - scroll_y;
        let rel_b = f32::from(y1) - top - scroll_y;
        let mut hit: Vec<PathBuf> = Vec::new();
        match self.mode {
            ViewMode::Grid => {
                let cols = self.last_cols.max(1);
                let (cw, rh) = (self.cell_w, 182.0f32);
                let total_rows = self.view.len().div_ceil(cols);
                let col0 = ((rel_l - 8.0) / (cw + 8.0)).floor().max(0.0) as usize;
                let col1 = ((rel_r - 8.0) / (cw + 8.0)).floor().max(0.0) as usize;
                let row0 = (rel_t / rh).floor().max(0.0) as usize;
                let row1 = ((rel_b.max(rel_t + 0.01)) / rh).floor().max(0.0) as usize;
                for row in row0..=row1.min(total_rows.saturating_sub(1)) {
                    for col in col0..=col1.min(cols - 1) {
                        let view_pos = row * cols + col;
                        let Some(entry) = self.entry_at_view(view_pos) else {
                            continue;
                        };
                        let cell_l = 8.0 + col as f32 * (cw + 8.0);
                        let cell_r = cell_l + cw;
                        if rel_r < cell_l || rel_l > cell_r {
                            continue;
                        }
                        hit.push(entry.path.clone());
                    }
                }
            }
            ViewMode::List | ViewMode::Details => {
                let rh = 34.0f32;
                let row0 = (rel_t / rh).floor().max(0.0) as usize;
                let row1 = ((rel_b.max(rel_t + 0.01)) / rh).floor().max(0.0) as usize;
                for pos_ix in row0..=row1.min(self.view.len().saturating_sub(1)) {
                    if let Some(entry) = self.entry_at_view(pos_ix) {
                        hit.push(entry.path.clone());
                    }
                }
            }
        }
        let mut next = if additive {
            snapshot.selected.clone()
        } else {
            HashSet::new()
        };
        next.extend(hit.iter().cloned());
        self.selection.selected = next;
        self.selection.focus = hit.last().cloned().or(if additive {
            snapshot.focus.clone()
        } else {
            None
        });
        self.selection.anchor = hit.first().cloned().or(if additive {
            snapshot.anchor.clone()
        } else {
            None
        });
        cx.notify();
    }
}

#[derive(Clone)]
pub(crate) struct FileDrag {
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) icon: String,
}

pub(crate) struct FileDragGhost {
    pub(crate) drag: FileDrag,
    pub(crate) position: Point<Pixels>,
}

impl Render for FileDragGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let label = if self.drag.paths.len() == 1 {
            self.drag.paths[0]
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            format!("{} itens", self.drag.paths.len())
        };
        div()
            .pl(self.position.x - px(24.0))
            .pt(self.position.y - px(14.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(bg_panel())
                    .border_1()
                    .border_color(border_subtle())
                    .shadow_lg()
                    .child(MainWindow::icon_img(&self.drag.icon, 28.0))
                    .child(
                        div()
                            .text_sm()
                            .text_color(text_primary())
                            .child(SharedString::from(label)),
                    ),
            )
    }
}
