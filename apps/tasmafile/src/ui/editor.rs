use std::path::PathBuf;
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{div, Context, InteractiveElement, ParentElement, SharedString, Styled};

use crate::app_state::{home_trash_root, OpDone};
use crate::main_window::*;
use crate::theme::*;
use tasma_core::error::AppError;

impl MainWindow {
    pub(crate) fn open_editor(&mut self, kind: EditorKind, cx: &mut Context<Self>) {
        let (text, target) = match kind {
            EditorKind::Location => {
                let cur = match &self.loc {
                    Loc::Dir(p) => p.to_string_lossy().into_owned(),
                    Loc::Trash => home_trash_root()
                        .join("files")
                        .to_string_lossy()
                        .into_owned(),
                    Loc::Color(_) | Loc::Search { .. } => tasma_platform::xdg::home_dir()
                        .unwrap_or_else(|| PathBuf::from("/"))
                        .to_string_lossy()
                        .into_owned(),
                };
                (cur, None)
            }
            EditorKind::Search => (self.filter.clone(), None),
            EditorKind::Rename => {
                let paths = self.selected_paths();
                if paths.len() != 1 {
                    self.status_msg = "renomear exige um unico item".to_string();
                    cx.notify();
                    return;
                }
                let p = paths[0].clone();
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                (name, Some(p))
            }
            EditorKind::NewFolder => {
                let Some(dir) = self.current_dir() else {
                    return;
                };
                let name = tasma_core::name_validation::unique_name_in(&dir, "Nova pasta");
                (name, None)
            }
            EditorKind::NewFile => {
                let Some(dir) = self.current_dir() else {
                    return;
                };
                let name =
                    tasma_core::name_validation::unique_name_in(&dir, "arquivo sem titulo.txt");
                (name, None)
            }
            EditorKind::NewTag => (String::new(), None),
        };
        let cursor = text.len();
        self.editing = Some(Editor {
            kind,
            text,
            cursor,
            error: None,
            target,
            targets: if kind == EditorKind::NewTag {
                self.selected_paths()
            } else {
                Vec::new()
            },
            global: false,
        });
        cx.notify();
    }

    /// Abre o editor de busca ja em modo global (Ctrl+Shift+F): o Enter
    /// busca recursivamente a partir da home.
    pub(crate) fn open_global_search(&mut self, cx: &mut Context<Self>) {
        let text = if matches!(self.loc, Loc::Search { .. }) {
            self.filter.clone()
        } else {
            String::new()
        };
        let cursor = text.len();
        self.editing = Some(Editor {
            kind: EditorKind::Search,
            text,
            cursor,
            error: None,
            target: None,
            targets: Vec::new(),
            global: true,
        });
        cx.notify();
    }

    pub(crate) fn confirm_editor(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = self.editing.clone() else {
            return;
        };
        match ed.kind {
            EditorKind::Location => {
                let raw = ed.text.trim();
                let expanded = if let Some(rest) = raw.strip_prefix("~/") {
                    let home =
                        tasma_platform::xdg::home_dir().unwrap_or_else(|| PathBuf::from("/"));
                    home.join(rest)
                } else if raw == "~" {
                    tasma_platform::xdg::home_dir().unwrap_or_else(|| PathBuf::from("/"))
                } else {
                    PathBuf::from(raw)
                };
                if expanded.is_dir() {
                    self.editing = None;
                    self.navigate_to(Loc::Dir(expanded), true, true);
                } else if expanded.is_file() {
                    self.set_editor_error(format!("{} nao e uma pasta", expanded.display()));
                    return;
                } else {
                    self.set_editor_error(format!(
                        "caminho nao encontrado: {}",
                        expanded.display()
                    ));
                    return;
                }
            }
            EditorKind::Search => {
                let query = ed.text.trim().to_string();
                let global = ed.global;
                self.editing = None;
                self.search_task = None;
                if query.is_empty() {
                    if matches!(self.loc, Loc::Search { .. }) {
                        self.exit_search();
                    } else {
                        self.filter.clear();
                        self.rebuild_view();
                    }
                } else {
                    self.start_recursive_search(query, global, cx);
                }
            }
            EditorKind::Rename => {
                let Some(old) = ed.target.clone() else { return };
                if let Err(reason) =
                    tasma_core::name_validation::validate_name(std::ffi::OsStr::new(&ed.text))
                {
                    self.set_editor_error(reason);
                    return;
                }
                let Some(parent) = old.parent().map(|p| p.to_path_buf()) else {
                    return;
                };
                let new_path = parent.join(&ed.text);
                if new_path == old {
                    self.editing = None;
                    return;
                }
                if new_path.exists() {
                    self.set_editor_error("ja existe um item com este nome".to_string());
                    return;
                }
                self.editing = None;
                let old_c = old.clone();
                let new_c = new_path.clone();
                self.start_op("renomear", move |_t, _p| {
                    std::fs::rename(&old_c, &new_c)
                        .map(|_| OpDone {
                            message: format!(
                                "renomeado para {}",
                                crate::main_window::short_path(&new_c)
                            ),
                            errors: Vec::new(),
                            refresh: true,
                            remaps: vec![(old_c.clone(), new_c.clone())],
                            copy_remaps: Vec::new(),
                            focus_path: Some(new_c),
                            navigate_to: None,
                        })
                        .map_err(|e| AppError::from_io(&old_c, "renomear", e).to_string())
                });
            }
            EditorKind::NewFolder => {
                let text = ed.text.clone();
                if text.starts_with('/') || text.split('/').any(|s| s == "..") {
                    self.set_editor_error("caminho deve ser relativo a pasta atual".to_string());
                    return;
                }
                for part in text.split('/') {
                    if let Err(reason) =
                        tasma_core::name_validation::validate_name(std::ffi::OsStr::new(part))
                    {
                        self.set_editor_error(reason);
                        return;
                    }
                }
                let Some(dir) = self.current_dir() else {
                    return;
                };
                self.editing = None;
                let dest = dir.join(&text);
                self.start_op("nova pasta", move |_t, _p| {
                    std::fs::create_dir_all(&dest)
                        .map(|_| {
                            let mut d = OpDone::ok("pasta criada");
                            d.focus_path = Some(dest.clone());
                            d
                        })
                        .map_err(|e| AppError::from_io(&dest, "criar pasta", e).to_string())
                });
            }
            EditorKind::NewFile => {
                if let Err(reason) =
                    tasma_core::name_validation::validate_name(std::ffi::OsStr::new(&ed.text))
                {
                    self.set_editor_error(reason);
                    return;
                }
                let Some(dir) = self.current_dir() else {
                    return;
                };
                self.editing = None;
                let dest = dir.join(&ed.text);
                self.start_op("novo arquivo", move |_t, _p| {
                    std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&dest)
                        .map(|_| {
                            let mut d = OpDone::ok("arquivo criado");
                            d.focus_path = Some(dest.clone());
                            d
                        })
                        .map_err(|e| AppError::from_io(&dest, "criar arquivo", e).to_string())
                });
            }
            EditorKind::NewTag => {
                let name = ed.text.trim().to_string();
                if name.is_empty() {
                    self.set_editor_error("o nome da tag nao pode ficar vazio".to_string());
                    return;
                }
                let targets = ed.targets.clone();
                self.editing = None;
                let tag = self.org.add_tag(&name, None);
                for tg in &targets {
                    self.org.add_tag_to(tg, tag.id);
                }
                self.persist_org();
                for e in self.entries.iter_mut() {
                    e.tags = self.org.tags_for(&e.path);
                }
                self.status_msg = format!("tag \"{name}\" aplicada");
            }
        }
        cx.notify();
    }

    pub(crate) fn set_editor_error(&mut self, reason: String) {
        if let Some(ed) = &mut self.editing {
            ed.error = Some(reason);
        }
    }

    pub(crate) fn editor_insert(&mut self, s: &str) {
        if let Some(ed) = &mut self.editing {
            ed.text.insert_str(ed.cursor, s);
            ed.cursor += s.len();
            ed.error = None;
            if ed.kind == EditorKind::Search {
                self.filter = ed.text.clone();
                self.rebuild_view();
            }
        }
    }

    // teclado

    /// Agenda a busca recursiva ao vivo (debounce de 350 ms): cada tecla
    /// reinicia o timer; ao disparar, navega para a visão de busca.
    pub(crate) fn arm_search_debounce(&mut self, cx: &mut Context<Self>) {
        self.search_token += 1;
        let token = self.search_token;
        self.search_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            this.update(cx, |this, cx| {
                if this.search_token != token {
                    return;
                }
                let Some(ed) = &this.editing else { return };
                if ed.kind != EditorKind::Search {
                    return;
                }
                let query = ed.text.trim().to_string();
                let global = ed.global;
                if !query.is_empty() {
                    this.start_recursive_search(query, global, cx);
                } else if matches!(this.loc, Loc::Search { .. }) {
                    // Apagou todo o termo: sai da busca e volta a pasta.
                    this.exit_search();
                }
            })
            .ok();
        }));
    }

    pub(crate) fn handle_editor_key(
        &mut self,
        key: &str,
        key_char: Option<&str>,
        ctrl: bool,
        cx: &mut Context<Self>,
    ) {
        match key {
            "escape" => {
                let was_search = self
                    .editing
                    .as_ref()
                    .map(|e| e.kind == EditorKind::Search)
                    .unwrap_or(false);
                self.editing = None;
                self.search_task = None;
                if matches!(self.loc, Loc::Search { .. }) {
                    self.exit_search();
                } else if was_search {
                    self.filter.clear();
                    self.rebuild_view();
                }
            }
            "enter" => self.confirm_editor(cx),
            "backspace" => {
                if let Some(ed) = &mut self.editing {
                    if ed.cursor > 0 {
                        let prev = ed.text[..ed.cursor]
                            .char_indices()
                            .last()
                            .map(|(i, _)| i)
                            .unwrap_or(ed.cursor.saturating_sub(1));
                        ed.text.replace_range(prev..ed.cursor, "");
                        ed.cursor = prev;
                        if ed.kind == EditorKind::Search {
                            let t = ed.text.clone();
                            self.filter = t;
                            self.rebuild_view();
                        }
                    }
                }
            }
            "delete" => {
                if let Some(ed) = &mut self.editing {
                    if ed.cursor < ed.text.len() {
                        let next = ed.text[ed.cursor..]
                            .char_indices()
                            .nth(1)
                            .map(|(i, _)| ed.cursor + i)
                            .unwrap_or(ed.text.len());
                        ed.text.replace_range(ed.cursor..next, "");
                        if ed.kind == EditorKind::Search {
                            let t = ed.text.clone();
                            self.filter = t;
                            self.rebuild_view();
                        }
                    }
                }
            }
            "left" => {
                if let Some(ed) = &mut self.editing {
                    let prev = ed.text[..ed.cursor]
                        .char_indices()
                        .last()
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    ed.cursor = prev;
                }
            }
            "right" => {
                if let Some(ed) = &mut self.editing {
                    let next = ed.text[ed.cursor..]
                        .char_indices()
                        .nth(1)
                        .map(|(i, _)| ed.cursor + i)
                        .unwrap_or(ed.text.len());
                    ed.cursor = next;
                }
            }
            "home" => {
                if let Some(ed) = &mut self.editing {
                    ed.cursor = 0;
                }
            }
            "end" => {
                if let Some(ed) = &mut self.editing {
                    ed.cursor = ed.text.len();
                }
            }
            _ => {
                if !ctrl {
                    if let Some(s) = key_char {
                        if !s.chars().any(|c| c.is_control()) {
                            self.editor_insert(s);
                        }
                    }
                }
            }
        }
        if matches!(
            self.editing.as_ref().map(|e| e.kind),
            Some(EditorKind::Search)
        ) {
            self.arm_search_debounce(cx);
        }
        cx.notify();
    }

    pub(crate) fn render_editor_bar(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let ed = self.editing.as_ref()?;
        if matches!(ed.kind, EditorKind::Location | EditorKind::Search) {
            return None;
        }
        let hint = match ed.kind {
            EditorKind::Rename => "Renomear — Enter confirma, Esc cancela",
            EditorKind::NewFolder => "Nova pasta — Enter cria, Esc cancela",
            EditorKind::NewFile => "Novo arquivo — Enter cria, Esc cancela",
            EditorKind::NewTag => "Nova tag — Enter aplica, Esc cancela",
            _ => "",
        };
        let title = match ed.kind {
            EditorKind::NewTag => "Marcar com tag:",
            _ => hint,
        };
        let mut bar = div()
            .id("editor-bar")
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .bg(bg_panel())
            .border_b_1()
            .border_color(border_subtle());
        bar = bar.child(div().text_sm().text_color(text_secondary()).child(title));
        let text_with_cursor = {
            let t = &ed.text;
            let cur = ed.cursor.min(t.len());
            let (a, b) = t.split_at(cur);
            format!("{a}▏{b}")
        };
        bar = bar.child(
            div()
                .id("editor-field")
                .flex_1()
                .min_w_0()
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .when(ed.error.is_some(), |s| s.border_color(danger()))
                .when(ed.error.is_none(), |s| s.border_color(accent()))
                .bg(bg_window())
                .child(SharedString::from(text_with_cursor)),
        );
        if let Some(err) = &ed.error {
            bar = bar.child(
                div()
                    .text_sm()
                    .text_color(danger())
                    .child(SharedString::from(err.clone())),
            );
        }
        let _ = cx;
        Some(bar)
    }
}
