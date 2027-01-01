//! Janela principal (doc 02, secao 1): toolbar, sidebar, lista de arquivos
//! e barra de status como uma entidade com renderizadores por secao. As
//! views renderizam o estado ja preparado e disparam intencoes aos
//! servicos (app_state); nenhum I/O de filesystem roda no caminho de
//! pintura — os unicos toques sincronos sao consultas em memoria ao
//! banco de organizacao e gravacoes atomicas pequenas desse mesmo banco.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use gpui::{
    div, hsla, px, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseMoveEvent, ParentElement, Pixels, Point, Render, SharedString, Styled, Task,
    UniformListScrollHandle, Window,
};

use crate::config::{load_config, save_config};
use crate::theme::*;
use tasma_core::copy_move::OpProgress;
use tasma_core::entry::{key_to_path, EntryKind, FileEntry, FolderColorId};
use tasma_core::mime::icon_key;
use tasma_core::organization::OrganizationStore;
use tasma_core::view::{visible_indices, SelectionState, SortParams};

use crate::app_state::{bus, home_trash_root, spawn_scan, spawn_watch_bridge, AppEvent, BusSender};

// tokens

// estado

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    List,
    Grid,
    Details,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loc {
    Dir(PathBuf),
    Trash,
    /// Visao virtual: pastas com a cor escolhida (circulos da sidebar).
    Color(FolderColorId),
    /// Resultados de busca recursiva sob `root` (pasta atual ou home
    /// na busca global com Ctrl+Shift+F).
    Search {
        query: String,
        root: PathBuf,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditorKind {
    Location,
    Search,
    Rename,
    NewFolder,
    NewFile,
    NewTag,
}

#[derive(Debug, Clone)]
pub(crate) struct Editor {
    pub(crate) kind: EditorKind,
    pub(crate) text: String,
    pub(crate) cursor: usize,
    pub(crate) error: Option<String>,
    pub(crate) target: Option<PathBuf>,
    pub(crate) targets: Vec<PathBuf>,
    /// Busca global (a partir da home) aberta com Ctrl+Shift+F.
    pub(crate) global: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct UpdateToast {
    pub(crate) current_version: String,
    pub(crate) latest_version: String,
    pub(crate) url: String,
    pub(crate) up_to_date: bool,
    pub(crate) error: String,
}

#[derive(Debug, Clone)]
pub(crate) enum Dialog {
    ConfirmPermanent {
        items: Vec<PathBuf>,
    },
    Properties {
        entry: Box<FileEntry>,
        dir_size: Option<String>,
    },
    About,
    ConfirmEmptyTrash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Submenu {
    Color,
    Tags,
    NewFile,
    Compress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CtxSource {
    List,
    Sidebar,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ContextMenu {
    pub(crate) pos: Point<Pixels>,
    pub(crate) target: Option<PathBuf>,
    pub(crate) source: CtxSource,
    pub(crate) submenu: Option<Submenu>,
    /// Ultima posicao do mouse sobre a linha do submenu aberto:
    /// o painel ancore nela, nao no topo do menu.
    pub(crate) submenu_pos: Option<Point<Pixels>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TbSubmenu {
    Sort,
    View,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransferMode {
    Copy,
    Move,
    /// Move no mesmo dispositivo, copia entre dispositivos (padrao do arrasta-e-solta).
    Auto,
}

pub(crate) fn same_device(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let da = std::fs::symlink_metadata(a).map(|m| m.dev());
    let db = std::fs::symlink_metadata(b).map(|m| m.dev());
    matches!((da, db), (Ok(x), Ok(y)) if x == y)
}

#[derive(Debug, Clone)]
pub(crate) struct Marquee {
    pub(crate) start: Point<Pixels>,
    pub(crate) current: Point<Pixels>,
    pub(crate) snapshot: SelectionState,
    pub(crate) additive: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ToolbarMenu {
    pub(crate) pos: Point<Pixels>,
    pub(crate) submenu: Option<TbSubmenu>,
    pub(crate) submenu_pos: Option<Point<Pixels>>,
}

pub(crate) struct OpUi {
    pub(crate) id: u64,
    pub(crate) label: String,
    pub(crate) progress: OpProgress,
    pub(crate) token: Arc<AtomicBool>,
    pub(crate) started: std::time::Instant,
}

// configuração

// entidade

pub struct MainWindow {
    pub focus_handle: FocusHandle,
    pub(crate) bus_tx: BusSender,
    pub(crate) events_rx: Arc<Mutex<mpsc::Receiver<AppEvent>>>,
    pub(crate) _poll: Option<Task<()>>,

    pub(crate) generation: u64,
    pub(crate) scan_cancelled: Option<Arc<AtomicBool>>,
    pub(crate) loc: Loc,
    pub(crate) nav: crate::navigation::NavigationStack,
    pub(crate) entries: Vec<FileEntry>,
    pub(crate) index: HashMap<PathBuf, usize>,
    pub(crate) view: Vec<usize>,
    pub(crate) loading: bool,
    pub(crate) scan_error: Option<String>,
    pub(crate) total_seen: usize,

    pub(crate) selection: SelectionState,
    pub(crate) mode: ViewMode,
    pub(crate) theme_kind: ThemeKind,
    pub(crate) sort: SortParams,
    pub(crate) show_hidden: bool,
    pub(crate) filter: String,
    pub(crate) cell_w: f32,
    pub(crate) last_cols: usize,
    pub(crate) last_page_rows: usize,

    pub(crate) clipboard: Option<(Vec<PathBuf>, bool)>,
    pub(crate) pending_clear_clipboard: bool,
    pub(crate) org: OrganizationStore,
    pub(crate) org_path: Option<PathBuf>,
    pub(crate) places: Vec<(String, PathBuf)>,
    pub(crate) mounts: Vec<tasma_platform::mounts::Mount>,
    /// (total, livre) do volume do diretorio atual, para a barra de status.
    pub(crate) volume_stats: Option<(u64, u64)>,
    pub(crate) flatpak_apps: Vec<tasma_platform::flatpak::FlatpakApp>,
    /// Cor sob o mouse nos circulos da sidebar (preview de pastas da cor).
    pub(crate) hovered_color: Option<FolderColorId>,
    /// Pasta de onde a busca recursiva partiu (para voltar dela).
    pub(crate) search_origin: Option<PathBuf>,
    /// Geracao do debounce da busca ao vivo e a task pendente.
    pub(crate) search_token: u64,
    pub(crate) search_task: Option<Task<()>>,
    /// Cor com preview efetivamente exibido (apos 0,8 s de hover).
    pub(crate) preview_color: Option<FolderColorId>,
    /// Geracao do hover: cada entrada/saida a incrementa para invalidar
    /// timers de preview pendentes.
    pub(crate) hover_token: u64,
    /// Atraso em andamento do preview; drop-lo cancela o timer.
    pub(crate) hover_task: Option<Task<()>>,
    pub(crate) assets: crate::EmbeddedAssets,
    pub(crate) thumbs: HashMap<PathBuf, String>,
    pub(crate) thumbs_requested: HashSet<PathBuf>,
    pub(crate) pin_valid: HashSet<PathBuf>,

    pub(crate) status_msg: String,
    pub(crate) op: Option<OpUi>,
    pub(crate) next_op_id: u64,
    pub(crate) pending_focus: Option<PathBuf>,
    pub(crate) pending_navigate: Option<PathBuf>,

    pub(crate) editing: Option<Editor>,
    pub(crate) dialog: Option<Dialog>,
    pub(crate) update_status: Option<tasma_core::update_check::UpdateStatus>,
    pub(crate) update_toast: Option<UpdateToast>,
    pub(crate) update_checking: bool,
    pub(crate) context_menu: Option<ContextMenu>,
    pub(crate) toolbar_menu: Option<ToolbarMenu>,
    pub(crate) drag_anchor_row: Option<usize>,
    pub(crate) marquee: Option<Marquee>,
    pub(crate) list_bounds: Option<gpui::Bounds<Pixels>>,

    pub(crate) scroll: UniformListScrollHandle,
    pub(crate) watch_handle: Option<tasma_platform::watcher::WatchHandle>,
}

impl MainWindow {
    pub fn new_with_initial(
        cx: &mut Context<Self>,
        initial: Option<PathBuf>,
        assets: crate::EmbeddedAssets,
    ) -> Self {
        let (bus_tx, rx) = bus();
        let cfg = load_config();
        let org_path = tasma_platform::xdg::organization_path();
        let mut org = org_path
            .as_deref()
            .map(OrganizationStore::load)
            .unwrap_or_default();
        org.prune_orphan_colors();
        let places = tasma_platform::xdg::user_places();
        let mounts = tasma_platform::mounts::all_user_mounts();
        let pin_valid: HashSet<PathBuf> =
            org.pin_paths().into_iter().filter(|p| p.exists()).collect();

        let mut this = Self {
            focus_handle: cx.focus_handle(),
            bus_tx,
            events_rx: Arc::new(Mutex::new(rx)),
            _poll: None,
            generation: 0,
            scan_cancelled: None,
            loc: Loc::Dir(tasma_platform::xdg::home_dir().unwrap_or_else(|| PathBuf::from("/"))),
            nav: crate::navigation::NavigationStack::new(PathBuf::from("/")),
            entries: Vec::new(),
            index: HashMap::new(),
            view: Vec::new(),
            loading: false,
            scan_error: None,
            total_seen: 0,
            selection: SelectionState::default(),
            mode: cfg.view_mode,
            theme_kind: cfg.theme,
            sort: SortParams::default(),
            show_hidden: cfg.show_hidden,
            filter: String::new(),
            cell_w: 118.0,
            last_cols: 6,
            last_page_rows: 20,
            clipboard: None,
            pending_clear_clipboard: false,
            org,
            org_path,
            places,
            mounts,
            volume_stats: None,
            flatpak_apps: Vec::new(),
            hovered_color: None,
            search_origin: None,
            search_token: 0,
            search_task: None,
            preview_color: None,
            hover_token: 0,
            hover_task: None,
            assets,
            thumbs: HashMap::new(),
            thumbs_requested: HashSet::new(),
            pin_valid,
            status_msg: String::new(),
            op: None,
            next_op_id: 0,
            pending_focus: None,
            pending_navigate: None,
            editing: None,
            dialog: None,
            update_status: None,
            update_toast: None,
            update_checking: false,
            context_menu: None,
            toolbar_menu: None,
            drag_anchor_row: None,
            marquee: None,
            list_bounds: None,
            scroll: UniformListScrollHandle::new(),
            watch_handle: None,
        };

        let events_rx = this.events_rx.clone();
        let poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            let alive = this
                .update(cx, |this, cx| {
                    this.drain_events(&events_rx, cx);
                })
                .is_ok();
            if !alive {
                break;
            }
        });
        this._poll = Some(poll);

        crate::app_state::spawn_mounts_poller(this.bus_tx.clone());
        this.run_update_check_now();
        let initial = initial
            .filter(|p| p.is_dir())
            .or_else(|| cfg.last_path.clone().filter(|p| p.is_dir()))
            .unwrap_or_else(|| {
                tasma_platform::xdg::home_dir().unwrap_or_else(|| PathBuf::from("/"))
            });
        this.nav = crate::navigation::NavigationStack::new(initial.clone());
        this.navigate_to(Loc::Dir(initial), false, true);
        this
    }

    pub(crate) fn check_updates_from_about(&mut self, cx: &mut Context<Self>) {
        if self.update_checking {
            return;
        }
        self.update_checking = true;
        self.status_msg = "Verificando atualizacoes...".to_string();
        cx.notify();
        let repo = tasma_core::update_check::current_repo();
        let version = crate::version::APP_VERSION.to_string();
        let task = cx.spawn(async move |this, cx| {
            let status = cx
                .background_executor()
                .spawn(async move {
                    tasma_core::update_check::UpdateChecker::new(repo, version).check()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.update_checking = false;
                if matches!(
                    status.state,
                    tasma_core::update_check::UpdateState::UpdateAvailable
                ) {
                    this.update_toast = Some(UpdateToast {
                        current_version: crate::version::APP_VERSION.to_string(),
                        latest_version: status.latest_version.clone(),
                        url: status.url.clone(),
                        up_to_date: false,
                        error: String::new(),
                    });
                    std::thread::spawn(tasma_platform::sound::play_notification_sound);
                } else if matches!(
                    status.state,
                    tasma_core::update_check::UpdateState::UpToDate
                ) {
                    this.update_toast = Some(UpdateToast {
                        current_version: crate::version::APP_VERSION.to_string(),
                        latest_version: String::new(),
                        url: String::new(),
                        up_to_date: true,
                        error: String::new(),
                    });
                } else if matches!(
                    status.state,
                    tasma_core::update_check::UpdateState::Unavailable
                ) {
                    this.update_toast = Some(UpdateToast {
                        current_version: crate::version::APP_VERSION.to_string(),
                        latest_version: String::new(),
                        url: String::new(),
                        up_to_date: false,
                        error: if status.error.is_empty() {
                            "nao foi possivel verificar agora".to_string()
                        } else {
                            status.error.clone()
                        },
                    });
                }
                this.update_status = Some(status);
                cx.notify();
            });
        });
        task.detach();
    }

    pub(crate) fn run_update_check_now(&mut self) {
        let repo = tasma_core::update_check::current_repo();
        let version = crate::version::APP_VERSION.to_string();
        let status = tasma_core::update_check::UpdateChecker::new(repo, version).check();
        if matches!(
            status.state,
            tasma_core::update_check::UpdateState::UpdateAvailable
        ) {
            self.update_toast = Some(UpdateToast {
                current_version: crate::version::APP_VERSION.to_string(),
                latest_version: status.latest_version.clone(),
                url: status.url.clone(),
                up_to_date: false,
                error: String::new(),
            });
            std::thread::spawn(tasma_platform::sound::play_notification_sound);
        }
        self.update_status = Some(status);
    }

    #[allow(dead_code)]
    pub(crate) fn apply_update_action(
        &mut self,
        action: tasma_core::update_check::UpdateAction,
        cx: &mut Context<Self>,
    ) {
        let repo = tasma_core::update_check::current_repo();
        let version = crate::version::APP_VERSION.to_string();
        let action_is_open = matches!(action, tasma_core::update_check::UpdateAction::Open);
        let action_is_snooze_or_dismiss = matches!(
            action,
            tasma_core::update_check::UpdateAction::Snooze
                | tasma_core::update_check::UpdateAction::DismissToday
        );
        let task = cx.spawn(async move |this, cx| {
            let status = cx
                .background_executor()
                .spawn(async move {
                    tasma_core::update_check::UpdateChecker::new(repo, version).apply(action)
                })
                .await;
            if matches!(status.state, tasma_core::update_check::UpdateState::Opened)
                && !status.url.is_empty()
            {
                let url = status.url.clone();
                std::thread::spawn(move || {
                    let _ = tasma_platform::open_with::open_path(std::path::Path::new(&url));
                });
            }
            let _ = this.update(cx, |this, cx| {
                if action_is_open || action_is_snooze_or_dismiss {
                    this.update_toast = None;
                }
                this.update_status = Some(status);
                cx.notify();
            });
        });
        task.detach();
    }

    pub(crate) fn render_update_toast(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let toast = self.update_toast.clone()?;
        let version = if toast.latest_version.is_empty() {
            "nova vers\u{00e3}o dispon\u{00ed}vel".to_string()
        } else {
            format!("vers\u{00e3}o {} dispon\u{00ed}vel", toast.latest_version)
        };
        let url_for_open = toast.url.clone();
        let close_btn = div()
            .id("update-toast-close")
            .w(px(22.0))
            .h(px(22.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .text_sm()
            .text_color(text_secondary())
            .cursor_pointer()
            .hover(|s| s.bg(bg_hover()).text_color(text_primary()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _, cx| {
                    this.update_toast = None;
                    cx.notify();
                }),
            )
            .child("\u{00d7}");
        let mut footer = div()
            .id("update-toast-actions")
            .flex()
            .flex_row()
            .gap_2()
            .justify_end();
        if !url_for_open.is_empty() && !toast.up_to_date && toast.error.is_empty() {
            let url_open = url_for_open.clone();
            footer = footer.child(
                div()
                    .id("update-toast-open")
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .bg(accent())
                    .text_sm()
                    .text_color(gpui::white())
                    .cursor_pointer()
                    .hover(|s| s.bg(bg_hover()).text_color(text_primary()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _, cx| {
                            let url = url_open.clone();
                            this.update_toast = None;
                            this.apply_update_action(
                                tasma_core::update_check::UpdateAction::Open,
                                cx,
                            );
                            std::thread::spawn(move || {
                                let _ = tasma_platform::open_with::open_path(std::path::Path::new(
                                    &url,
                                ));
                            });
                            cx.notify();
                        }),
                    )
                    .child("Abrir"),
            );
        }
        if !toast.up_to_date && toast.error.is_empty() {
            footer = footer.child(
                div()
                    .id("update-toast-snooze")
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .text_color(text_secondary())
                    .cursor_pointer()
                    .hover(|s| s.bg(bg_hover()).text_color(text_primary()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _ev, _, cx| {
                            this.update_toast = None;
                            this.apply_update_action(
                                tasma_core::update_check::UpdateAction::Snooze,
                                cx,
                            );
                            cx.notify();
                        }),
                    )
                    .child("Depois"),
            );
        }
        let version_line = if toast.current_version.is_empty() {
            version.clone()
        } else if toast.latest_version.is_empty() {
            format!("{} \u{2192} dispon\u{00ed}vel", toast.current_version)
        } else {
            format!(
                "{} \u{2192} {}",
                toast.current_version, toast.latest_version
            )
        };
        let panel = div()
            .id("update-toast-panel")
            .absolute()
            .top(px(12.0))
            .right(px(12.0))
            .w(px(340.0))
            .max_w(px(380.0))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_lg()
            .bg(bg_panel())
            .border_1()
            .border_color(border_subtle())
            .shadow_lg()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _, cx| cx.stop_propagation()),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_3()
                    .child(Self::icon_img("app-icon.png", 36.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(if toast.up_to_date {
                                        "Nada para atualizar"
                                    } else if !toast.error.is_empty() {
                                        "N\u{00e3}o foi poss\u{00ed}vel verificar"
                                    } else {
                                        "Atualiza\u{00e7}\u{00e3}o dispon\u{00ed}vel"
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(text_secondary())
                                    .child(SharedString::from(version_line)),
                            )
                            .child(if toast.up_to_date {
                                div().text_xs().text_color(text_secondary()).child(
                                    SharedString::from(format!(
                                        "Vers\u{00e3}o {} \u{00e9} a mais recente.",
                                        toast.current_version
                                    )),
                                )
                            } else if !toast.error.is_empty() {
                                div()
                                    .text_xs()
                                    .text_color(danger())
                                    .child(SharedString::from(toast.error.clone()))
                            } else if !toast.url.is_empty() {
                                div()
                                    .text_xs()
                                    .text_color(accent())
                                    .child(SharedString::from(toast.url.clone()))
                            } else {
                                div()
                            }),
                    )
                    .child(close_btn),
            )
            .child(footer);
        Some(panel)
    }

    /// Queue thumbnail generation for image/video entries in grid mode.
    pub(crate) fn maybe_spawn_thumbs(&mut self) {
        if self.mode != ViewMode::Grid {
            return;
        }
        let mut items = Vec::new();
        for entry in &self.entries {
            if entry.kind != EntryKind::File || self.thumbs.contains_key(&entry.path) {
                continue;
            }
            if self.thumbs_requested.contains(&entry.path) {
                continue;
            }
            if let Some((cache_path, kind)) = tasma_platform::thumbs::cache_path_for(&entry.path) {
                self.thumbs_requested.insert(entry.path.clone());
                items.push((entry.path.clone(), cache_path, kind));
            }
        }
        if !items.is_empty() {
            crate::app_state::spawn_thumbnails(self.bus_tx.clone(), self.generation, items);
        }
    }

    /// Troca o modo de exibicao (Ctrl+1/2/3 e menu Exibir), persiste a
    /// preferencia e dispara miniaturas ao entrar na grade.
    pub(crate) fn set_view_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        self.mode = mode;
        let loc = self.loc.clone();
        save_config(self.show_hidden, self.mode, &loc, self.theme_kind);
        self.maybe_spawn_thumbs();
        cx.notify();
    }

    /// Atualiza total/livre do volume do local atual via statvfs
    /// (duas syscalls, uma vez por varredura concluida/mudanca de mounts).
    pub(crate) fn refresh_volume_stats(&mut self) {
        let probe = match &self.loc {
            Loc::Dir(p) => p.clone(),
            Loc::Trash | Loc::Color(_) | Loc::Search { .. } => {
                tasma_platform::xdg::home_dir().unwrap_or_else(|| PathBuf::from("/"))
            }
        };
        self.volume_stats = match (
            tasma_platform::mounts::total_space_at(&probe),
            tasma_platform::mounts::free_space_at(&probe),
        ) {
            (Some(total), Some(free)) if total > 0 => Some((total, free)),
            _ => None,
        };
    }

    /// Pastas existentes registradas com a cor dada, ordenadas por caminho.
    pub(crate) fn folders_of_color(&self, color: FolderColorId) -> Vec<PathBuf> {
        let mut folders: Vec<PathBuf> = self
            .org
            .data
            .colors
            .values()
            .filter(|r| r.color.to_color() == Some(color))
            .map(|r| key_to_path(&r.path))
            .filter(|p| p.is_dir())
            .collect();
        folders.sort();
        folders
    }

    /// Sai da busca recursiva voltando a pasta de origem.
    pub(crate) fn exit_search(&mut self) {
        if let Some(origin) = self.search_origin.take() {
            self.filter.clear();
            self.navigate_to(Loc::Dir(origin), false, true);
        }
    }

    /// Inicia (ou reinicia) a busca recursiva: local a partir da pasta
    /// atual ou global a partir da home, conforme `global`.
    pub(crate) fn start_recursive_search(
        &mut self,
        query: String,
        global: bool,
        cx: &mut Context<Self>,
    ) {
        let home = tasma_platform::xdg::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        let origin = match &self.loc {
            Loc::Dir(p) => Some(p.clone()),
            Loc::Search { .. } => self.search_origin.clone(),
            _ => None,
        };
        let root = if global {
            home.clone()
        } else {
            match origin.clone() {
                Some(o) => o,
                None => {
                    self.status_msg = "busca recursiva disponivel dentro de uma pasta".to_string();
                    cx.notify();
                    return;
                }
            }
        };
        self.search_origin = Some(origin.unwrap_or(home));
        self.filter = query.clone();
        self.navigate_to(Loc::Search { query, root }, false, true);
        cx.notify();
    }

    /// Ordenacao dos resultados de busca: correspondencia exata,
    /// prefixo, sufixo e meio do nome; nao-ocultos antes dos ocultos
    /// dentro de cada faixa; depois nome mais curto e alfabetica.
    pub(crate) fn sort_search_results(&mut self, query: &str) {
        let q = query.to_lowercase();
        self.entries.sort_by(|a, b| {
            let rank = |e: &FileEntry| {
                let fname = e
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                let tier = tasma_core::view::search_tier(&q, &fname);
                let hidden = fname.starts_with('.') || e.name.to_string_lossy().starts_with('.');
                (tier, hidden, fname.len(), fname)
            };
            rank(a).cmp(&rank(b))
        });
        self.index = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.path.clone(), i))
            .collect();
        self.rebuild_view();
    }

    pub(crate) fn navigate_to(&mut self, loc: Loc, push: bool, clear_selection: bool) {
        if push {
            if let Loc::Dir(p) = &loc {
                self.nav.push(p.clone());
            }
        }
        if let Some(token) = &self.scan_cancelled {
            token.store(true, Ordering::Relaxed);
        }
        self.generation += 1;
        let generation = self.generation;
        let token = Arc::new(AtomicBool::new(false));
        self.scan_cancelled = Some(token.clone());
        self.loc = loc.clone();
        self.entries.clear();
        self.index.clear();
        self.view.clear();
        self.total_seen = 0;
        self.loading = true;
        self.scan_error = None;
        if clear_selection {
            self.selection.clear();
        }

        let (scan_path, trash_mode) = match &loc {
            Loc::Dir(p) => (p.clone(), false),
            Loc::Trash => (home_trash_root().join("files"), true),
            Loc::Color(_) | Loc::Search { .. } => (PathBuf::new(), false),
        };

        // vigia sobre o diretorio exibido (doc 05, secao 7)
        self.watch_handle = None;
        let watch_path = match &loc {
            Loc::Dir(p) => Some(p.clone()),
            Loc::Trash => Some(home_trash_root().join("files")),
            Loc::Color(_) | Loc::Search { .. } => None,
        };
        if let Some(wp) = watch_path {
            if wp.is_dir() {
                let (tx, rx) = mpsc::channel();
                if let Ok(handle) = tasma_platform::watcher::watch_dir(&wp, tx) {
                    self.watch_handle = Some(handle);
                    spawn_watch_bridge(rx, self.bus_tx.clone());
                }
            }
        }

        match &loc {
            Loc::Search { query, root } => {
                crate::app_state::spawn_search_scan(
                    self.bus_tx.clone(),
                    generation,
                    token,
                    root.clone(),
                    query.clone(),
                );
            }
            Loc::Color(color) => {
                let color = *color;
                let paths = self.folders_of_color(color);
                crate::app_state::spawn_color_scan(self.bus_tx.clone(), generation, token, paths);
            }
            _ => {
                spawn_scan(
                    self.bus_tx.clone(),
                    scan_path,
                    trash_mode,
                    generation,
                    token,
                );
            }
        }
    }

    pub(crate) fn go_back(&mut self) {
        if let Some(p) = self.nav.back() {
            self.navigate_to(Loc::Dir(p), false, true);
        }
    }

    pub(crate) fn go_forward(&mut self) {
        if let Some(p) = self.nav.forward() {
            self.navigate_to(Loc::Dir(p), false, true);
        }
    }

    pub(crate) fn go_up(&mut self) {
        if let Loc::Dir(p) = &self.loc {
            if let Some(parent) = p.parent() {
                self.navigate_to(Loc::Dir(parent.to_path_buf()), true, true);
            }
        }
    }

    pub(crate) fn refresh(&mut self) {
        let loc = self.loc.clone();
        self.navigate_to(loc, false, false);
    }

    pub(crate) fn current_dir(&self) -> Option<PathBuf> {
        match &self.loc {
            Loc::Dir(p) => Some(p.clone()),
            Loc::Trash | Loc::Color(_) | Loc::Search { .. } => None,
        }
    }

    // auxiliares

    pub(crate) fn tags_map(&self) -> HashMap<u64, String> {
        self.org
            .data
            .tags
            .iter()
            .map(|t| (t.id, t.name.clone()))
            .collect()
    }

    pub(crate) fn passes_filter(&self, entry: &FileEntry) -> bool {
        let names = self.tags_map();
        tasma_core::view::matches_filter(entry, &self.filter, &|id| names.get(&id).cloned())
    }

    pub(crate) fn rebuild_view(&mut self) {
        let names = self.tags_map();
        // Ocultos so sao exibidos com "mostrar ocultos" ativo, tambem
        // nos resultados de busca (la eles vem por ultimo na faixa).
        let show_hidden = self.show_hidden;
        self.view = visible_indices(&self.entries, show_hidden, &self.filter, &|id| {
            names.get(&id).cloned()
        });
    }

    pub(crate) fn sort_entries_now(&mut self) {
        tasma_core::view::sort_entries(&mut self.entries, self.sort);
        self.index = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.path.clone(), i))
            .collect();
        self.rebuild_view();
    }

    pub(crate) fn enrich_org(&self, entry: &mut FileEntry) {
        let devino = entry.metadata.map(|m| (m.dev, m.ino));
        entry.color = self.org.color_for(&entry.path, devino);
        entry.tags = self.org.tags_for(&entry.path);
    }

    pub(crate) fn persist_org(&self) {
        if let Some(path) = &self.org_path {
            let _ = self.org.save_atomic(path);
        }
    }

    pub(crate) fn visible_paths(&self) -> Vec<PathBuf> {
        self.view
            .iter()
            .map(|&ix| self.entries[ix].path.clone())
            .collect()
    }

    pub(crate) fn entry_at_view(&self, pos: usize) -> Option<&FileEntry> {
        self.view.get(pos).map(|&ix| &self.entries[ix])
    }

    pub(crate) fn row_of_view_pos(&self, pos: usize) -> usize {
        match self.mode {
            ViewMode::Grid => pos / self.last_cols.max(1),
            _ => pos,
        }
    }

    pub(crate) fn selected_entries(&self) -> Vec<FileEntry> {
        self.entries
            .iter()
            .filter(|e| self.selection.selected.contains(&e.path))
            .cloned()
            .collect()
    }

    pub(crate) fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected_entries()
            .iter()
            .map(|e| e.path.clone())
            .collect()
    }

    /// Icones simbolicos de pasta para os lugares conhecidos do usuario,
    /// casados pelo nome da pasta (grafias pt-BR e inglesas).
    pub(crate) fn special_folder_png(name: &str) -> Option<&'static str> {
        let n = name.to_lowercase();
        match n.as_str() {
            "v\u{00ed}deos" | "videos" | "v\u{00ed}deo" | "video" => Some("folder-videos.png"),
            "imagens" | "imagem" | "pictures" | "picture" | "fotos" | "photos" => {
                Some("folder-imagens.png")
            }
            "m\u{00fa}sicas" | "musicas" | "m\u{00fa}sica" | "musica" | "music" => {
                Some("folder-musicas.png")
            }
            "downloads" | "download" => Some("folder-downloads.png"),
            "documentos" | "documento" | "documents" | "docs" => Some("folder-documentos.png"),
            "desktop" | "\u{00e1}rea de trabalho" | "area de trabalho" => {
                Some("folder-desktop.png")
            }
            _ => None,
        }
    }

    pub(crate) fn icon_path(entry: &FileEntry) -> String {
        let base = icon_key(entry);
        if let Some(c) = entry.color {
            match base {
                "folder" => return format!("folder-{}.png", c.as_str()),
                "folder-link" => return format!("folder-link-{}.png", c.as_str()),
                _ => {}
            }
        }
        if Self::entry_is_dir_like(entry) {
            if let Some(special) = Self::special_folder_png(&entry.name.to_string_lossy()) {
                return special.to_string();
            }
        }
        format!("{base}.png")
    }

    pub(crate) fn folder_png(color: Option<FolderColorId>) -> String {
        match color {
            Some(c) => format!("folder-{}.png", c.as_str()),
            None => "folder.png".to_string(),
        }
    }

    /// Per-type raster icon (colored PNG): GPUI `svg()` is a single tint,
    /// which collapses multi-detail glyphs into one silhouette.
    /// Os PNGs embutidos sao renderizados dos SVGs em 512 px (ver
    /// `scripts/render-icons.sh`), para nao pixelar em HiDPI/grade.
    pub(crate) fn icon_img(path: &str, size_px: f32) -> gpui::Img {
        gpui::img(SharedString::from(path)).size(px(size_px))
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        set_theme_kind(self.theme_kind);
        let toolbar = self.render_toolbar(cx);
        let sidebar = self.render_sidebar(window, cx);
        let file_area = self.render_file_area(window, cx);
        let status = self.render_status_bar(cx);
        let marquee_rect = self.marquee.as_ref().map(|mq| {
            let x = mq.start.x.min(mq.current.x);
            let y = mq.start.y.min(mq.current.y);
            let w = px((f32::from(mq.start.x) - f32::from(mq.current.x)).abs());
            let h = px((f32::from(mq.start.y) - f32::from(mq.current.y)).abs());
            (x, y, w, h)
        });
        let menu = self.render_context_menu(cx);
        let tb_menu = self.render_toolbar_menu(cx);
        let dialog = self.render_dialog(cx);
        let update_toast = self.render_update_toast(cx);

        let mut root = div()
            .id("tasmafile-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                this.on_key_down(ev, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    window.focus(&this.focus_handle, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                if this.context_menu.is_some() || this.toolbar_menu.is_some() {
                    cx.stop_propagation();
                    return;
                }
                if this.marquee.is_some() {
                    this.update_marquee(ev.position, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    if this.marquee.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .bg(bg_window())
            .text_color(text_primary())
            .child(toolbar)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(sidebar)
                    .child(file_area),
            )
            .child(status);
        if let Some((mx, my, mw, mh)) = marquee_rect {
            root = root.child(
                div()
                    .id("marquee-rect")
                    .absolute()
                    .left(mx)
                    .top(my)
                    .w(mw)
                    .h(mh)
                    .bg(hsla(0.58, 0.7, 0.55, 0.22))
                    .border_1()
                    .border_color(accent()),
            );
        }
        if let Some(menu) = menu {
            root = root.child(menu);
        }
        if let Some(tb_menu) = tb_menu {
            root = root.child(tb_menu);
        }
        if let Some(dialog) = dialog {
            root = root.child(dialog);
        }
        if let Some(toast) = update_toast {
            root = root.child(toast);
        }
        root
    }
}

pub fn short_path(path: &Path) -> String {
    match std::env::home_dir() {
        Some(home) => {
            if let Ok(rest) = path.strip_prefix(&home) {
                return format!("~/{}", rest.display());
            }
            path.display().to_string()
        }
        None => path.display().to_string(),
    }
}

pub(crate) fn format_modified(t: std::time::SystemTime) -> String {
    tasma_core::trash::format_local_datetime(t).replace('T', " ")
}

#[cfg(test)]
mod marquee_tests {
    use super::*;
    use gpui::{point, AppContext, Bounds, TestAppContext, VisualTestContext};

    fn fake_window(cx: &mut TestAppContext) -> gpui::Entity<MainWindow> {
        let dir = std::env::temp_dir().join("tasma-marquee-unit");
        let _ = std::fs::create_dir_all(&dir);
        cx.new(|cx| MainWindow::new_with_initial(cx, Some(dir), crate::EmbeddedAssets::default()))
    }

    fn setup_entries(this: &mut MainWindow, names: &[&str]) {
        this.entries = names
            .iter()
            .map(|n| FileEntry::new(PathBuf::from("/virtual").join(n)))
            .collect();
        this.view = (0..names.len()).collect();
        this.index = this
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.path.clone(), i))
            .collect();
        this.list_bounds = Some(Bounds::from_corners(
            point(px(232.0), px(48.0)),
            point(px(1000.0), px(700.0)),
        ));
        this.selection.clear();
    }

    #[gpui::test]
    fn marquee_list_selects_intersected_rows(cx: &mut TestAppContext) {
        let win = fake_window(cx);
        win.update(cx, |this, cx| {
            setup_entries(
                this,
                &["a.txt", "b.txt", "c.txt", "d.txt", "e.txt", "f.txt"],
            );
            this.mode = ViewMode::List;
            this.marquee = Some(Marquee {
                start: point(px(300.0), px(400.0)),
                current: point(px(300.0), px(400.0)),
                snapshot: SelectionState::default(),
                additive: false,
            });
            this.update_marquee(point(px(600.0), px(90.0)), cx);
            let sel: Vec<String> = this
                .selection
                .selected
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            assert!(
                !sel.contains(&"a.txt".to_string()),
                "row above rect excluded"
            );
            for n in ["b.txt", "c.txt", "d.txt", "e.txt", "f.txt"] {
                assert!(sel.contains(&n.to_string()), "expected {n} selected");
            }
            assert_eq!(
                this.selection.focus.clone().unwrap().file_name().unwrap(),
                "f.txt"
            );
        });
    }

    #[gpui::test]
    async fn open_menu_blocks_row_hover_and_clicks(cx: &mut TestAppContext) {
        use gpui::{Bounds as GPBounds, Modifiers, WindowBounds, WindowOptions};

        let base = std::env::temp_dir().join(format!("tasma-menu-block-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("a.txt"), b"x").unwrap();
        std::fs::write(base.join("b.txt"), b"x").unwrap();
        std::fs::write(base.join("c.txt"), b"x").unwrap();

        let outer = base.clone();
        let window = cx
            .update(|cx| {
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(GPBounds::from_corners(
                            point(px(0.0), px(0.0)),
                            point(px(1000.0), px(700.0)),
                        ))),
                        ..Default::default()
                    },
                    move |window, cx| {
                        let view = cx.new(|cx| {
                            MainWindow::new_with_initial(
                                cx,
                                Some(outer.clone()),
                                crate::EmbeddedAssets::default(),
                            )
                        });
                        window.focus(&view.read(cx).focus_handle.clone(), cx);
                        view
                    },
                )
            })
            .await
            .unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        let view = window.root(&mut cx).unwrap();

        for _ in 0..300 {
            let n = view.read_with(&cx, |this, _| this.entries.len());
            if n >= 3 {
                break;
            }
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
        }

        let no_mod = Modifiers::default();
        // seleciona a.txt (linha 0) e abre o menu de contexto nela
        cx.simulate_mouse_down(point(px(500.0), px(65.0)), MouseButton::Left, no_mod);
        cx.simulate_mouse_down(point(px(500.0), px(65.0)), MouseButton::Right, no_mod);
        cx.run_until_parked();
        let menu_open = view.read_with(&cx, |this, _| this.context_menu.is_some());
        assert!(menu_open, "menu de contexto deve abrir");

        // sem fechar o menu: move e clica sobre b/c por baixo dele
        cx.simulate_mouse_move(point(px(500.0), px(99.0)), MouseButton::Left, no_mod);
        cx.simulate_mouse_down(point(px(500.0), px(99.0)), MouseButton::Left, no_mod);
        cx.simulate_mouse_move(point(px(500.0), px(133.0)), MouseButton::Left, no_mod);
        cx.simulate_mouse_down(point(px(500.0), px(133.0)), MouseButton::Left, no_mod);
        cx.run_until_parked();

        let (sel, focus) = view.read_with(&cx, |this, _| {
            let names: Vec<String> = this
                .selection
                .selected
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            let focus = this
                .selection
                .focus
                .as_ref()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
            (names, focus)
        });
        assert_eq!(
            sel,
            vec!["a.txt".to_string()],
            "menu aberto nao deve mudar a selecao"
        );
        assert_eq!(
            focus.as_deref(),
            Some("a.txt"),
            "foco nao deve mudar com menu aberto"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[gpui::test]
    fn marquee_grid_and_additive(cx: &mut TestAppContext) {
        let win = fake_window(cx);
        win.update(cx, |this, cx| {
            setup_entries(
                this,
                &["a.txt", "b.txt", "c.txt", "d.txt", "e.txt", "f.txt"],
            );
            this.mode = ViewMode::Grid;
            this.last_cols = 2;
            let mut snap = SelectionState::default();
            snap.select_only(PathBuf::from("/virtual/a.txt"));
            this.marquee = Some(Marquee {
                start: point(px(250.0), px(60.0)),
                current: point(px(250.0), px(60.0)),
                snapshot: snap,
                additive: true,
            });
            this.update_marquee(point(px(700.0), px(300.0)), cx);
            // additive: a stays, rect covers rows 0..=1 (a,b / c,d)
            assert!(this
                .selection
                .selected
                .contains(&PathBuf::from("/virtual/a.txt")));
            assert!(this
                .selection
                .selected
                .contains(&PathBuf::from("/virtual/d.txt")));
            assert_eq!(this.selection.len(), 4);
        });
    }
    #[gpui::test]
    async fn drag_row_onto_folder_moves_file(cx: &mut TestAppContext) {
        use gpui::{Bounds as GPBounds, Modifiers, WindowBounds, WindowOptions};

        let base = std::env::temp_dir().join(format!("tasma-dnd-test-{}", std::process::id()));
        let src_dir = base.join("src");
        let dest_dir = src_dir.join("destino");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&dest_dir).unwrap();
        std::fs::write(src_dir.join("arquivo.txt"), b"conteudo").unwrap();

        let src_dir_outer = src_dir.clone();
        let window = cx
            .update(|cx| {
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(GPBounds::from_corners(
                            point(px(0.0), px(0.0)),
                            point(px(1000.0), px(700.0)),
                        ))),
                        ..Default::default()
                    },
                    move |_window, cx| {
                        cx.new(|cx| {
                            MainWindow::new_with_initial(
                                cx,
                                Some(src_dir_outer.clone()),
                                crate::EmbeddedAssets::default(),
                            )
                        })
                    },
                )
            })
            .await
            .unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        let view = window.root(&mut cx).unwrap();

        // wait until the scan populated the listing (folders first)
        for _ in 0..300 {
            let n = view.read_with(&cx, |this, _| this.entries.len());
            if n >= 2 {
                break;
            }
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
        }
        let names: Vec<String> = view.read_with(&cx, |this, _| {
            this.entries
                .iter()
                .map(|e| e.name.to_string_lossy().into_owned())
                .collect()
        });
        assert!(names.contains(&"destino".to_string()), "entries: {names:?}");
        assert!(
            names.contains(&"arquivo.txt".to_string()),
            "entries: {names:?}"
        );

        let no_mod = Modifiers::default();
        // row 1 (arquivo.txt) center; rows start at y=48, height 34
        cx.simulate_mouse_down(point(px(500.0), px(99.0)), MouseButton::Left, no_mod);
        for y in [92.0f32, 84.0, 76.0, 68.0, 65.0] {
            cx.simulate_mouse_move(point(px(500.0), px(y)), MouseButton::Left, no_mod);
            cx.run_until_parked();
        }
        cx.simulate_mouse_up(point(px(500.0), px(65.0)), MouseButton::Left, no_mod);

        let moved = dest_dir.join("arquivo.txt");
        for _ in 0..300 {
            if moved.exists() {
                break;
            }
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
        }
        assert!(
            moved.exists(),
            "arquivo deveria ter sido movido para destino/"
        );
        assert!(
            !src_dir.join("arquivo.txt").exists(),
            "origem deveria ter sumido"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
    #[gpui::test]
    fn folders_of_color_lists_registered_dirs(cx: &mut TestAppContext) {
        let win = fake_window(cx);
        let base = std::env::temp_dir().join(format!("tasma-color-test-{}", std::process::id()));
        let azul = base.join("azul");
        let verde = base.join("verde");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&azul).unwrap();
        std::fs::create_dir_all(&verde).unwrap();
        win.update(cx, |this, _cx| {
            this.org.data.colors.clear();
            this.org.set_color(&azul, Some(FolderColorId::Blue), None);
            this.org.set_color(&verde, Some(FolderColorId::Green), None);
            this.org
                .set_color(&base.join("nao-existe"), Some(FolderColorId::Blue), None);
            let blues = this.folders_of_color(FolderColorId::Blue);
            assert_eq!(blues, vec![azul.clone()]);
            let greens = this.folders_of_color(FolderColorId::Green);
            assert_eq!(greens, vec![verde.clone()]);
            assert!(this.folders_of_color(FolderColorId::Red).is_empty());
        });
        let _ = std::fs::remove_dir_all(&base);
    }
    #[gpui::test]
    async fn submenu_anchor_tracks_hovered_row(cx: &mut TestAppContext) {
        use gpui::{Bounds as GPBounds, Modifiers, WindowBounds, WindowOptions};

        let base = std::env::temp_dir().join(format!("tasma-submenu-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("pasta")).unwrap();

        let src_outer = base.clone();
        let window = cx
            .update(|cx| {
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(GPBounds::from_corners(
                            point(px(0.0), px(0.0)),
                            point(px(1000.0), px(700.0)),
                        ))),
                        ..Default::default()
                    },
                    move |_window, cx| {
                        cx.new(|cx| {
                            MainWindow::new_with_initial(
                                cx,
                                Some(src_outer.clone()),
                                crate::EmbeddedAssets::default(),
                            )
                        })
                    },
                )
            })
            .await
            .unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        let view = window.root(&mut cx).unwrap();
        for _ in 0..300 {
            let n = view.read_with(&cx, |this, _| this.entries.len());
            if n >= 1 {
                break;
            }
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
        }

        // abre o menu de contexto na linha da pasta (direito, y=65)
        cx.simulate_mouse_down(
            point(px(500.0), px(65.0)),
            MouseButton::Right,
            Modifiers::default(),
        );
        cx.run_until_parked();
        let menu_pos = view.read_with(&cx, |this, _| this.context_menu.as_ref().map(|m| m.pos));
        assert!(menu_pos.is_some(), "menu de contexto deveria abrir");

        // desce o mouse ate a metade inferior do menu (linhas de submenu)
        for y in [200.0f32, 260.0, 320.0, 380.0, 440.0, 500.0] {
            cx.simulate_mouse_move(
                point(px(560.0), px(y)),
                MouseButton::Left,
                Modifiers::default(),
            );
            cx.run_until_parked();
        }
        let tracked = view.read_with(&cx, |this, _| {
            this.context_menu
                .as_ref()
                .and_then(|m| m.submenu_pos.map(|p| (f32::from(p.y), f32::from(m.pos.y))))
        });
        let (sub_y, menu_y) =
            tracked.expect("submenu_pos deveria ser registrado ao passar pelas linhas");
        assert!(
            sub_y > menu_y + 150.0,
            "ancora do submenu deveria acompanhar a linha sob o mouse: sub={sub_y} menu={menu_y}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
    #[gpui::test]
    async fn ctrl_shift_f_searches_from_home(cx: &mut TestAppContext) {
        use gpui::{Bounds as GPBounds, WindowBounds, WindowOptions};

        let base = std::env::temp_dir().join(format!("tasma-global-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("sub/alvo-global.txt"), b"x").unwrap();

        let outer = base.clone();
        let window = cx
            .update(|cx| {
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(GPBounds::from_corners(
                            point(px(0.0), px(0.0)),
                            point(px(1000.0), px(700.0)),
                        ))),
                        ..Default::default()
                    },
                    move |window, cx| {
                        let view = cx.new(|cx| {
                            MainWindow::new_with_initial(
                                cx,
                                Some(outer.clone()),
                                crate::EmbeddedAssets::default(),
                            )
                        });
                        window.focus(&view.read(cx).focus_handle.clone(), cx);
                        view
                    },
                )
            })
            .await
            .unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        let view = window.root(&mut cx).unwrap();

        for _ in 0..300 {
            let n = view.read_with(&cx, |this, _| this.entries.len());
            if n >= 1 {
                break;
            }
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
        }

        cx.simulate_keystrokes("ctrl-shift-f");
        let is_global = view.read_with(&cx, |this, _| this.editing.as_ref().map(|e| e.global));
        assert_eq!(
            is_global,
            Some(true),
            "Ctrl+Shift+F deve abrir a busca global"
        );

        view.update(&mut cx, |this, _cx| {
            if let Some(ed) = &mut this.editing {
                ed.text = "alvo-global".to_string();
                ed.cursor = ed.text.len();
            }
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();

        let (is_search_home, query) = view.read_with(&cx, |this, _| {
            let home = tasma_platform::xdg::home_dir().unwrap();
            match &this.loc {
                Loc::Search { query, root } => (root == &home, query.clone()),
                _ => (false, String::new()),
            }
        });
        assert!(is_search_home, "raiz da busca global deve ser a home");
        assert_eq!(query, "alvo-global");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[gpui::test]
    async fn live_local_search_ranks_tiers_and_gates_hidden(cx: &mut TestAppContext) {
        use gpui::{Bounds as GPBounds, WindowBounds, WindowOptions};

        let base = std::env::temp_dir().join(format!("tasma-live-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("doc")).unwrap();
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("doc.txt"), b"x").unwrap();
        std::fs::write(base.join("sub/documentos.txt"), b"x").unwrap();
        std::fs::write(base.join("meudoc"), b"x").unwrap();
        std::fs::write(base.join(".meudoc"), b"x").unwrap();
        std::fs::write(base.join("meudocx"), b"x").unwrap();
        std::fs::write(base.join(".doc-oculto"), b"x").unwrap();
        std::fs::write(base.join("outro.txt"), b"x").unwrap();

        let outer = base.clone();
        let window = cx
            .update(|cx| {
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(GPBounds::from_corners(
                            point(px(0.0), px(0.0)),
                            point(px(1000.0), px(700.0)),
                        ))),
                        ..Default::default()
                    },
                    move |window, cx| {
                        let view = cx.new(|cx| {
                            MainWindow::new_with_initial(
                                cx,
                                Some(outer.clone()),
                                crate::EmbeddedAssets::default(),
                            )
                        });
                        window.focus(&view.read(cx).focus_handle.clone(), cx);
                        view
                    },
                )
            })
            .await
            .unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        let view = window.root(&mut cx).unwrap();

        for _ in 0..300 {
            let n = view.read_with(&cx, |this, _| this.entries.len());
            if n >= 1 {
                break;
            }
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
        }

        // Comeca com ocultos desligados, independente da config do usuario.
        let was_shown = view.read_with(&cx, |this, _| this.show_hidden);
        view.update(&mut cx, |this, _cx| {
            this.show_hidden = false;
            this.rebuild_view();
        });

        // Ctrl+F (local) e digita "doC": o debounce de 350 ms dispara a
        // busca recursiva sem precisar de Enter.
        cx.simulate_keystrokes("ctrl-f");
        view.update(&mut cx, |this, cx| {
            if let Some(ed) = &mut this.editing {
                ed.text = "doC".to_string();
                ed.cursor = ed.text.len();
            }
            this.filter = "doC".to_string();
            this.arm_search_debounce(cx);
        });

        let mut names: Vec<String> = Vec::new();
        for _ in 0..600 {
            cx.executor().advance_clock(Duration::from_millis(50));
            cx.run_until_parked();
            let done = view.read_with(&cx, |this, _| {
                matches!(this.loc, Loc::Search { .. }) && !this.loading && this.entries.len() >= 6
            });
            if done {
                names = view.read_with(&cx, |this, _| {
                    this.view
                        .iter()
                        .map(|&ix| {
                            this.entries[ix]
                                .path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default()
                        })
                        .collect()
                });
                break;
            }
        }
        assert_eq!(
            names,
            ["doc", "doc.txt", "documentos.txt", "meudoc", "meudocx"]
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>(),
            "sem mostrar ocultos: fora .meudoc e .doc-oculto; ordem exato, prefixo, sufixo, meio"
        );

        // Ativando "mostrar ocultos", os ocultos entram na faixa deles,
        // depois dos nao-ocultos, sem nova varredura.
        view.update(&mut cx, |this, _cx| {
            this.show_hidden = true;
            this.rebuild_view();
        });
        let names = view.read_with(&cx, |this, _| {
            this.view
                .iter()
                .map(|&ix| {
                    this.entries[ix]
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
        });
        assert_eq!(
            names,
            [
                "doc",
                "doc.txt",
                "documentos.txt",
                "meudoc",
                ".meudoc",
                "meudocx",
                ".doc-oculto"
            ]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>(),
            "com mostrar ocultos: oculto depois do nao-oculto na faixa, e por ultimo no meio"
        );

        // Restaura a config original do usuario (o teste forca a opcao).
        view.update(&mut cx, |this, _cx| {
            this.show_hidden = was_shown;
            this.rebuild_view();
            let loc = this.loc.clone();
            save_config(this.show_hidden, this.mode, &loc, this.theme_kind);
        });
        let _ = std::fs::remove_dir_all(&base);
    }

    #[gpui::test]
    async fn soft_refresh_merges_without_clearing_selection(cx: &mut TestAppContext) {
        use gpui::{Bounds as GPBounds, WindowBounds, WindowOptions};

        let base = std::env::temp_dir().join(format!("tasma-soft-refresh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("a.txt"), b"12345").unwrap();
        std::fs::write(base.join("b.txt"), b"x").unwrap();

        let outer = base.clone();
        let window = cx
            .update(|cx| {
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(GPBounds::from_corners(
                            point(px(0.0), px(0.0)),
                            point(px(1000.0), px(700.0)),
                        ))),
                        ..Default::default()
                    },
                    move |window, cx| {
                        let view = cx.new(|cx| {
                            MainWindow::new_with_initial(
                                cx,
                                Some(outer.clone()),
                                crate::EmbeddedAssets::default(),
                            )
                        });
                        window.focus(&view.read(cx).focus_handle.clone(), cx);
                        view
                    },
                )
            })
            .await
            .unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        let view = window.root(&mut cx).unwrap();

        for _ in 0..300 {
            let n = view.read_with(&cx, |this, _| this.entries.len());
            if n >= 2 {
                break;
            }
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
        }

        // Seleciona a.txt, depois o arquivo cresce (simula download) e
        // um novo aparece; o soft refresh atualiza no lugar.
        let a_path = base.join("a.txt");
        view.update(&mut cx, |this, _cx| {
            this.selection.select_only(a_path.clone());
        });
        std::fs::write(base.join("a.txt"), b"1234567890").unwrap();
        std::fs::write(base.join("c.txt"), b"novo").unwrap();

        view.update(&mut cx, |this, _cx| {
            this.soft_refresh_current();
        });

        let (has_a, has_c, sel_a, a_len) = view.read_with(&cx, |this, _| {
            let has_a = this.entries.iter().any(|e| e.path == a_path);
            let has_c = this.entries.iter().any(|e| e.path == base.join("c.txt"));
            let sel_a = this.selection.selected.contains(&a_path);
            let a_len = this
                .entries
                .iter()
                .find(|e| e.path == a_path)
                .and_then(|e| e.metadata.map(|m| m.len))
                .unwrap_or_default();
            (has_a, has_c, sel_a, a_len)
        });
        assert!(has_a && has_c, "soft refresh deve mesclar novos sem limpar");
        assert!(sel_a, "selecao deve sobreviver ao soft refresh");
        assert_eq!(
            a_len, 10,
            "metadados do arquivo em download atualizam no lugar"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
