use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui::{
    div, px, Animation, AnimationExt, Context, InteractiveElement, MouseButton, ParentElement,
    SharedString, Styled,
};

use crate::main_window::*;
use crate::theme::*;
use tasma_core::entry::EntryKind;
use tasma_core::view::format_size;

impl MainWindow {
    pub(crate) fn render_status_bar(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let visible = self.view.len();
        let sel = self.selection.len();
        let sel_bytes: u64 = self
            .selected_entries()
            .iter()
            .filter(|e| e.kind == EntryKind::File)
            .filter_map(|e| e.metadata.map(|m| m.len))
            .sum();
        let mut left = format!("{visible} itens");
        if sel > 0 {
            left.push_str(&format!(" · {sel} selecionados"));
            if sel_bytes > 0 {
                left.push_str(&format!(" · {}", format_size(sel_bytes)));
            }
        }
        if self.loading {
            left.push_str(&format!(" · lendo pasta… {}", self.total_seen));
        }

        let mut bar = div()
            .id("status-bar")
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .px_3()
            .h(px(28.0))
            .bg(bg_sidebar())
            .border_t_1()
            .border_color(border_subtle())
            .text_xs()
            .text_color(text_secondary());

        bar = bar.child(div().child(SharedString::from(left)));
        if let Some((total, free)) = self.volume_stats {
            let used = total.saturating_sub(free);
            bar = bar.child(div().child(SharedString::from(format!(
                "disco: {} usados \u{00b7} {} livres",
                format_size(used),
                format_size(free)
            ))));
        }
        if let Some(op) = &self.op {
            let label = op.label.clone();
            let frac = match (op.progress.bytes_done, op.progress.total_bytes) {
                (done, Some(total)) if total > 0 => (done as f32 / total as f32).clamp(0.0, 1.0),
                _ => -1.0,
            };
            let mut chunk = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(SharedString::from(label));
            if frac >= 0.0 {
                // Barra determinada: so muda de largura quando o
                // percentual quantizado muda (ver OpProgress no worker);
                // o fill vira um elemento animado isolado.
                let fill = div()
                    .h_full()
                    .w(gpui::relative(frac))
                    .rounded_full()
                    .bg(accent())
                    .with_animation(
                        "op-progress-fill",
                        Animation::new(Duration::from_millis(120)),
                        |this, _delta| this,
                    );
                chunk = chunk.child(
                    div()
                        .id("op-progress-track")
                        .w(px(160.0))
                        .h(px(6.0))
                        .rounded_full()
                        .bg(bg_hover())
                        .child(fill),
                );
            } else {
                // Indeterminado: trilho animado local (so este elemento
                // redesenha, via Animation do GPUI), sem tocar o resto.
                let fill = div()
                    .h_full()
                    .w(px(48.0))
                    .rounded_full()
                    .bg(accent())
                    .with_animation(
                        "op-progress-indet",
                        Animation::new(Duration::from_millis(1100)).repeat(),
                        |this, delta| this.ml(gpui::px(delta * 112.0)),
                    );
                chunk = chunk.child(
                    div()
                        .id("op-progress-track")
                        .w(px(160.0))
                        .h(px(6.0))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(bg_hover())
                        .child(fill),
                );
            }
            chunk = chunk.child(
                div()
                    .id("op-cancel")
                    .px_2()
                    .py_1()
                    .text_base()
                    .text_color(text_secondary())
                    .hover(|s| s.text_color(danger()))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _ev, _, cx| {
                            if let Some(op) = &this.op {
                                op.token.store(true, Ordering::Relaxed);
                            }
                            cx.notify();
                        }),
                    )
                    .child("\u{00d7}"),
            );
            bar = bar.child(chunk);
        } else if self.update_checking {
            let fill = div()
                .h_full()
                .w(px(48.0))
                .rounded_full()
                .bg(accent())
                .with_animation(
                    "update-checking-indet",
                    Animation::new(Duration::from_millis(900)).repeat(),
                    |this, delta| this.ml(gpui::px(delta * 112.0)),
                );
            bar = bar.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(SharedString::from("Verificando atualizacoes..."))
                    .child(
                        div()
                            .id("update-checking-track")
                            .w(px(160.0))
                            .h(px(6.0))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(bg_hover())
                            .child(fill),
                    ),
            );
        } else if !self.status_msg.is_empty() {
            bar = bar.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(self.status_msg.clone())),
            );
        }
        bar
    }
}
