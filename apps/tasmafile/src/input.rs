//! Entrada do usuario (doc 02, secoes 6 e 8): teclado, mouse,
//! navegacao por setas e abertura de menus de contexto.

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use gpui::{
    Context, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point,
    ScrollStrategy, Window,
};

use crate::main_window::*;

impl MainWindow {
    pub(crate) fn on_key_down(
        &mut self,
        ev: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &ev.keystroke;
        // Normaliza letras soltas para minusculas: com Shift, algumas
        // plataformas entregam "F" em vez de "f" + modificador.
        let key_owned;
        let key: &str = if ks.key.len() == 1 {
            key_owned = ks.key.to_lowercase();
            &key_owned
        } else {
            &ks.key
        };
        let ctrl = ks.modifiers.control;
        let alt = ks.modifiers.alt;
        let shift = ks.modifiers.shift;

        // dialogos capturam as teclas primeiro (precedencia do doc 02, secao 8)
        if self.dialog.is_some() {
            match key {
                "escape" => self.dialog = None,
                "enter" => {
                    if matches!(self.dialog, Some(Dialog::ConfirmPermanent { .. })) {
                        self.confirm_permanent_delete(cx);
                    } else if matches!(self.dialog, Some(Dialog::ConfirmEmptyTrash)) {
                        self.dialog = None;
                        self.empty_trash(cx);
                    } else {
                        self.dialog = None;
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }

        if self.marquee.is_some() && key == "escape" {
            if let Some(mq) = self.marquee.take() {
                self.selection = mq.snapshot;
            }
            cx.notify();
            return;
        }

        if (self.context_menu.is_some() || self.toolbar_menu.is_some()) && key == "escape" {
            self.context_menu = None;
            self.toolbar_menu = None;
            cx.notify();
            return;
        }

        if self.editing.is_some() {
            self.handle_editor_key(key, ks.key_char.as_deref(), ctrl, cx);
            return;
        }

        if matches!(self.loc, Loc::Search { .. }) && key == "escape" {
            self.exit_search();
            cx.notify();
            return;
        }

        // shortcuts (doc 02 sec. 8)
        let handled = match key {
            "escape" => {
                self.context_menu = None;
                if !self.filter.is_empty() {
                    self.filter.clear();
                    self.rebuild_view();
                } else {
                    self.selection.clear();
                }
                true
            }
            "enter" | "space" | " " if !ctrl && !alt => {
                if let Some(f) = self.selection.focus.clone() {
                    self.activate(f, cx);
                }
                true
            }
            "f2" => {
                self.open_editor(EditorKind::Rename, cx);
                true
            }
            "delete" => {
                if shift {
                    if !self.selected_paths().is_empty() {
                        self.dialog = Some(Dialog::ConfirmPermanent {
                            items: self.selected_paths(),
                        });
                    }
                } else {
                    self.trash_selection(cx);
                }
                true
            }
            "f5" => {
                self.refresh();
                true
            }
            "up" if alt => {
                self.go_up();
                true
            }
            "left" if alt => {
                self.go_back();
                true
            }
            "right" if alt => {
                self.go_forward();
                true
            }
            "up" | "down" | "left" | "right" | "home" | "end" | "pageup" | "pagedown" => {
                self.move_focus(key, shift, ctrl, cx);
                true
            }
            "1" if ctrl => {
                // 1: detalhes (colunas), 2: icones grandes, 3: lista compacta
                self.set_view_mode(ViewMode::Details, cx);
                true
            }
            "2" if ctrl => {
                self.set_view_mode(ViewMode::Grid, cx);
                true
            }
            "3" if ctrl => {
                self.set_view_mode(ViewMode::List, cx);
                true
            }
            "a" if ctrl => {
                let visible = self.visible_paths();
                self.selection.select_all_visible(&visible);
                true
            }
            "c" if ctrl && shift => {
                self.copy_paths_to_clipboard(cx);
                true
            }
            "c" if ctrl => {
                self.copy_selection(false);
                true
            }
            "x" if ctrl => {
                self.copy_selection(true);
                true
            }
            "v" if ctrl => {
                self.paste(cx);
                true
            }
            "l" if ctrl => {
                self.open_editor(EditorKind::Location, cx);
                true
            }
            "f" if ctrl && shift => {
                self.open_global_search(cx);
                true
            }
            "f" if ctrl => {
                self.open_editor(EditorKind::Search, cx);
                true
            }
            "n" if ctrl && shift => {
                self.open_editor(EditorKind::NewFolder, cx);
                true
            }
            "n" if ctrl && alt => {
                self.open_editor(EditorKind::NewFile, cx);
                true
            }
            "q" if ctrl => {
                if let Some(op) = &self.op {
                    op.token.store(true, Ordering::Relaxed);
                }
                cx.quit();
                true
            }
            "=" | "+" if ctrl => {
                self.cell_w = (self.cell_w + 14.0).min(200.0);
                true
            }
            "-" if ctrl => {
                self.cell_w = (self.cell_w - 14.0).max(84.0);
                true
            }
            "0" if ctrl => {
                self.cell_w = 118.0;
                true
            }
            "d" if ctrl => {
                if let Some(f) = self.selection.focus.clone() {
                    if let Some(&ix) = self.index.get(&f) {
                        let e = self.entries[ix].clone();
                        self.open_properties(e, cx);
                    }
                }
                true
            }
            _ => false,
        };
        if handled {
            cx.notify();
        }
    }

    pub(crate) fn move_focus(
        &mut self,
        key: &str,
        shift: bool,
        ctrl: bool,
        cx: &mut Context<Self>,
    ) {
        let visible = self.visible_paths();
        if visible.is_empty() {
            return;
        }
        let current = self
            .selection
            .focus
            .as_ref()
            .and_then(|f| visible.iter().position(|p| p == f))
            .unwrap_or(0);
        let cols = self.last_cols.max(1);
        let step: i32 = match (key, self.mode) {
            ("left", _) => -1,
            ("right", _) => 1,
            ("up", ViewMode::Grid) => -(cols as i32),
            ("down", ViewMode::Grid) => cols as i32,
            ("up", _) => -1,
            ("down", _) => 1,
            ("home", _) => i32::MIN / 2,
            ("end", _) => i32::MAX / 2,
            ("pageup", _) => -(self.last_page_rows as i32),
            ("pagedown", _) => self.last_page_rows as i32,
            _ => 0,
        };
        let next = if step == i32::MIN / 2 {
            0
        } else if step == i32::MAX / 2 {
            visible.len() - 1
        } else {
            ((current as i32 + step).clamp(0, visible.len() as i32 - 1)) as usize
        };
        let target = visible[next].clone();
        if ctrl && !shift {
            self.selection.focus = Some(target);
        } else if shift {
            if self.selection.anchor.is_none() {
                self.selection.anchor = self
                    .selection
                    .focus
                    .clone()
                    .or(Some(visible[current].clone()));
            }
            self.selection.select_range(&visible, &target);
        } else {
            self.selection.select_only(target);
        }
        let row = self.row_of_view_pos(next);
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        cx.notify();
    }

    // mouse

    pub(crate) fn on_row_mouse_down(
        &mut self,
        view_pos: usize,
        ev: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if self.context_menu.is_some() || self.toolbar_menu.is_some() {
            return;
        }
        self.context_menu = None;
        self.toolbar_menu = None;
        let Some(entry) = self.entry_at_view(view_pos).cloned() else {
            return;
        };
        if ev.button == MouseButton::Right {
            if !self.selection.selected.contains(&entry.path) {
                self.selection.select_only(entry.path.clone());
            }
            self.context_menu = Some(ContextMenu {
                pos: ev.position,
                target: Some(entry.path),
                source: CtxSource::List,
                submenu: None,
                submenu_pos: None,
            });
            cx.notify();
            return;
        }
        if ev.button != MouseButton::Left {
            return;
        }
        let visible = self.visible_paths();
        if ev.modifiers.control {
            self.selection.toggle(entry.path.clone());
        } else if ev.modifiers.shift {
            self.selection.select_range(&visible, &entry.path);
        } else {
            self.selection.select_only(entry.path.clone());
        }
        self.drag_anchor_row = Some(view_pos);
        cx.notify();
        if ev.click_count >= 2 {
            self.activate(entry.path, cx);
        }
    }

    pub(crate) fn on_row_mouse_move(
        &mut self,
        view_pos: usize,
        ev: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.context_menu.is_some() || self.toolbar_menu.is_some() {
            return;
        }
        if self.marquee.is_some() {
            return;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let Some(_anchor_row) = self.drag_anchor_row else {
            return;
        };
        let Some(entry) = self.entry_at_view(view_pos).cloned() else {
            return;
        };
        if self.selection.focus.as_ref() == Some(&entry.path)
            && self.selection.selected.contains(&entry.path)
            && self.selection.len() <= 1
        {
            return;
        }
        let visible = self.visible_paths();
        if self.selection.anchor.is_none() {
            if let Some(f) = self.selection.focus.clone() {
                self.selection.anchor = Some(f);
            }
        }
        self.selection.select_range(&visible, &entry.path);
        cx.notify();
    }

    pub(crate) fn open_context_menu(
        &mut self,
        pos: Point<Pixels>,
        target: Option<PathBuf>,
        source: CtxSource,
        cx: &mut Context<Self>,
    ) {
        self.toolbar_menu = None;
        self.context_menu = Some(ContextMenu {
            pos,
            target,
            source,
            submenu: None,
            submenu_pos: None,
        });
        cx.notify();
    }

    // renderização
}
