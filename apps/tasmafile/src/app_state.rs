//! Camada de servicos do app (doc 01), dividida em duas partes:
//! `bus` (eventos/operações) e `workers` (threads de fundo).
//! Este módulo é a fachada para a janela e a UI.

pub use crate::bus::*;
pub use crate::workers::*;
