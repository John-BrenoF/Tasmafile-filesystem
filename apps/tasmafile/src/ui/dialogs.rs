use gpui::prelude::FluentBuilder;
use gpui::{
    div, hsla, px, Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement, Styled,
};

use crate::main_window::*;
use crate::theme::*;
use tasma_core::entry::{EntryKind, FolderColorId};
use tasma_core::view::format_size;

impl MainWindow {
    pub(crate) fn render_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let dialog = self.dialog.clone()?;
        let mut panel = div()
            .id("dialog-panel")
            .w(px(460.0))
            .max_w(px(560.0))
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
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

        match &dialog {
            Dialog::ConfirmEmptyTrash => {
                panel = panel
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Esvaziar lixeira"),
                    )
                    .child(
                        div().text_sm().text_color(text_secondary()).child(
                            SharedString::from(format!(
                                "Todos os {} itens serao excluidos permanentemente. Isto nao pode ser desfeito.",
                                self.entries.len()
                            )),
                        ),
                    );
                panel = panel.child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .child(
                            div()
                                .id("dlg-cancel-empty")
                                .px_2()
                                .py_1()
                                .text_xl()
                                .text_color(text_secondary())
                                .cursor_pointer()
                                .hover(|s| s.text_color(text_primary()))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _ev, _, cx| {
                                        this.dialog = None;
                                        cx.notify();
                                    }),
                                )
                                .child("\u{00d7}"),
                        )
                        .child(
                            div()
                                .id("dlg-confirm-empty")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .bg(danger())
                                .text_color(gpui::white())
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _ev, _, cx| {
                                        this.dialog = None;
                                        this.empty_trash(cx);
                                    }),
                                )
                                .child("Esvaziar lixeira"),
                        ),
                );
            }
            Dialog::ConfirmPermanent { items } => {
                panel =
                    panel
                        .child(
                            div()
                                .text_base()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("Excluir permanentemente"),
                        )
                        .child(div().text_sm().text_color(text_secondary()).child(
                            "Isto nao pode ser desfeito. Os itens nao irao para a lixeira.",
                        ));
                let mut list = div()
                    .id("dialog-items")
                    .flex()
                    .flex_col()
                    .gap_1()
                    .max_h(px(180.0))
                    .overflow_y_scroll();
                for item in items.iter().take(12) {
                    list = list.child(
                        div().text_sm().child(SharedString::from(
                            item.file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| item.to_string_lossy().into_owned()),
                        )),
                    );
                }
                if items.len() > 12 {
                    list = list.child(
                        div()
                            .text_xs()
                            .text_color(text_disabled())
                            .child(format!("… e mais {} itens", items.len() - 12)),
                    );
                }
                panel = panel.child(list);
                panel = panel.child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .child(
                            div()
                                .id("dlg-cancel")
                                .px_2()
                                .py_1()
                                .text_xl()
                                .text_color(text_secondary())
                                .cursor_pointer()
                                .hover(|s| s.text_color(text_primary()))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _ev, _, cx| {
                                        this.dialog = None;
                                        cx.notify();
                                    }),
                                )
                                .child("\u{00d7}"),
                        )
                        .child(
                            div()
                                .id("dlg-confirm-delete")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .bg(danger())
                                .text_color(gpui::white())
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _ev, _, cx| {
                                        this.confirm_permanent_delete(cx);
                                    }),
                                )
                                .child("Excluir permanentemente"),
                        ),
                );
            }
            Dialog::About => {
                // Layout minimalista: cabecalho centrado, dois blocos
                // rotulo->valor separados por divisoria de 1px. Sem botao
                // Fechar (fecha por Esc/clique fora/janela nativa).
                let open_url = |url: &'static str| {
                    std::thread::spawn(move || {
                        let _ = tasma_platform::open_with::open_path(std::path::Path::new(url));
                    });
                };
                let row = |label: &'static str, value: gpui::AnyElement| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .w(px(150.0))
                                .flex_shrink_0()
                                .text_sm()
                                .text_color(text_secondary())
                                .child(label),
                        )
                        .child(div().flex_1().min_w_0().text_sm().child(value))
                };
                let plain = |s: &'static str| {
                    div()
                        .text_sm()
                        .text_color(text_primary())
                        .child(SharedString::from(s))
                        .into_any_element()
                };
                panel = panel
                    .gap_2()
                    .p_5()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .justify_center()
                            .child(Self::icon_img("app-icon.png", 88.0)),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .text_xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Tasmafile rust"),
                    )
                    .child(
                        div().w_full().flex().justify_center().child(
                            div()
                                .id("about-version")
                                .text_sm()
                                .text_color(if self.update_checking {
                                    text_secondary()
                                } else {
                                    accent()
                                })
                                .when(!self.update_checking, |s| {
                                    s.cursor_pointer().hover(|s| s.text_color(text_primary()))
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _ev, _, cx| {
                                        if !this.update_checking {
                                            this.check_updates_from_about(cx);
                                        }
                                    }),
                                )
                                .child(if self.update_checking {
                                    "Verificando...".to_string()
                                } else {
                                    format!("Vers\u{00e3}o {}", crate::version::APP_VERSION)
                                }),
                        ),
                    )
                    .child(
                        div()
                            .id("about-author-row")
                            .child(row(
                                "Autor",
                                div()
                                    .id("about-author")
                                    .text_sm()
                                    .text_color(accent())
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(text_primary()))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_this, _ev, _, _cx| {
                                            open_url("https://github.com/John-BrenoF");
                                        }),
                                    )
                                    .child("John-BrenoF")
                                    .into_any_element(),
                            )),
                    )
                    .child(row("Licen\u{00e7}a", plain("MIT")))
                    .child(div().w_full().h(px(1.0)).bg(border_subtle()))
                    .child(
                        div()
                            .id("about-icons-pkg-row")
                            .child(row(
                                "Pacote",
                                div()
                                    .id("about-icons-theme-link")
                                    .text_sm()
                                    .text_color(accent())
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(text_primary()))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_this, _ev, _, _cx| {
                                            open_url("https://github.com/yeyushengfan258/Win11-icon-theme.git");
                                        }),
                                    )
                                    .child("Win11-icon-theme")
                                    .into_any_element(),
                            )),
                    )
                    .child(row("Autor dos \u{00ed}cones", plain("yeyushengfan258")))
                    .child(row("Licen\u{00e7}a dos \u{00ed}cones", plain("GPLv3")));
            }
            Dialog::Properties { entry, dir_size } => {
                let meta = entry.metadata;
                let row = |label: &'static str, value: String| {
                    div()
                        .flex()
                        .flex_row()
                        .gap_3()
                        .child(
                            div()
                                .w(px(110.0))
                                .text_sm()
                                .text_color(text_secondary())
                                .child(label),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .child(SharedString::from(value)),
                        )
                };
                panel = panel.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .child(Self::icon_img(&Self::icon_path(entry), 40.0))
                        .child(
                            div()
                                .text_base()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(SharedString::from(entry.display_name())),
                        ),
                );
                panel = panel.child(row("Caminho", entry.path.to_string_lossy().into_owned()));
                let type_s = if entry.is_symlink {
                    let target = std::fs::read_link(&entry.path)
                        .map(|t| t.to_string_lossy().into_owned())
                        .unwrap_or_else(|_| "?".into());
                    format!("{} → {}", entry.kind.label(), target)
                } else {
                    entry.kind.label().to_string()
                };
                panel = panel.child(row("Tipo", type_s));
                let size_s = match entry.kind {
                    EntryKind::File => meta
                        .map(|m| format_size(m.len))
                        .unwrap_or_else(|| "indisponivel".into()),
                    EntryKind::Directory => {
                        dir_size.clone().unwrap_or_else(|| "calculando…".into())
                    }
                    _ => "—".into(),
                };
                panel = panel.child(row("Tamanho", size_s));
                if let Some(m) = meta {
                    panel = panel.child(row(
                        "Permissoes",
                        format!(
                            "{} ({} / {})",
                            tasma_platform::perms::format_mode(m.mode),
                            tasma_platform::perms::user_name(m.uid),
                            tasma_platform::perms::group_name(m.gid)
                        ),
                    ));
                    panel = panel.child(row("Modificado", format_modified(m.modified)));
                    panel = panel.child(row("Acessado", format_modified(m.accessed)));
                } else {
                    panel = panel.child(row("Permissoes", "informacao indisponivel".into()));
                }
                if let Some(orig) = &entry.trash_original {
                    panel =
                        panel.child(row("Origem (lixeira)", orig.to_string_lossy().into_owned()));
                }
                if let Some(del) = &entry.trash_deleted {
                    panel = panel.child(row("Excluido em", del.clone()));
                }
                if entry.is_dir() {
                    let mut swatches = div().flex().flex_row().gap_2().child(
                        div()
                            .text_sm()
                            .text_color(text_secondary())
                            .child("Cor da pasta:"),
                    );
                    let path_c = entry.path.clone();
                    for c in FolderColorId::ALL {
                        let cc = Some(c);
                        let pc = path_c.clone();
                        swatches = swatches.child(
                            div()
                                .id(SharedString::from(format!("prop-color-{}", c.as_str())))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _ev, _, cx| {
                                        this.set_folder_color(pc.clone(), cc, cx);
                                    }),
                                )
                                .child(Self::icon_img(&format!("folder-{}.png", c.as_str()), 22.0)),
                        );
                    }
                    panel = panel.child(swatches);
                }
                let dialog_path = entry.path.clone();
                panel = panel.child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .child(
                            div()
                                .id("dlg-copy-path")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(border_subtle())
                                .cursor_pointer()
                                .hover(|s| s.bg(bg_hover()))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _ev, _, cx| {
                                        this.selection.select_only(dialog_path.clone());
                                        this.copy_paths_to_clipboard(cx);
                                    }),
                                )
                                .child("Copiar caminho"),
                        )
                        .child(
                            div()
                                .id("dlg-close")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .bg(bg_selected())
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _ev, _, cx| {
                                        this.dialog = None;
                                        cx.notify();
                                    }),
                                )
                                .child("Fechar"),
                        ),
                );
            }
        }

        Some(
            div()
                .id("dialog-overlay")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(hsla(0.0, 0.0, 0.0, 0.5))
                .child(panel),
        )
    }
}
