//! Camada de apresentacao GPUI (doc 02), dividida por regiao da janela:
//! toolbar, sidebar, lista de arquivos, barra de status, menus de
//! contexto, dialogos e editor inline. Cada modulo implementa metodos
//! de `MainWindow`; o estado e as operacoes vivem em `main_window.rs` e
//! os servicos em `app_state.rs` (views nao fazem I/O).

pub mod context_menu;
pub mod dialogs;
pub mod editor;
pub mod file_list;
pub mod sidebar;
pub mod status_bar;
pub mod toolbar;
