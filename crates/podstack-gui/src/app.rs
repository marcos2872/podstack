// SPDX-License-Identifier: GPL-3.0-or-later
//! Estado central da aplicação GPUI, loop de eventos do backend, atalhos e
//! orquestração entre telas/pattern.

use crate::backend::rpc::{
    BackendCommand, BackendEvent, BackendHandle, Completed, ContainerActionKind,
    ContainerCreateSpec, ErrorInfo, MachineActionKind, MachineCreateSpec, NetworkCreateSpec,
    ResourceKind, TerminalTarget, ToastInfo,
};
use crate::backend::view_models::{
    ApprovalVm, AuditEventVm, ConnectionVm, ContainerInspectVm, ContainerState, ContainerVm,
    FileEntryVm, ImageVm, LogLine, MachineDetailVm, MachinePortVm, MachineVm, NetworkVm, PolicyVm,
    SettingKind, SettingVm, SettingsCategory, StatsVm, VolumeVm,
};
use crate::components::input::{handle_text_key, TextKeyOutcome};
use crate::components::toast::ToastKind;
use crate::filter::{
    AuditFilter, ContainerFilter, ContainerSort, MachineFilter, MachineSort, NetworkFilter,
    SortSpec, UsageFilter,
};
use crate::selection::Selection;
use crate::theme::tokens::{self, Density, Theme, ThemeMode};
use crate::validation::{
    parse_port_mapping, validate_cidr, validate_container_name, validate_image_ref, validate_ipv4,
    validate_linux_user, validate_machine_name, validate_machine_resources, validate_snapshot_name,
    validate_volume_spec, FieldError,
};
use chrono::{DateTime, Duration, Utc};
use gpui::prelude::*;
use gpui::{Context, FocusHandle, KeyDownEvent, Render, ScrollHandle, Window};
use podstack_core::paths::Paths;
use podstack_core::policy::ApprovalDecision;
use podstack_core::PolicyMode;
use rust_i18n::t;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::{Duration as StdDuration, Instant};

/// Tempo do check "Copiado"/"Aplicado" na UI (check temporário).
pub const COPIED_FEEDBACK_TTL_MS: u64 = 1500;
/// TTL do feedback "Aplicado" em Configurações.
pub const APPLIED_FEEDBACK_TTL_MS: u64 = 1500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Home,
    Containers,
    Images,
    Volumes,
    Networks,
    Machines,
    MachineDetail(String),
    Agents,
    Settings,
}

impl Route {
    pub fn nav_index(&self) -> Option<usize> {
        match self {
            Route::Home => Some(1),
            Route::Containers => Some(2),
            Route::Images => Some(3),
            Route::Volumes => Some(4),
            Route::Networks => Some(5),
            Route::Machines | Route::MachineDetail(_) => Some(6),
            Route::Agents => Some(7),
            Route::Settings => None,
        }
    }

    pub fn section_key(&self) -> &'static str {
        match self {
            Route::Home => "Início",
            Route::Containers => "Containers",
            Route::Images => "Imagens",
            Route::Volumes => "Volumes",
            Route::Networks => "Redes",
            Route::Machines | Route::MachineDetail(_) => "Máquinas",
            Route::Agents => "Agentes",
            Route::Settings => "Configurações",
        }
    }

    /// Rotas que dependem de dados/escrita do daemon e ficam indisponíveis offline.
    /// `Home` e `Settings` continuam acessíveis (estado offline e preferências locais).
    pub fn requires_daemon(&self) -> bool {
        !matches!(self, Route::Home | Route::Settings)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorTab {
    Overview,
    Logs,
    Stats,
    Terminal,
    Files,
    Json,
}

impl InspectorTab {
    pub fn all() -> [InspectorTab; 6] {
        [
            InspectorTab::Overview,
            InspectorTab::Logs,
            InspectorTab::Stats,
            InspectorTab::Terminal,
            InspectorTab::Files,
            InspectorTab::Json,
        ]
    }

    pub fn key(self) -> &'static str {
        match self {
            InspectorTab::Overview => "Visão geral",
            InspectorTab::Logs => "Logs",
            InspectorTab::Stats => "Stats",
            InspectorTab::Terminal => "Terminal",
            InspectorTab::Files => "Arquivos",
            InspectorTab::Json => "JSON",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineTab {
    Overview,
    Terminal,
    Files,
    Ports,
    Logs,
}

impl MachineTab {
    pub fn all() -> [MachineTab; 5] {
        [
            MachineTab::Overview,
            MachineTab::Terminal,
            MachineTab::Files,
            MachineTab::Ports,
            MachineTab::Logs,
        ]
    }

    pub fn key(self) -> &'static str {
        match self {
            MachineTab::Overview => "Visão geral",
            MachineTab::Terminal => "Terminal",
            MachineTab::Files => "Arquivos",
            MachineTab::Ports => "Portas",
            MachineTab::Logs => "Logs",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentsTab {
    Connections,
    Audit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelFocus {
    Sidebar,
    List,
    Inspector,
    StatusBar,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DaemonStatus {
    Unknown,
    Online {
        version: String,
        engine_mode: String,
        engine_socket: String,
        engine_reachable: bool,
        engine_version: Option<String>,
    },
    Offline {
        message: String,
        since: DateTime<Utc>,
    },
}

impl DaemonStatus {
    pub fn is_offline(&self) -> bool {
        matches!(self, DaemonStatus::Offline { .. })
    }

    pub fn is_online(&self) -> bool {
        matches!(self, DaemonStatus::Online { .. })
    }
}

#[derive(Clone, Debug)]
pub struct NoticeItem {
    pub method: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecentKind {
    Info,
    Success,
    Warning,
    Danger,
}

#[derive(Clone, Debug)]
pub struct RecentEvent {
    pub at: DateTime<Utc>,
    pub kind: RecentKind,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct ToastItem {
    pub id: u64,
    pub kind: ToastKind,
    pub title: String,
    pub body: Option<String>,
    pub action: Option<ToastAction>,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastAction {
    OpenAgents,
    OpenAudit,
}

#[derive(Clone, Debug)]
pub struct ConfirmState {
    pub action: ConfirmAction,
    pub phrase: Option<String>,
    pub typed: String,
    pub error: Option<FieldError>,
}

#[derive(Clone, Debug)]
pub enum ConfirmAction {
    RemoveContainers {
        ids: Vec<String>,
        names: Vec<String>,
    },
    RemoveImage {
        id: String,
        reference: String,
        in_use: bool,
        used_by: usize,
    },
    RemoveVolume {
        name: String,
    },
    PruneImages {
        count: usize,
        reclaimable: u64,
    },
    PruneVolumes {
        count: usize,
    },
    RemoveNetwork {
        id: String,
        name: String,
        in_use: bool,
        containers: usize,
    },
    DeleteMachine {
        id: String,
        name: String,
    },
    SnapshotRestore {
        machine_id: String,
        machine_name: String,
        snapshot: String,
    },
    SnapshotRemove {
        machine_id: String,
        snapshot: String,
    },
    RevokeAllConnections,
    EnableMcp,
    DisableMcp {
        pending_approvals: usize,
        connections: usize,
    },
    SetPolicyTrusted,
}

impl ConfirmAction {
    pub fn is_destructive(&self) -> bool {
        !matches!(
            self,
            ConfirmAction::EnableMcp | ConfirmAction::RevokeAllConnections
        )
    }
}

#[derive(Clone, Debug, Default)]
pub struct ContainerForm {
    pub image: String,
    pub name: String,
    pub ports: String,
    pub volumes: String,
    pub env: String,
    pub command: String,
    pub workdir: String,
    pub user: String,
    pub restart_policy: String,
    pub cpus: String,
    pub memory_mb: String,
    pub show_more: bool,
    pub error: Option<FieldError>,
    pub error_field: usize,
}

#[derive(Clone, Debug)]
pub struct MachineForm {
    pub name: String,
    pub distro: String,
    pub cpus: String,
    pub memory_gib: String,
    pub disk_gib: String,
    pub user: String,
    pub forward_ssh_agent: bool,
    pub isolated: bool,
    pub cloud_init: String,
    pub show_advanced: bool,
    pub error: Option<FieldError>,
    pub error_field: usize,
}

impl Default for MachineForm {
    fn default() -> Self {
        Self {
            name: String::new(),
            distro: "ubuntu:24.04".to_string(),
            cpus: "2".to_string(),
            memory_gib: "4".to_string(),
            disk_gib: "40".to_string(),
            user: "dev".to_string(),
            forward_ssh_agent: false,
            isolated: false,
            cloud_init: String::new(),
            show_advanced: false,
            error: None,
            error_field: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub enum DialogState {
    NewContainer(ContainerForm),
    PullImage {
        reference: String,
        error: Option<String>,
        busy: bool,
    },
    NewVolume {
        name: String,
        driver: String,
        error: Option<FieldError>,
    },
    NewNetwork {
        name: String,
        driver: String,
        subnet: String,
        gateway: String,
        error: Option<FieldError>,
        error_field: usize,
    },
    NewMachine(MachineForm),
    CreateSnapshot {
        machine_id: String,
        name: String,
        error: Option<FieldError>,
    },
    AddPort {
        machine_id: String,
        host: String,
        guest: String,
        protocol: String,
        lan: bool,
        label: String,
        error: Option<FieldError>,
        error_field: usize,
    },
    CloneMachine {
        machine_id: String,
        source_name: String,
        name: String,
        error: Option<FieldError>,
    },
    EditMachine {
        machine_id: String,
        name: String,
        cpus: String,
        memory_gib: String,
        disk_gib: String,
        error: Option<FieldError>,
        error_field: usize,
    },
    EditSetting {
        key: String,
        label: String,
        value: String,
        kind: SettingKind,
        error: Option<FieldError>,
    },
}

impl DialogState {
    pub fn title_key(&self) -> &'static str {
        match self {
            DialogState::NewContainer(_) => "Novo container",
            DialogState::PullImage { .. } => "Puxar imagem",
            DialogState::NewVolume { .. } => "Criar volume",
            DialogState::NewNetwork { .. } => "Criar rede",
            DialogState::NewMachine(_) => "Criar máquina",
            DialogState::CreateSnapshot { .. } => "Criar snapshot",
            DialogState::AddPort { .. } => "Adicionar porta",
            DialogState::CloneMachine { .. } => "Clonar máquina",
            DialogState::EditMachine { .. } => "Editar recursos",
            DialogState::EditSetting { .. } => "Editar configuração",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusTarget {
    Root,
    Search,
    Palette,
    DialogField(usize),
    ApprovalDeny,
    ApprovalAllow,
    ConfirmCancel,
    ConfirmOk,
    ConfirmPhrase,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextMenuTarget {
    Container(String),
    Image(String),
    Volume(String),
    Network(String),
    Machine(String),
}

#[derive(Clone, Debug)]
pub enum ContextMenuAction {
    ContainerStart(String),
    ContainerStop(String),
    ContainerRestart(String),
    ContainerLogs(String),
    ContainerTerminal(String),
    ContainerJson(String),
    ContainerRemove(String),
    ImageRun(String),
    ImageRemove(String),
    VolumeRemove(String),
    NetworkRemove(String),
    MachineOpen(String),
    MachineStart(String),
    MachineStop(String),
    MachineRestart(String),
    MachineSsh(String),
    MachineClone(String),
    MachineEdit(String),
    MachinePorts(String),
    MachineDelete(String),
}

#[derive(Clone, Debug)]
pub struct OpenMenu {
    pub target: Option<ContextMenuTarget>,
    pub x: f32,
    pub y: f32,
    pub kind: MenuKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
    Context,
    ContainerSort,
    ImageSort,
    MachineSort,
    ProjectFilter,
    AuditClient,
    MachineOverflow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteCommand {
    NewContainer,
    NewMachine,
    PullImage,
    CreateVolume,
    CreateNetwork,
    StartSelected,
    StopSelected,
    RestartSelected,
    OpenLogs,
    OpenTerminal,
    ToggleTheme,
    ToggleSidebar,
    Settings,
    ReviewApproval,
    OpenAgents,
    OpenAudit,
    Navigate(Route),
    FocusContainer(String),
    FocusImage(String),
    FocusMachine(String),
    RemoveSelected,
}

#[derive(Clone, Debug)]
pub struct PaletteEntry {
    pub group: &'static str,
    pub label: String,
    pub hint: String,
    pub command: PaletteCommand,
}

pub struct AppModel {
    pub theme_mode: ThemeMode,
    pub density: Density,
    pub reduced_motion: bool,
    pub locale: String,
    pub backend: BackendHandle,
    pub inflight: HashSet<ResourceKind>,
    pub daemon: DaemonStatus,
    pub last_success: Option<DateTime<Utc>>,
    pub notices: Vec<NoticeItem>,
    pub last_error: Option<ErrorInfo>,
    pub route: Route,
    pub active_panel: PanelFocus,
    pub sidebar_collapsed: bool,
    pub sidebar_auto_compact: bool,
    pub compact_expanded: bool,
    pub inspector_open: bool,
    pub inspector_tab: InspectorTab,
    pub machine_tab: MachineTab,
    pub agents_tab: AgentsTab,
    pub palette_open: bool,
    pub palette_query: String,
    pub palette_index: usize,
    pub open_menu: Option<OpenMenu>,
    pub show_first_run: bool,
    pub show_shortcuts: bool,
    pub announcer_message: String,
    pub containers: Vec<ContainerVm>,
    pub containers_loaded: bool,
    pub images: Vec<ImageVm>,
    pub images_loaded: bool,
    pub volumes: Vec<VolumeVm>,
    pub volumes_loaded: bool,
    pub networks: Vec<NetworkVm>,
    pub networks_loaded: bool,
    pub machines: Vec<MachineVm>,
    pub machines_loaded: bool,
    pub container_sel: Selection,
    pub image_sel: Selection,
    pub volume_sel: Selection,
    pub network_sel: Selection,
    pub machine_sel: Selection,
    pub search_query: String,
    pub container_filter: ContainerFilter,
    pub container_project: Option<String>,
    pub container_sort: SortSpec<ContainerSort>,
    pub image_filter: UsageFilter,
    pub image_sort: SortSpec<crate::filter::ImageSort>,
    pub volume_filter: UsageFilter,
    pub network_filter: NetworkFilter,
    pub machine_filter: MachineFilter,
    pub machine_sort: SortSpec<MachineSort>,
    pub selected_container_id: Option<String>,
    pub container_inspect: Option<ContainerInspectVm>,
    pub container_inspect_error: Option<ErrorInfo>,
    pub container_inspect_loading: bool,
    pub container_logs: Vec<LogLine>,
    pub container_logs_loaded: bool,
    pub container_logs_follow: bool,
    pub container_logs_wrap: bool,
    pub container_logs_timestamps: bool,
    pub container_logs_query: String,
    pub container_stats: Option<StatsVm>,
    pub container_stats_paused: bool,
    pub container_files: Vec<FileEntryVm>,
    pub container_files_path: String,
    pub container_files_loaded: bool,
    pub container_files_error: Option<ErrorInfo>,
    pub copied_key: Option<String>,
    pub pending_container_actions: HashMap<String, String>,
    pub machine_detail: Option<MachineDetailVm>,
    pub machine_detail_id: Option<String>,
    pub machine_logs: Vec<LogLine>,
    pub machine_files: Vec<FileEntryVm>,
    pub machine_files_path: String,
    pub machine_logs_loading: bool,
    pub machine_detail_error: Option<ErrorInfo>,
    pub machine_pending: HashMap<String, String>,
    pub ports_notice_dismissed: HashSet<String>,
    pub policy: PolicyVm,
    pub connections: Vec<ConnectionVm>,
    pub approvals: Vec<ApprovalVm>,
    /// IDs de aprovações já decididas localmente: snapshots atrasados não
    /// podem ressuscitá-las nem reabrir o modal.
    pub decided_approval_ids: HashSet<String>,
    pub audit: Vec<AuditEventVm>,
    pub selected_connection: Option<String>,
    pub selected_audit: Option<String>,
    pub audit_filter: AuditFilter,
    pub audit_client: Option<String>,
    pub audit_follow: bool,
    pub audit_loaded: bool,
    pub approval_dialog_id: Option<String>,
    pub denied_expiry: HashSet<String>,
    pub settings: Vec<SettingVm>,
    pub pending_setting_values: HashMap<String, Value>,
    pub settings_loaded: bool,
    pub settings_fallback: bool,
    pub settings_category: SettingsCategory,
    pub applied_at: Option<(String, Instant)>,
    pub dialog: Option<DialogState>,
    pub confirm: Option<ConfirmState>,
    pub toasts: Vec<ToastItem>,
    pub toast_seq: u64,
    pub recent_events: Vec<RecentEvent>,
    pub root_focus: FocusHandle,
    pub search_focus: FocusHandle,
    pub palette_focus: FocusHandle,
    pub form_focus: Vec<FocusHandle>,
    pub approval_deny_focus: FocusHandle,
    pub approval_allow_focus: FocusHandle,
    pub confirm_cancel_focus: FocusHandle,
    pub confirm_ok_focus: FocusHandle,
    pub confirm_phrase_focus: FocusHandle,
    pub focus_request: Option<FocusTarget>,
    pub last_content_focus: FocusTarget,
    pub viewport_w: f32,
    pub viewport_h: f32,
    pub copied_at: Option<Instant>,
    pub menu_index: usize,
    pub hovered_row: Option<String>,
    pub container_scroll: ScrollHandle,
    pub image_scroll: ScrollHandle,
    pub volume_scroll: ScrollHandle,
    pub network_scroll: ScrollHandle,
    pub machine_scroll: ScrollHandle,
    pub now: DateTime<Utc>,
    pub poll_countdown: u32,
    pub poll_failures: u32,
}

/// Preferências locais da GUI (arquivo `0600` em `$XDG_STATE_HOME/podstack/gui.json`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GuiPrefs {
    pub first_run_done: bool,
    pub density: Option<String>,
    pub reduced_motion: Option<bool>,
    pub theme: Option<String>,
}

pub fn gui_prefs_path() -> std::path::PathBuf {
    Paths::from_env().state_dir.join("gui.json")
}

pub fn load_gui_prefs(path: &Path) -> GuiPrefs {
    let Ok(contents) = fs::read_to_string(path) else {
        return GuiPrefs::default();
    };
    let Ok(value) = serde_json::from_str::<Value>(&contents) else {
        return GuiPrefs::default();
    };
    GuiPrefs {
        first_run_done: value
            .get("firstRunDone")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        density: value
            .get("density")
            .and_then(Value::as_str)
            .map(str::to_string),
        reduced_motion: value.get("reducedMotion").and_then(Value::as_bool),
        theme: value
            .get("theme")
            .and_then(Value::as_str)
            .map(str::to_string),
    }
}

pub fn save_gui_prefs(path: &Path, prefs: &GuiPrefs) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
        }
    }
    let payload = json!({
        "firstRunDone": prefs.first_run_done,
        "density": prefs.density,
        "reducedMotion": prefs.reduced_motion,
        "theme": prefs.theme,
    });
    let bytes = serde_json::to_vec_pretty(&payload).unwrap_or_else(|_| b"{}".to_vec());
    let tmp = path.with_extension("json.tmp");
    {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&bytes)?;
        file.write_all(b"\n")?;
        file.flush()?;
    }
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Comandos de polling de base para cada rota. `AgentsLoad` roda em todas as
/// rotas para detectar aprovações pendentes fora da tela Agentes; em Agents a
/// lista é emitida uma única vez (sem request duplicado).
pub fn base_poll_commands(route: &Route) -> Vec<BackendCommand> {
    let mut commands = vec![BackendCommand::AgentsLoad];
    match route {
        Route::Home => {
            commands.push(BackendCommand::SystemStatus);
            commands.push(BackendCommand::ContainersList);
            commands.push(BackendCommand::MachinesList);
        }
        Route::Containers => commands.push(BackendCommand::ContainersList),
        Route::Images => commands.push(BackendCommand::ImagesList),
        Route::Volumes => commands.push(BackendCommand::VolumesList),
        Route::Networks => commands.push(BackendCommand::NetworksList),
        Route::Machines => commands.push(BackendCommand::MachinesList),
        Route::MachineDetail(id) => commands.push(BackendCommand::MachineDetail { id: id.clone() }),
        Route::Agents | Route::Settings => {}
    }
    commands
}

/// Comandos de recuperação quando um poll de `Containers` chega enquanto o
/// header ainda está offline: pede só `SystemStatus` (que, ao confirmar online,
/// dispara `recovery_commands(false)`). Não reenvia `ContainersList` para não
/// criar loop com engine lento.
pub fn offline_containers_recovery_commands() -> Vec<BackendCommand> {
    vec![BackendCommand::SystemStatus]
}

/// Aplica o ACK de `settings.set` usando o valor exato confirmado pelo daemon
/// (nunca o pendente mais recente). Retorna o valor aplicado e os IDs de
/// aprovações a negar quando o ACK confirma `agent.policy=read-only`.
pub fn apply_settings_ack(
    pending: &mut HashMap<String, Value>,
    key: &str,
    ack_value: Option<&Value>,
    approvals: &mut Vec<ApprovalVm>,
    dialog_id: &mut Option<String>,
) -> (Option<Value>, Vec<String>) {
    let applied = ack_value.cloned().or_else(|| pending.get(key).cloned());
    if applied.is_some() && pending.get(key) == applied.as_ref() {
        pending.remove(key);
    }
    let deny_ids =
        if crate::views::settings_agents::ack_denies_pending_approvals(key, applied.as_ref()) {
            let ids: Vec<String> = approvals
                .iter()
                .map(|approval| approval.id.clone())
                .collect();
            approvals.clear();
            *dialog_id = None;
            ids
        } else {
            Vec::new()
        };
    (applied, deny_ids)
}

/// Remove o valor pendente correspondente quando `ActionError` reporta falha
/// de `settings.set` (o action codifica a chave como `settings.set:<key>`).
pub fn remove_pending_setting_on_error(
    pending: &mut HashMap<String, Value>,
    action: Option<&str>,
) -> Option<String> {
    let key = action?.strip_prefix("settings.set:")?;
    pending.remove(key);
    Some(key.to_string())
}

/// Aplica um snapshot de aprovações filtrando IDs já decididos localmente.
pub fn apply_approvals_snapshot(
    approvals: &mut Vec<ApprovalVm>,
    dialog_id: &mut Option<String>,
    decided: &HashSet<String>,
    incoming: Vec<ApprovalVm>,
) {
    *approvals = incoming
        .into_iter()
        .filter(|approval| !decided.contains(&approval.id))
        .collect();
    if let Some(id) = dialog_id.as_deref() {
        if !approvals.iter().any(|approval| approval.id == id) {
            *dialog_id = None;
        }
    }
}

/// Resultado de `AgentsLoad`: `None` em erro transitório preserva a lista e o
/// modal atuais; `Some(items)` aplica o snapshot filtrando decididas.
pub fn apply_agent_approvals(
    approvals: &mut Vec<ApprovalVm>,
    dialog_id: &mut Option<String>,
    decided: &HashSet<String>,
    incoming: Option<Vec<ApprovalVm>>,
) {
    if let Some(items) = incoming {
        apply_approvals_snapshot(approvals, dialog_id, decided, items);
    }
}

/// Recursos de dados que precisam ser revalidados quando o daemon volta online.
/// `include_status` inclui `SystemStatus` (usado quando o retorno é detectado
/// por um poll de lista e o status real ainda não chegou).
pub fn recovery_commands(include_status: bool) -> Vec<BackendCommand> {
    let mut commands = Vec::new();
    if include_status {
        commands.push(BackendCommand::SystemStatus);
    }
    commands.extend([
        BackendCommand::ContainersList,
        BackendCommand::ImagesList,
        BackendCommand::VolumesList,
        BackendCommand::NetworksList,
        BackendCommand::MachinesList,
        BackendCommand::SettingsLoad,
        BackendCommand::AgentsLoad,
        BackendCommand::AuditQuery {
            since: None,
            actor: None,
            result: None,
        },
    ]);
    commands
}

/// Reserva o recurso do comando no conjunto de requests em voo; `false`
/// impede duplicar um request enquanto o anterior não respondeu.
pub fn reserve_inflight(inflight: &mut HashSet<ResourceKind>, command: &BackendCommand) -> bool {
    inflight.insert(command.resource())
}

/// Mantém o diálogo atual se ainda pendente; caso contrário abre o primeiro
/// pedido destrutivo quando o usuário não está digitando.
pub fn reconcile_approval_dialog(
    approvals: &[ApprovalVm],
    current_dialog_id: Option<&str>,
    typing: bool,
) -> Option<String> {
    if let Some(id) = current_dialog_id {
        if approvals.iter().any(|a| a.id == id) {
            return Some(id.to_string());
        }
    }
    if typing {
        return None;
    }
    approvals
        .first()
        .filter(|a| a.is_destructive())
        .map(|a| a.id.clone())
}

/// Remove o pedido decidido da fila e fecha o diálogo se era o exibido.
pub fn apply_approval_decision(
    approvals: &mut Vec<ApprovalVm>,
    dialog_id: &mut Option<String>,
    decided_id: &str,
) {
    approvals.retain(|a| a.id != decided_id);
    if dialog_id.as_deref() == Some(decided_id) {
        *dialog_id = None;
    }
}

impl AppModel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = choose_initial_locale();
        crate::i18n::set_locale(&locale);
        let prefs = load_gui_prefs(&gui_prefs_path());
        let initial_theme = match prefs.theme.as_deref() {
            Some("light") => ThemeMode::Light,
            Some("dark") => ThemeMode::Dark,
            _ => ThemeMode::System,
        };
        let initial_density = if prefs.density.as_deref() == Some("compact") {
            Density::Compact
        } else {
            Density::Comfortable
        };
        let initial_reduced = prefs.reduced_motion.unwrap_or(false);
        let theme = Theme::resolve(
            initial_theme,
            initial_density,
            initial_reduced,
            window_appearance_dark(window),
        );
        crate::theme::install(cx, theme);
        let (backend, mut rx) = BackendHandle::spawn(Paths::from_env().control_socket);
        let root_focus = cx.focus_handle();
        let search_focus = cx.focus_handle();
        let palette_focus = cx.focus_handle();
        let form_focus = (0..16).map(|_| cx.focus_handle()).collect();
        let mut model = Self {
            theme_mode: initial_theme,
            density: initial_density,
            reduced_motion: initial_reduced,
            locale,
            backend,
            inflight: HashSet::new(),
            daemon: DaemonStatus::Unknown,
            last_success: None,
            notices: Vec::new(),
            last_error: None,
            route: Route::Home,
            active_panel: PanelFocus::List,
            sidebar_collapsed: false,
            sidebar_auto_compact: false,
            compact_expanded: false,
            inspector_open: true,
            inspector_tab: InspectorTab::Overview,
            machine_tab: MachineTab::Overview,
            agents_tab: AgentsTab::Connections,
            palette_open: false,
            palette_query: String::new(),
            palette_index: 0,
            open_menu: None,
            show_first_run: !prefs.first_run_done,
            show_shortcuts: false,
            announcer_message: String::new(),
            containers: Vec::new(),
            containers_loaded: false,
            images: Vec::new(),
            images_loaded: false,
            volumes: Vec::new(),
            volumes_loaded: false,
            networks: Vec::new(),
            networks_loaded: false,
            machines: Vec::new(),
            machines_loaded: false,
            container_sel: Selection::new(),
            image_sel: Selection::new(),
            volume_sel: Selection::new(),
            network_sel: Selection::new(),
            machine_sel: Selection::new(),
            search_query: String::new(),
            container_filter: ContainerFilter::All,
            container_project: None,
            container_sort: SortSpec::default(),
            image_filter: UsageFilter::All,
            image_sort: SortSpec::default(),
            volume_filter: UsageFilter::All,
            network_filter: NetworkFilter::All,
            machine_filter: MachineFilter::All,
            machine_sort: SortSpec::default(),
            selected_container_id: None,
            container_inspect: None,
            container_inspect_error: None,
            container_inspect_loading: false,
            container_logs: Vec::new(),
            container_logs_loaded: false,
            container_logs_follow: true,
            container_logs_wrap: false,
            container_logs_timestamps: true,
            container_logs_query: String::new(),
            container_stats: None,
            container_stats_paused: false,
            container_files: Vec::new(),
            container_files_path: "/".to_string(),
            container_files_loaded: false,
            container_files_error: None,
            copied_key: None,
            pending_container_actions: HashMap::new(),
            machine_detail: None,
            machine_detail_id: None,
            machine_logs: Vec::new(),
            machine_files: Vec::new(),
            machine_files_path: "/".to_string(),
            machine_logs_loading: false,
            machine_detail_error: None,
            machine_pending: HashMap::new(),
            ports_notice_dismissed: HashSet::new(),
            policy: PolicyVm::default(),
            connections: Vec::new(),
            approvals: Vec::new(),
            decided_approval_ids: HashSet::new(),
            audit: Vec::new(),
            selected_connection: None,
            selected_audit: None,
            audit_filter: AuditFilter::All,
            audit_client: None,
            audit_follow: true,
            audit_loaded: false,
            approval_dialog_id: None,
            denied_expiry: HashSet::new(),
            settings: Vec::new(),
            pending_setting_values: HashMap::new(),
            settings_loaded: false,
            settings_fallback: false,
            settings_category: SettingsCategory::General,
            applied_at: None,
            dialog: None,
            confirm: None,
            toasts: Vec::new(),
            toast_seq: 0,
            recent_events: Vec::new(),
            root_focus,
            search_focus,
            palette_focus,
            form_focus,
            approval_deny_focus: cx.focus_handle(),
            approval_allow_focus: cx.focus_handle(),
            confirm_cancel_focus: cx.focus_handle(),
            confirm_ok_focus: cx.focus_handle(),
            confirm_phrase_focus: cx.focus_handle(),
            focus_request: None,
            last_content_focus: FocusTarget::Root,
            viewport_w: 1280.0,
            viewport_h: 800.0,
            copied_at: None,
            menu_index: 0,
            hovered_row: None,
            container_scroll: ScrollHandle::new(),
            image_scroll: ScrollHandle::new(),
            volume_scroll: ScrollHandle::new(),
            network_scroll: ScrollHandle::new(),
            machine_scroll: ScrollHandle::new(),
            now: Utc::now(),
            poll_countdown: 2,
            poll_failures: 0,
        };
        window.focus(&model.root_focus, cx);
        let entity = cx.entity();
        cx.spawn(async move |_weak, cx| {
            while let Some(event) = rx.recv().await {
                let entity = entity.clone();
                cx.update(|app| {
                    entity.update(app, |this, cx| this.on_backend_event(event, cx));
                });
            }
        })
        .detach();
        let entity = cx.entity();
        cx.spawn(async move |_weak, cx| loop {
            cx.background_executor()
                .timer(StdDuration::from_secs(1))
                .await;
            let entity = entity.clone();
            cx.update(|app| {
                entity.update(app, |this, cx| this.on_tick(cx));
            });
        })
        .detach();
        model.refresh_initial();
        model
    }

    pub fn prefs_snapshot(&self) -> GuiPrefs {
        GuiPrefs {
            first_run_done: !self.show_first_run,
            density: Some(match self.density {
                Density::Comfortable => "comfortable".to_string(),
                Density::Compact => "compact".to_string(),
            }),
            reduced_motion: Some(self.reduced_motion),
            theme: Some(match self.theme_mode {
                ThemeMode::System => "system".to_string(),
                ThemeMode::Dark => "dark".to_string(),
                ThemeMode::Light => "light".to_string(),
            }),
        }
    }

    pub fn persist_gui_prefs(&self) {
        let _ = save_gui_prefs(&gui_prefs_path(), &self.prefs_snapshot());
    }

    pub fn dismiss_first_run(&mut self, cx: &mut Context<Self>) {
        self.show_first_run = false;
        self.persist_gui_prefs();
        self.focus_request = Some(self.restore_focus_target());
        cx.notify();
    }

    pub fn restore_focus_target(&self) -> FocusTarget {
        self.last_content_focus
    }

    /// `false` quando o daemon está offline: nenhuma ação de escrita de recursos
    /// pode ser executada (as telas devem ocultar/desabilitar controles).
    pub fn can_write(&self) -> bool {
        !self.daemon.is_offline()
    }

    /// Envia `settings.set` registrando o valor pendente para o toast/Eventos
    /// recentes usarem o rótulo e o valor localizados.
    pub fn send_settings_set(&mut self, key: String, value: Value) {
        self.pending_setting_values
            .insert(key.clone(), value.clone());
        self.send(BackendCommand::SettingsSet { key, value });
    }

    pub fn set_density(&mut self, density: Density, cx: &mut Context<Self>) {
        if self.density == density {
            return;
        }
        self.density = density;
        self.persist_gui_prefs();
        cx.notify();
    }

    pub fn set_reduced_motion(&mut self, reduced: bool, cx: &mut Context<Self>) {
        if self.reduced_motion == reduced {
            return;
        }
        self.reduced_motion = reduced;
        self.persist_gui_prefs();
        cx.notify();
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        self.theme_mode = mode;
        self.persist_gui_prefs();
        if self.settings.iter().any(|s| s.key == "appearance.theme") {
            let value = match mode {
                ThemeMode::Dark => "dark",
                ThemeMode::Light => "light",
                ThemeMode::System => "system",
            };
            self.send_settings_set("appearance.theme".to_string(), json!(value));
        }
        cx.notify();
    }

    pub fn request(&mut self, command: BackendCommand) -> bool {
        let kind = command.resource();
        if !reserve_inflight(&mut self.inflight, &command) {
            return false;
        }
        if !self.backend.send(command) {
            self.inflight.remove(&kind);
            return false;
        }
        true
    }

    pub fn send(&self, command: BackendCommand) {
        let _ = self.backend.send(command);
    }

    pub fn refresh_initial(&mut self) {
        self.request(BackendCommand::SystemStatus);
        self.request(BackendCommand::ContainersList);
        self.request(BackendCommand::ImagesList);
        self.request(BackendCommand::VolumesList);
        self.request(BackendCommand::NetworksList);
        self.request(BackendCommand::MachinesList);
        self.request(BackendCommand::SettingsLoad);
        self.request(BackendCommand::AgentsLoad);
        self.request(BackendCommand::AuditQuery {
            since: None,
            actor: None,
            result: None,
        });
    }

    pub fn refresh_current(&mut self, cx: &mut Context<Self>) {
        match self.route.clone() {
            Route::Home => {
                self.request(BackendCommand::SystemStatus);
                self.request(BackendCommand::ContainersList);
                self.request(BackendCommand::ImagesList);
                self.request(BackendCommand::VolumesList);
                self.request(BackendCommand::NetworksList);
                self.request(BackendCommand::MachinesList);
            }
            Route::Containers => {
                self.request(BackendCommand::ContainersList);
                self.refresh_inspector_data();
            }
            Route::Images => {
                self.request(BackendCommand::ImagesList);
            }
            Route::Volumes => {
                self.request(BackendCommand::VolumesList);
            }
            Route::Networks => {
                self.request(BackendCommand::NetworksList);
            }
            Route::Machines => {
                self.request(BackendCommand::MachinesList);
            }
            Route::MachineDetail(id) => {
                self.request(BackendCommand::MachinesList);
                self.request(BackendCommand::MachineDetail { id: id.clone() });
                self.request(BackendCommand::MachineSnapshots { id: id.clone() });
                self.request(BackendCommand::MachinePorts { id: id.clone() });
                self.request(BackendCommand::MachineLogs { id });
            }
            Route::Agents => {
                self.request(BackendCommand::AgentsLoad);
                if self.agents_tab == AgentsTab::Audit {
                    self.request(BackendCommand::AuditQuery {
                        since: None,
                        actor: self.audit_client.clone(),
                        result: None,
                    });
                }
            }
            Route::Settings => {
                self.request(BackendCommand::SettingsLoad);
                self.request(BackendCommand::AgentsLoad);
            }
        }
        cx.notify();
    }

    pub fn refresh_inspector_data(&mut self) {
        let Some(id) = self.selected_container_id.clone() else {
            return;
        };
        self.request(BackendCommand::ContainerInspect { id: id.clone() });
        match self.inspector_tab {
            InspectorTab::Logs => {
                self.request(BackendCommand::ContainerLogs {
                    id: id.clone(),
                    tail: 500,
                });
            }
            InspectorTab::Stats => {
                if !self.container_stats_paused {
                    let previous = self.container_stats.clone();
                    self.request(BackendCommand::ContainerStats { id, previous });
                }
            }
            InspectorTab::Files => {
                let path = self.container_files_path.clone();
                self.request(BackendCommand::ContainerFiles { id, path });
            }
            _ => {}
        }
    }

    pub fn on_tick(&mut self, cx: &mut Context<Self>) {
        self.now = Utc::now();
        let now = self.now;
        self.toasts
            .retain(|t| t.expires_at.map(|e| e > now).unwrap_or(true));
        if let Some((_, at)) = &self.applied_at {
            if at.elapsed() > StdDuration::from_millis(APPLIED_FEEDBACK_TTL_MS) {
                self.applied_at = None;
            }
        }
        if let Some(at) = self.copied_at {
            if at.elapsed() > StdDuration::from_millis(COPIED_FEEDBACK_TTL_MS) {
                self.copied_key = None;
                self.copied_at = None;
            }
        }
        let expired: Vec<String> = self
            .approvals
            .iter()
            .filter(|a| a.is_expired(now) && !self.denied_expiry.contains(&a.id))
            .map(|a| a.id.clone())
            .collect();
        for id in expired {
            self.denied_expiry.insert(id.clone());
            self.decided_approval_ids.insert(id.clone());
            self.send(BackendCommand::DecideApproval {
                id,
                decision: ApprovalDecision::Deny,
            });
        }
        if self.poll_countdown > 0 {
            self.poll_countdown -= 1;
        }
        if self.poll_countdown == 0 {
            let base = if self.daemon.is_offline() {
                10u32
            } else {
                5u32
            };
            let factor = 2u32.saturating_pow(self.poll_failures.min(3));
            self.poll_countdown = (base * factor).min(60);
            self.poll_refresh();
        }
        cx.notify();
    }

    fn poll_refresh(&mut self) {
        for command in base_poll_commands(&self.route) {
            self.request(command);
        }
        match self.route.clone() {
            Route::Containers => {
                let Some(id) = self.selected_container_id.clone() else {
                    return;
                };
                if self.inspector_tab == InspectorTab::Stats && !self.container_stats_paused {
                    let previous = self.container_stats.clone();
                    self.request(BackendCommand::ContainerStats { id, previous });
                } else if self.inspector_tab == InspectorTab::Logs && self.container_logs_follow {
                    self.request(BackendCommand::ContainerLogs { id, tail: 500 });
                }
            }
            Route::MachineDetail(id) => {
                if self.machine_tab == MachineTab::Logs {
                    self.request(BackendCommand::MachineLogs { id });
                }
            }
            Route::Agents if self.agents_tab == AgentsTab::Audit && self.audit_follow => {
                self.request(BackendCommand::AuditQuery {
                    since: None,
                    actor: self.audit_client.clone(),
                    result: None,
                });
            }
            _ => {}
        }
    }

    pub fn on_backend_event(&mut self, event: BackendEvent, cx: &mut Context<Self>) {
        match event {
            BackendEvent::System {
                daemon_version,
                engine_mode,
                engine_socket,
                engine_reachable,
                engine_version,
                rootful,
                agent_policy,
                agent_running,
            } => {
                self.inflight.remove(&ResourceKind::System);
                let was_offline = self.daemon.is_offline();
                self.daemon = DaemonStatus::Online {
                    version: daemon_version,
                    engine_mode,
                    engine_socket,
                    engine_reachable,
                    engine_version,
                };
                self.policy.rootful = rootful;
                self.policy.server_running = agent_running;
                crate::views::settings_agents::apply_policy_ack(
                    &mut self.policy,
                    policy_from_str(&agent_policy),
                );
                self.last_success = Some(self.now);
                if was_offline {
                    self.poll_failures = 0;
                    self.last_error = None;
                    for command in recovery_commands(false) {
                        self.request(command);
                    }
                }
            }
            BackendEvent::Containers { items } => {
                self.inflight.remove(&ResourceKind::Containers);
                self.containers = items;
                self.containers_loaded = true;
                self.last_success = Some(self.now);
                self.poll_failures = 0;
                if matches!(self.daemon, DaemonStatus::Offline { .. }) {
                    // Ainda offline no header: pede apenas SystemStatus. O ACK
                    // de System marca online e dispara recovery_commands(false),
                    // evitando reenviar ContainersList a cada resposta.
                    self.poll_failures = 0;
                    for command in offline_containers_recovery_commands() {
                        self.request(command);
                    }
                }
                let visible = self.visible_container_ids();
                self.container_sel.retain_existing(&visible);
                if let Some(selected) = self.selected_container_id.clone() {
                    if !self.containers.iter().any(|c| c.id == selected) {
                        self.clear_container_inspector();
                    }
                }
            }
            BackendEvent::ContainerInspect { id, inspect } => {
                self.inflight.remove(&ResourceKind::Inspect);
                if self.selected_container_id.as_deref() == Some(id.as_str()) {
                    self.container_inspect = Some(inspect);
                    self.container_inspect_loading = false;
                    self.container_inspect_error = None;
                }
            }
            BackendEvent::ContainerLogs { id, lines } => {
                self.inflight.remove(&ResourceKind::Logs);
                if self.selected_container_id.as_deref() == Some(id.as_str()) {
                    self.container_logs = lines;
                    self.container_logs_loaded = true;
                }
            }
            BackendEvent::ContainerStats { id, stats } => {
                self.inflight.remove(&ResourceKind::Stats);
                if self.selected_container_id.as_deref() == Some(id.as_str()) {
                    self.container_stats = Some(stats);
                }
            }
            BackendEvent::ContainerFiles { id, path, entries } => {
                self.inflight.remove(&ResourceKind::Files);
                if self.selected_container_id.as_deref() == Some(id.as_str()) {
                    self.container_files = entries;
                    self.container_files_path = path;
                    self.container_files_loaded = true;
                    self.container_files_error = None;
                }
            }
            BackendEvent::Images { items } => {
                self.inflight.remove(&ResourceKind::Images);
                self.images = items;
                self.images_loaded = true;
                self.last_success = Some(self.now);
                let valid = self.visible_image_ids();
                self.image_sel.retain_existing(&valid);
            }
            BackendEvent::Volumes { items } => {
                self.inflight.remove(&ResourceKind::Volumes);
                self.volumes = items;
                self.volumes_loaded = true;
                self.last_success = Some(self.now);
                let valid = self.visible_volume_ids();
                self.volume_sel.retain_existing(&valid);
            }
            BackendEvent::Networks { items } => {
                self.inflight.remove(&ResourceKind::Networks);
                self.networks = items;
                self.networks_loaded = true;
                self.last_success = Some(self.now);
                let valid = self.visible_network_ids();
                self.network_sel.retain_existing(&valid);
            }
            BackendEvent::Machines { items } => {
                self.inflight.remove(&ResourceKind::Machines);
                self.machines = items;
                self.machines_loaded = true;
                self.last_success = Some(self.now);
                let valid = self.visible_machine_ids();
                self.machine_sel.retain_existing(&valid);
            }
            BackendEvent::MachineDetail { id, detail } => {
                self.inflight.remove(&ResourceKind::MachineDetail);
                if self.machine_detail_id.as_deref() == Some(id.as_str())
                    || matches!(&self.route, Route::MachineDetail(route_id) if route_id == &id)
                {
                    self.machine_detail = Some(*detail);
                    self.machine_detail_error = None;
                }
            }
            BackendEvent::MachineLogs { id, lines } => {
                self.inflight.remove(&ResourceKind::MachineLogs);
                if self.machine_detail_id.as_deref() == Some(id.as_str())
                    || matches!(&self.route, Route::MachineDetail(route_id) if route_id == &id)
                {
                    self.machine_logs = lines;
                    self.machine_logs_loading = false;
                }
            }
            BackendEvent::MachineSnapshots { id, snapshots } => {
                self.inflight.remove(&ResourceKind::MachineSnapshots);
                if let Some(detail) = self.machine_detail.as_mut() {
                    if detail.machine.effective_id() == id {
                        detail.snapshots = snapshots;
                    }
                }
            }
            BackendEvent::MachinePorts { id, ports } => {
                self.inflight.remove(&ResourceKind::MachinePorts);
                if let Some(detail) = self.machine_detail.as_mut() {
                    if detail.machine.effective_id() == id {
                        detail.ports = ports;
                    }
                }
            }
            BackendEvent::MachineFiles { id, path, entries } => {
                self.inflight.remove(&ResourceKind::Files);
                if matches!(&self.route, Route::MachineDetail(route_id) if route_id == &id) {
                    self.machine_files = entries;
                    self.machine_files_path = path;
                }
            }
            BackendEvent::Settings {
                settings,
                local_fallback,
            } => {
                self.inflight.remove(&ResourceKind::Settings);
                self.settings = settings;
                self.settings_loaded = true;
                self.settings_fallback = local_fallback;
                self.sync_from_settings();
                self.last_success = Some(self.now);
            }
            BackendEvent::Agent {
                policy,
                connections,
                approvals,
            } => {
                self.inflight.remove(&ResourceKind::Agents);
                self.inflight.remove(&ResourceKind::Connections);
                self.inflight.remove(&ResourceKind::Approvals);
                self.policy = policy;
                self.connections = connections;
                apply_agent_approvals(
                    &mut self.approvals,
                    &mut self.approval_dialog_id,
                    &self.decided_approval_ids,
                    approvals,
                );
                self.after_approvals_changed(cx);
            }
            BackendEvent::Connections { items } => {
                self.inflight.remove(&ResourceKind::Connections);
                self.connections = items;
                if let Some(sel) = self.selected_connection.clone() {
                    if !self.connections.iter().any(|c| c.id == sel) {
                        self.selected_connection = None;
                    }
                }
            }
            BackendEvent::Approvals { items } => {
                self.inflight.remove(&ResourceKind::Approvals);
                apply_approvals_snapshot(
                    &mut self.approvals,
                    &mut self.approval_dialog_id,
                    &self.decided_approval_ids,
                    items,
                );
                self.after_approvals_changed(cx);
            }
            BackendEvent::Audit { events } => {
                self.inflight.remove(&ResourceKind::Audit);
                self.audit = events;
                self.audit_loaded = true;
            }
            BackendEvent::ApprovalDecided { id, decision } => {
                self.inflight.remove(&ResourceKind::Approvals);
                self.decided_approval_ids.insert(id.clone());
                let had_dialog = self.approval_dialog_id.as_deref() == Some(id.as_str());
                apply_approval_decision(&mut self.approvals, &mut self.approval_dialog_id, &id);
                if had_dialog && self.approval_dialog_id.is_none() {
                    self.focus_request = Some(self.restore_focus_target());
                }
                if decision == ApprovalDecision::Deny {
                    self.announce(t!("Ação de agente negada").to_string());
                } else {
                    self.announce(t!("Ação de agente permitida").to_string());
                }
                self.request(BackendCommand::ApprovalsLoad);
                self.request(BackendCommand::ConnectionsLoad);
                self.request(BackendCommand::AuditQuery {
                    since: None,
                    actor: None,
                    result: None,
                });
            }
            BackendEvent::Completed(done) => {
                self.on_completed(done, cx);
            }
            BackendEvent::Toast(ToastInfo { kind, title, body }) => {
                self.push_toast(kind, title, body, None);
            }
            BackendEvent::MethodUnavailable { resource, method } => {
                self.inflight.remove(&resource);
                if !self.notices.iter().any(|n| n.method == method) {
                    self.notices.push(NoticeItem {
                        method: method.clone(),
                    });
                    self.add_recent(
                        RecentKind::Warning,
                        t!(
                            "Recurso indisponível neste daemon: %{method}",
                            method = method
                        )
                        .to_string(),
                    );
                }
            }
            BackendEvent::Offline { resource, message } => {
                self.inflight.remove(&resource);
                self.poll_failures = self.poll_failures.saturating_add(1);
                let was_online = !self.daemon.is_offline();
                let safe = crate::i18n::safe_message(&message);
                self.daemon = DaemonStatus::Offline {
                    message: safe.clone(),
                    since: self.now,
                };
                if was_online {
                    self.add_recent(RecentKind::Danger, t!("Daemon indisponível").to_string());
                    self.announce(t!("Daemon offline").to_string());
                }
                self.enter_offline_safe_state(cx);
            }
            BackendEvent::ActionError {
                resource,
                action,
                error,
            } => {
                self.inflight.remove(&resource);
                if error.is_offline() {
                    let safe = crate::i18n::safe_message(&error.message);
                    self.daemon = DaemonStatus::Offline {
                        message: safe,
                        since: self.now,
                    };
                    self.enter_offline_safe_state(cx);
                }
                if let Some(action) = action.as_deref() {
                    remove_pending_setting_on_error(&mut self.pending_setting_values, Some(action));
                    match action {
                        "container.start" | "container.stop" | "container.restart"
                        | "container.pause" | "container.unpause" => {
                            self.pending_container_actions.clear();
                        }
                        "machine.start" | "machine.stop" | "machine.restart" => {
                            self.machine_pending.clear();
                        }
                        _ => {}
                    }
                }
                if error.is_unavailable() && !self.notices.iter().any(|n| n.method == error.method)
                {
                    self.notices.push(NoticeItem {
                        method: error.method.clone(),
                    });
                }
                let title = crate::i18n::error_title_for(&error);
                let safe_body = crate::i18n::safe_message(&error.message);
                let safe_error = ErrorInfo {
                    message: safe_body.clone(),
                    remediation: error
                        .remediation
                        .clone()
                        .map(|r| crate::i18n::safe_message(&r)),
                    ..error
                };
                if action.as_deref() == Some("image.pull") {
                    apply_pull_error(&mut self.dialog, &safe_body);
                }
                self.add_recent(RecentKind::Danger, title.clone());
                self.push_toast(ToastKind::Danger, title, Some(safe_body), None);
                self.last_error = Some(safe_error);
            }
        }
        cx.notify();
    }

    fn on_completed(&mut self, done: Completed, cx: &mut Context<Self>) {
        self.inflight.remove(&done.resource);
        self.pending_container_actions.clear();
        self.machine_pending.clear();
        let mut deny_approval_ids: Vec<String> = Vec::new();
        let applied_value = if done.action == "settings.set" {
            let (value, denied) = apply_settings_ack(
                &mut self.pending_setting_values,
                &done.target,
                done.value.as_ref(),
                &mut self.approvals,
                &mut self.approval_dialog_id,
            );
            deny_approval_ids = denied;
            value
        } else {
            None
        };
        for id in &deny_approval_ids {
            self.decided_approval_ids.insert(id.clone());
            self.send(BackendCommand::DecideApproval {
                id: id.clone(),
                decision: ApprovalDecision::Deny,
            });
        }
        let (kind, title) = if done.action == "settings.set" {
            (
                ToastKind::Success,
                crate::i18n::setting_applied_text(&done.target, applied_value.as_ref()),
            )
        } else {
            crate::i18n::completion_text(&done.action, &done.target)
        };
        self.add_recent(
            if kind == ToastKind::Danger {
                RecentKind::Danger
            } else {
                RecentKind::Success
            },
            title.clone(),
        );
        self.push_toast(kind, title, None, None);
        match done.resource {
            ResourceKind::Containers => {
                self.request(BackendCommand::ContainersList);
                self.refresh_inspector_data();
                if done.action == "container.create" {
                    self.dialog = None;
                }
            }
            ResourceKind::Images => {
                self.request(BackendCommand::ImagesList);
                match done.action.as_str() {
                    "image.pull" => self.dialog = None,
                    "image.remove" => self.image_sel.clear(),
                    _ => {}
                }
            }
            ResourceKind::Volumes => {
                self.request(BackendCommand::VolumesList);
                match done.action.as_str() {
                    "volume.create" => self.dialog = None,
                    "volume.remove" => self.volume_sel.clear(),
                    _ => {}
                }
            }
            ResourceKind::Networks => {
                self.request(BackendCommand::NetworksList);
                match done.action.as_str() {
                    "network.create" => self.dialog = None,
                    "network.remove" => self.network_sel.clear(),
                    _ => {}
                }
            }
            ResourceKind::Machines => {
                self.request(BackendCommand::MachinesList);
                match done.action.as_str() {
                    "machine.create" => self.dialog = None,
                    "machine.delete" => {
                        if let Route::MachineDetail(id) = self.route.clone() {
                            if id == done.target {
                                self.navigate(Route::Machines, cx);
                            }
                        }
                    }
                    _ => {}
                }
            }
            ResourceKind::MachineDetail => {
                if let Route::MachineDetail(id) = self.route.clone() {
                    self.request(BackendCommand::MachineDetail { id: id.clone() });
                    self.request(BackendCommand::MachineSnapshots { id: id.clone() });
                    self.request(BackendCommand::MachinePorts { id });
                }
                match done.action.as_str() {
                    "snapshot.create" | "snapshot.remove" => self.dialog = None,
                    _ => {}
                }
            }
            ResourceKind::Connections => {
                self.request(BackendCommand::ConnectionsLoad);
                if done.action == "connection.revokeAll" {
                    self.selected_connection = None;
                }
            }
            ResourceKind::Settings => {
                self.applied_at = Some((done.target.clone(), Instant::now()));
                // O ACK de `settings.set` (com o valor exato confirmado pelo
                // daemon) já negou as pendências em `apply_settings_ack`.
                self.request(BackendCommand::SettingsLoad);
                self.request(BackendCommand::AgentsLoad);
            }
            _ => {}
        }
        cx.notify();
    }

    /// Estado seguro ao perder o daemon: fecha modais/menus de escrita, limpa
    /// seleções/inspetor e volta para a Home (única rota sem controles de escrita).
    pub fn enter_offline_safe_state(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        self.confirm = None;
        self.open_menu = None;
        self.clear_selections();
        // Descarta dados/avisos do daemon que podem estar stale; a recuperação
        // (`recovery_commands`) revalida tudo quando o status voltar online.
        self.containers.clear();
        self.containers_loaded = false;
        self.images.clear();
        self.images_loaded = false;
        self.volumes.clear();
        self.volumes_loaded = false;
        self.networks.clear();
        self.networks_loaded = false;
        self.machines.clear();
        self.machines_loaded = false;
        self.approvals.clear();
        self.approval_dialog_id = None;
        self.connections.clear();
        self.last_error = None;
        self.container_inspect = None;
        self.container_inspect_error = None;
        self.container_inspect_loading = false;
        self.container_logs.clear();
        self.container_logs_loaded = false;
        self.container_stats = None;
        self.container_files.clear();
        self.container_files_loaded = false;
        if self.route.requires_daemon() {
            self.route = Route::Home;
            self.machine_detail = None;
            self.machine_detail_id = None;
            self.machine_logs.clear();
            self.machine_files.clear();
            self.machine_logs_loading = false;
            self.machine_detail_error = None;
            self.active_panel = PanelFocus::List;
            self.focus_request = Some(FocusTarget::Root);
        }
        cx.notify();
    }

    fn after_approvals_changed(&mut self, cx: &mut Context<Self>) {
        let typing = self.dialog.is_some() || self.palette_open || !self.search_query.is_empty();
        let previous = self.approval_dialog_id.clone();
        let next = reconcile_approval_dialog(&self.approvals, previous.as_deref(), typing);
        if next != previous {
            self.approval_dialog_id = next;
            if let Some(first) = self
                .approval_dialog_id
                .as_ref()
                .and_then(|id| self.approvals.iter().find(|a| &a.id == id))
                .cloned()
            {
                // O modal de aprovação é a camada superior: fecha a folha F1 se aberta.
                self.show_shortcuts = false;
                self.focus_request = Some(FocusTarget::ApprovalDeny);
                self.announce(
                    t!("Aprovação pendente: %{title}", title = first.title()).to_string(),
                );
            }
        }
        if let Some(sel) = &self.selected_connection {
            if !self.connections.iter().any(|c| c.id == *sel) {
                self.selected_connection = None;
            }
        }
        cx.notify();
    }

    fn sync_from_settings(&mut self) {
        for setting in &self.settings {
            match setting.key.as_str() {
                "appearance.theme" => {
                    if let Some(value) = setting.value.as_str() {
                        let next = match value {
                            "light" => ThemeMode::Light,
                            "dark" => ThemeMode::Dark,
                            _ => ThemeMode::System,
                        };
                        self.theme_mode = next;
                    }
                }
                "general.language" => {
                    if let Some(value) = setting.value.as_str() {
                        if value != self.locale {
                            self.locale = value.to_string();
                            crate::i18n::set_locale(value);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if self.daemon.is_offline() && route.requires_daemon() {
            // Offline é estado seguro: não abre rotas com controles de escrita.
            self.announce(t!("Recursos indisponíveis").to_string());
            cx.notify();
            return;
        }
        if let Route::MachineDetail(id) = &route {
            self.machine_detail_id = Some(id.clone());
            self.machine_detail = None;
            self.machine_logs.clear();
            self.machine_files.clear();
            self.machine_files_path = "/".to_string();
            self.machine_tab = MachineTab::Overview;
            self.machine_logs_loading = false;
            self.machine_detail_error = None;
            self.request(BackendCommand::MachineDetail { id: id.clone() });
            self.request(BackendCommand::MachineSnapshots { id: id.clone() });
            self.request(BackendCommand::MachinePorts { id: id.clone() });
            self.request(BackendCommand::MachineLogs { id: id.clone() });
        }
        let route_changed = self.route != route;
        if route_changed {
            self.search_query.clear();
            self.open_menu = None;
            // Reseta o scroll das listas para não herdar offset cortado da rota anterior.
            match route {
                Route::Containers => self.container_scroll.scroll_to_item(0),
                Route::Images => self.image_scroll.scroll_to_item(0),
                Route::Volumes => self.volume_scroll.scroll_to_item(0),
                Route::Networks => self.network_scroll.scroll_to_item(0),
                Route::Machines => self.machine_scroll.scroll_to_item(0),
                _ => {}
            }
        }
        self.route = route;
        self.clear_selections();
        self.selected_connection = None;
        self.selected_audit = None;
        if !matches!(self.route, Route::MachineDetail(_)) {
            self.machine_detail = None;
            self.machine_detail_id = None;
            self.machine_logs.clear();
            self.machine_files.clear();
            self.machine_logs_loading = false;
            self.machine_detail_error = None;
        }
        match &self.route {
            Route::Agents => {
                self.request(BackendCommand::AgentsLoad);
                if self.agents_tab == AgentsTab::Audit {
                    self.request(BackendCommand::AuditQuery {
                        since: None,
                        actor: self.audit_client.clone(),
                        result: None,
                    });
                }
            }
            Route::Settings => {
                self.request(BackendCommand::SettingsLoad);
                self.request(BackendCommand::AgentsLoad);
            }
            _ => {}
        }
        self.active_panel = PanelFocus::List;
        self.focus_request = Some(FocusTarget::Root);
        cx.notify();
    }

    pub fn on_search_changed(&mut self, cx: &mut Context<Self>) {
        self.clear_selections();
        self.open_menu = None;
        cx.notify();
    }

    /// Limpa seleção e todo o estado do inspetor de container (evita inspetor
    /// obsoleto após troca de rota/tema/filtro).
    pub fn clear_container_inspector(&mut self) {
        self.selected_container_id = None;
        self.container_inspect = None;
        self.container_inspect_error = None;
        self.container_inspect_loading = false;
        self.container_logs.clear();
        self.container_logs_loaded = false;
        self.container_stats = None;
        self.container_files.clear();
        self.container_files_loaded = false;
        self.container_files_error = None;
        self.container_files_path = "/".to_string();
        self.inflight.remove(&ResourceKind::Inspect);
        self.inflight.remove(&ResourceKind::Logs);
        self.inflight.remove(&ResourceKind::Stats);
        self.inflight.remove(&ResourceKind::Files);
    }

    fn clear_selections(&mut self) {
        self.container_sel.clear();
        self.image_sel.clear();
        self.volume_sel.clear();
        self.network_sel.clear();
        self.machine_sel.clear();
        self.clear_container_inspector();
    }

    pub fn visible_container_ids(&self) -> Vec<String> {
        crate::filter::filter_containers(
            &self.containers,
            &self.search_query,
            self.container_filter,
            self.container_project.as_deref(),
            self.container_sort.key,
            self.container_sort.order,
        )
        .into_iter()
        .map(|c| c.id.clone())
        .collect()
    }

    pub fn visible_image_ids(&self) -> Vec<String> {
        crate::filter::filter_images(
            &self.images,
            &self.search_query,
            self.image_filter,
            self.image_sort.key,
            self.image_sort.order,
        )
        .into_iter()
        .map(|i| i.id.clone())
        .collect()
    }

    pub fn visible_volume_ids(&self) -> Vec<String> {
        crate::filter::filter_volumes(&self.volumes, &self.search_query, self.volume_filter)
            .into_iter()
            .map(|v| v.name.clone())
            .collect()
    }

    pub fn visible_network_ids(&self) -> Vec<String> {
        crate::filter::filter_networks(&self.networks, &self.search_query, self.network_filter)
            .into_iter()
            .map(|n| n.id.clone())
            .collect()
    }

    pub fn visible_machine_ids(&self) -> Vec<String> {
        crate::filter::filter_machines(
            &self.machines,
            &self.search_query,
            self.machine_filter,
            self.machine_sort.key,
            self.machine_sort.order,
        )
        .into_iter()
        .map(|m| m.effective_id().to_string())
        .collect()
    }

    pub fn select_container(
        &mut self,
        id: &str,
        index: usize,
        ctrl: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.can_write() {
            return;
        }
        let visible = self.visible_container_ids();
        self.container_sel.click(id, index, &visible, ctrl, shift);
        self.selected_container_id = Some(id.to_string());
        self.inspector_open = true;
        self.container_inspect = None;
        self.container_inspect_error = None;
        self.container_inspect_loading = true;
        self.container_logs.clear();
        self.container_logs_loaded = false;
        self.container_stats = None;
        self.container_files.clear();
        self.container_files_loaded = false;
        self.container_files_path = "/".to_string();
        self.inflight.remove(&ResourceKind::Inspect);
        self.inflight.remove(&ResourceKind::Logs);
        self.inflight.remove(&ResourceKind::Stats);
        self.inflight.remove(&ResourceKind::Files);
        self.refresh_inspector_data();
        self.announce_selection();
        cx.notify();
    }

    pub fn set_inspector_tab(&mut self, tab: InspectorTab, cx: &mut Context<Self>) {
        if self.inspector_tab == tab {
            return;
        }
        self.inspector_tab = tab;
        let Some(id) = self.selected_container_id.clone() else {
            return;
        };
        match tab {
            InspectorTab::Overview | InspectorTab::Json => {
                if self.container_inspect.is_none() {
                    self.request(BackendCommand::ContainerInspect { id });
                }
            }
            InspectorTab::Logs => {
                self.container_logs_loaded = false;
                self.inflight.remove(&ResourceKind::Logs);
                self.request(BackendCommand::ContainerLogs {
                    id: id.clone(),
                    tail: 500,
                });
                self.announce(t!("Logs conectados: %{id}", id = id).to_string());
            }
            InspectorTab::Stats => {
                self.inflight.remove(&ResourceKind::Stats);
                let previous = self.container_stats.clone();
                self.request(BackendCommand::ContainerStats { id, previous });
            }
            InspectorTab::Files => {
                self.inflight.remove(&ResourceKind::Files);
                let path = self.container_files_path.clone();
                self.request(BackendCommand::ContainerFiles { id, path });
            }
            InspectorTab::Terminal => {}
        }
        cx.notify();
    }

    pub fn announce(&mut self, message: String) {
        self.announcer_message = message;
    }

    fn current_selection_len(&self) -> usize {
        match self.route {
            Route::Containers => self.container_sel.len(),
            Route::Images => self.image_sel.len(),
            Route::Volumes => self.volume_sel.len(),
            Route::Networks => self.network_sel.len(),
            Route::Machines => self.machine_sel.len(),
            _ => 0,
        }
    }

    fn has_inspector_selection(&self) -> bool {
        match self.route {
            Route::Containers => self.selected_container_id.is_some(),
            Route::Images => !self.image_sel.is_empty(),
            Route::Volumes => !self.volume_sel.is_empty(),
            Route::Networks => !self.network_sel.is_empty(),
            _ => false,
        }
    }

    fn announce_selection(&mut self) {
        let n = self.current_selection_len();
        let message = match n {
            0 => t!("Seleção limpa").to_string(),
            1 => t!("1 recurso selecionado").to_string(),
            other => t!("%{count} recursos selecionados", count = other).to_string(),
        };
        self.announce(message);
    }

    pub fn container_action(
        &mut self,
        id: String,
        name: String,
        action: ContainerActionKind,
        cx: &mut Context<Self>,
    ) {
        if !self.can_write() {
            return;
        }
        let label = match action {
            ContainerActionKind::Start => t!("Iniciando…").to_string(),
            ContainerActionKind::Stop => t!("Parando…").to_string(),
            ContainerActionKind::Restart => t!("Reiniciando…").to_string(),
            ContainerActionKind::Pause => t!("Pausando…").to_string(),
            ContainerActionKind::Unpause => t!("Retomando…").to_string(),
        };
        self.pending_container_actions.insert(id.clone(), label);
        if let Some(c) = self.containers.iter_mut().find(|c| c.id == id) {
            c.state = match action {
                ContainerActionKind::Start => ContainerState::Starting,
                ContainerActionKind::Stop => ContainerState::Stopping,
                ContainerActionKind::Restart => ContainerState::Restarting,
                ContainerActionKind::Pause => ContainerState::Paused,
                ContainerActionKind::Unpause => ContainerState::Running,
            };
        }
        self.send(BackendCommand::ContainerAction { id, name, action });
        cx.notify();
    }

    pub fn batch_container_action(&mut self, action: ContainerActionKind, cx: &mut Context<Self>) {
        if !self.can_write() {
            return;
        }
        let visible = self.visible_container_ids();
        let selected = self.container_sel.selected_ids(&visible);
        for id in selected {
            let name = self
                .containers
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.name.clone())
                .unwrap_or_else(|| id.clone());
            self.pending_container_actions
                .insert(id.clone(), t!("Aguarde…").to_string());
            self.send(BackendCommand::ContainerAction { id, name, action });
        }
        cx.notify();
    }

    pub fn open_confirm(&mut self, action: ConfirmAction, cx: &mut Context<Self>) {
        if pending_confirm_requires_daemon(&action) && !self.can_write() {
            self.announce(t!("Recursos indisponíveis").to_string());
            cx.notify();
            return;
        }
        let phrase = confirm_phrase_for(&action);
        self.confirm = Some(ConfirmState {
            action,
            phrase,
            typed: String::new(),
            error: None,
        });
        self.focus_request = Some(
            if self
                .confirm
                .as_ref()
                .and_then(|c| c.phrase.as_ref())
                .is_some()
            {
                FocusTarget::ConfirmPhrase
            } else {
                FocusTarget::ConfirmCancel
            },
        );
        cx.notify();
    }

    pub fn close_confirm(&mut self, cx: &mut Context<Self>) {
        self.confirm = None;
        self.focus_request = Some(self.restore_focus_target());
        cx.notify();
    }

    pub fn confirm_execute(&mut self, cx: &mut Context<Self>) {
        let Some(confirm) = self.confirm.clone() else {
            return;
        };
        if let Some(phrase) = &confirm.phrase {
            if confirm.typed.trim() != phrase {
                if let Some(state) = self.confirm.as_mut() {
                    state.error = Some(FieldError::PhraseMismatch);
                }
                cx.notify();
                return;
            }
        }
        match confirm.action {
            ConfirmAction::RemoveContainers { ids, .. } => {
                self.send(BackendCommand::RemoveContainers {
                    ids,
                    volumes: false,
                });
                self.clear_container_inspector();
            }
            ConfirmAction::RemoveImage {
                id,
                reference,
                in_use,
                ..
            } => {
                self.send(BackendCommand::RemoveImage {
                    id,
                    reference,
                    force: in_use,
                });
            }
            ConfirmAction::RemoveVolume { name } => {
                self.send(BackendCommand::RemoveVolume { name });
            }
            ConfirmAction::PruneImages { .. } => {
                self.send(BackendCommand::PruneImages);
            }
            ConfirmAction::PruneVolumes { .. } => {
                self.send(BackendCommand::PruneVolumes);
            }
            ConfirmAction::RemoveNetwork { id, name, .. } => {
                self.send(BackendCommand::RemoveNetwork { id, name });
            }
            ConfirmAction::DeleteMachine { id, name } => {
                self.send(BackendCommand::DeleteMachine { id, name });
            }
            ConfirmAction::SnapshotRestore {
                machine_id,
                machine_name,
                snapshot,
            } => {
                self.send(BackendCommand::SnapshotRestore {
                    id: machine_id,
                    name: machine_name,
                    snapshot,
                });
            }
            ConfirmAction::SnapshotRemove {
                machine_id,
                snapshot,
            } => {
                self.send(BackendCommand::SnapshotRemove {
                    id: machine_id,
                    snapshot,
                });
            }
            ConfirmAction::RevokeAllConnections => {
                self.send(BackendCommand::RevokeAllConnections);
            }
            ConfirmAction::EnableMcp => {
                self.send_settings_set("agent.mcp.enabled".to_string(), json!(true));
            }
            ConfirmAction::DisableMcp { .. } => {
                self.send_settings_set("agent.mcp.enabled".to_string(), json!(false));
                for approval in self.approvals.clone() {
                    self.decided_approval_ids.insert(approval.id.clone());
                    self.send(BackendCommand::DecideApproval {
                        id: approval.id,
                        decision: ApprovalDecision::Deny,
                    });
                }
            }
            ConfirmAction::SetPolicyTrusted => {
                self.send_settings_set("agent.policy".to_string(), json!("trusted"));
            }
        }
        self.confirm = None;
        self.focus_request = Some(self.restore_focus_target());
        cx.notify();
    }

    pub fn open_dialog(&mut self, dialog: DialogState, cx: &mut Context<Self>) {
        if pending_dialog_requires_daemon(&dialog) && !self.can_write() {
            self.announce(t!("Recursos indisponíveis").to_string());
            cx.notify();
            return;
        }
        self.dialog = Some(dialog);
        self.focus_request = Some(FocusTarget::DialogField(0));
        cx.notify();
    }

    pub fn close_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        self.focus_request = Some(self.restore_focus_target());
        cx.notify();
    }

    pub fn dialog_string_mut(&mut self, field: usize) -> Option<&mut String> {
        match self.dialog.as_mut()? {
            DialogState::NewContainer(f) => match field {
                0 => Some(&mut f.image),
                1 => Some(&mut f.name),
                2 => Some(&mut f.ports),
                3 => Some(&mut f.volumes),
                4 => Some(&mut f.env),
                5 => Some(&mut f.command),
                6 => Some(&mut f.workdir),
                7 => Some(&mut f.user),
                8 => Some(&mut f.restart_policy),
                9 => Some(&mut f.cpus),
                10 => Some(&mut f.memory_mb),
                _ => None,
            },
            DialogState::PullImage { reference, .. } => (field == 0).then_some(reference),
            DialogState::NewVolume { name, .. } => (field == 0).then_some(name),
            DialogState::NewNetwork {
                name,
                driver,
                subnet,
                gateway,
                ..
            } => match field {
                0 => Some(name),
                1 => Some(driver),
                2 => Some(subnet),
                3 => Some(gateway),
                _ => None,
            },
            DialogState::NewMachine(f) => match field {
                0 => Some(&mut f.name),
                1 => Some(&mut f.distro),
                2 => Some(&mut f.cpus),
                3 => Some(&mut f.memory_gib),
                4 => Some(&mut f.disk_gib),
                5 => Some(&mut f.user),
                6 => Some(&mut f.cloud_init),
                _ => None,
            },
            DialogState::CreateSnapshot { name, .. } => (field == 0).then_some(name),
            DialogState::AddPort {
                host,
                guest,
                protocol,
                label,
                ..
            } => match field {
                0 => Some(host),
                1 => Some(guest),
                2 => Some(protocol),
                3 => Some(label),
                _ => None,
            },
            DialogState::CloneMachine { name, .. } => (field == 0).then_some(name),
            DialogState::EditMachine {
                cpus,
                memory_gib,
                disk_gib,
                ..
            } => match field {
                0 => Some(cpus),
                1 => Some(memory_gib),
                2 => Some(disk_gib),
                _ => None,
            },
            DialogState::EditSetting { value, .. } => (field == 0).then_some(value),
        }
    }

    pub fn on_dialog_key(
        &mut self,
        field: usize,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let outcome = match self.dialog_string_mut(field) {
            Some(value) => handle_text_key(event, value, cx),
            None => TextKeyOutcome::Ignored,
        };
        match outcome {
            TextKeyOutcome::Edited => {
                if let Some(dialog) = self.dialog.as_mut() {
                    match dialog {
                        DialogState::NewContainer(f) => f.error = None,
                        DialogState::PullImage { error, .. } => *error = None,
                        DialogState::NewVolume { error, .. } => *error = None,
                        DialogState::NewNetwork { error, .. } => *error = None,
                        DialogState::NewMachine(f) => f.error = None,
                        DialogState::CreateSnapshot { error, .. } => *error = None,
                        DialogState::AddPort { error, .. } => *error = None,
                        DialogState::CloneMachine { error, .. } => *error = None,
                        DialogState::EditMachine { error, .. } => *error = None,
                        DialogState::EditSetting { error, .. } => *error = None,
                    }
                }
                cx.notify();
            }
            TextKeyOutcome::Submit => self.submit_dialog(window, cx),
            TextKeyOutcome::Cancel => self.close_dialog(cx),
            TextKeyOutcome::Ignored => {}
        }
    }

    pub fn submit_dialog(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.dialog.clone() else {
            return;
        };
        if pending_dialog_requires_daemon(&dialog) && !self.can_write() {
            self.dialog = None;
            cx.notify();
            return;
        }
        match dialog {
            DialogState::NewContainer(form) => {
                if let Err((field, err)) = validate_container_form(&form, &self.containers) {
                    set_container_error(self, field, err);
                    return;
                }
                let spec = match container_spec_from_form(&form) {
                    Ok(spec) => spec,
                    Err((field, err)) => {
                        set_container_error(self, field, err);
                        return;
                    }
                };
                self.send(BackendCommand::CreateContainer(spec));
            }
            DialogState::PullImage { reference, .. } => {
                if let Err(err) = validate_image_ref(&reference) {
                    if let Some(DialogState::PullImage { error, .. }) = self.dialog.as_mut() {
                        *error = Some(crate::i18n::field_error_text(&err));
                    }
                    cx.notify();
                    return;
                }
                if let Some(DialogState::PullImage { busy, .. }) = self.dialog.as_mut() {
                    *busy = true;
                }
                self.send(BackendCommand::PullImage {
                    reference: reference.trim().to_string(),
                });
            }
            DialogState::NewVolume { name, driver, .. } => {
                if let Err(err) = validate_container_name(&name) {
                    if let Some(DialogState::NewVolume { error, .. }) = self.dialog.as_mut() {
                        *error = Some(err);
                    }
                    cx.notify();
                    return;
                }
                self.send(BackendCommand::CreateVolume {
                    name: name.trim().to_string(),
                    driver: if driver.trim().is_empty() {
                        "local".to_string()
                    } else {
                        driver.trim().to_string()
                    },
                });
            }
            DialogState::NewNetwork {
                name,
                driver,
                subnet,
                gateway,
                ..
            } => {
                let mut err: Option<(usize, FieldError)> = None;
                if let Err(e) = validate_container_name(&name) {
                    err = Some((0, e));
                } else if !subnet.trim().is_empty() {
                    if let Err(e) = validate_cidr(&subnet) {
                        err = Some((2, e));
                    } else if !gateway.trim().is_empty() {
                        if let Err(e) = validate_ipv4(&gateway) {
                            err = Some((3, e));
                        }
                    }
                }
                if let Some((field, e)) = err {
                    if let Some(DialogState::NewNetwork {
                        error, error_field, ..
                    }) = self.dialog.as_mut()
                    {
                        *error = Some(e);
                        *error_field = field;
                    }
                    self.focus_request = Some(FocusTarget::DialogField(field));
                    cx.notify();
                    return;
                }
                let spec = NetworkCreateSpec {
                    name: name.trim().to_string(),
                    driver: if driver.trim().is_empty() {
                        "bridge".to_string()
                    } else {
                        driver.trim().to_string()
                    },
                    subnet: (!subnet.trim().is_empty()).then(|| subnet.trim().to_string()),
                    gateway: (!gateway.trim().is_empty()).then(|| gateway.trim().to_string()),
                };
                self.send(BackendCommand::CreateNetwork(spec));
            }
            DialogState::NewMachine(form) => {
                if let Err((field, err)) = validate_machine_form(&form, &self.machines) {
                    set_machine_error(self, field, err);
                    return;
                }
                let spec = match machine_spec_from_form(&form) {
                    Ok(spec) => spec,
                    Err((field, err)) => {
                        set_machine_error(self, field, err);
                        return;
                    }
                };
                self.send(BackendCommand::CreateMachine(spec));
            }
            DialogState::CreateSnapshot {
                machine_id, name, ..
            } => {
                if let Err(err) = validate_snapshot_name(&name) {
                    if let Some(DialogState::CreateSnapshot { error, .. }) = self.dialog.as_mut() {
                        *error = Some(err);
                    }
                    cx.notify();
                    return;
                }
                self.send(BackendCommand::SnapshotCreate {
                    id: machine_id,
                    name: String::new(),
                    snapshot: name.trim().to_string(),
                });
            }
            DialogState::CloneMachine {
                machine_id,
                source_name,
                name,
                ..
            } => {
                if let Err(err) = validate_machine_name(&name) {
                    if let Some(DialogState::CloneMachine { error, .. }) = self.dialog.as_mut() {
                        *error = Some(err);
                    }
                    cx.notify();
                    return;
                }
                if self.machines.iter().any(|m| m.name == name.trim()) {
                    if let Some(DialogState::CloneMachine { error, .. }) = self.dialog.as_mut() {
                        *error = Some(FieldError::NameInvalid);
                    }
                    cx.notify();
                    return;
                }
                self.send(BackendCommand::CloneMachine {
                    id: machine_id,
                    source_name,
                    name: name.trim().to_string(),
                });
            }
            DialogState::EditMachine {
                machine_id,
                name,
                cpus,
                memory_gib,
                disk_gib,
                ..
            } => {
                let Ok(cpus_n) = cpus.trim().parse::<u32>() else {
                    set_edit_machine_error(self, 0, FieldError::CpuRange);
                    return;
                };
                let Ok(mem) = memory_gib.trim().parse::<u64>() else {
                    set_edit_machine_error(self, 1, FieldError::MemoryMin);
                    return;
                };
                let Ok(disk) = disk_gib.trim().parse::<u64>() else {
                    set_edit_machine_error(self, 2, FieldError::DiskMin);
                    return;
                };
                if let Err(err) = validate_machine_resources(cpus_n, mem * 1024, disk) {
                    let field = match err {
                        FieldError::CpuRange => 0,
                        FieldError::MemoryMin => 1,
                        _ => 2,
                    };
                    set_edit_machine_error(self, field, err);
                    return;
                }
                self.send(BackendCommand::UpdateMachine {
                    id: machine_id,
                    name,
                    cpus: cpus_n,
                    memory_mib: mem * 1024,
                    disk_gib: disk,
                });
            }
            DialogState::EditSetting {
                key, value, kind, ..
            } => match parse_setting_input(&value, &kind) {
                Ok(value) => {
                    self.send_settings_set(key, value);
                    self.dialog = None;
                    self.focus_request = Some(self.restore_focus_target());
                }
                Err(err) => {
                    if let Some(DialogState::EditSetting { error, .. }) = self.dialog.as_mut() {
                        *error = Some(err);
                    }
                }
            },
            DialogState::AddPort { .. } => {
                self.submit_add_port(cx);
                return;
            }
        }
        cx.notify();
    }

    pub fn submit_add_port(&mut self, cx: &mut Context<Self>) {
        let Some(DialogState::AddPort {
            machine_id,
            host,
            guest,
            protocol,
            lan,
            label,
            ..
        }) = self.dialog.clone()
        else {
            return;
        };
        let Some(detail) = self.machine_detail.clone() else {
            return;
        };
        let host_port: Result<u16, _> = host.trim().parse();
        let guest_port: Result<u16, _> = guest.trim().parse();
        if host_port.as_ref().map(|p| *p == 0).unwrap_or(true)
            || guest_port.as_ref().map(|p| *p == 0).unwrap_or(true)
        {
            if let Some(DialogState::AddPort {
                error, error_field, ..
            }) = self.dialog.as_mut()
            {
                *error = Some(FieldError::PortOutOfRange);
                *error_field = 0;
            }
            cx.notify();
            return;
        }
        let host_port = host_port.unwrap_or(0);
        let guest_port = guest_port.unwrap_or(0);
        if detail.ports.iter().any(|p| p.host_port == host_port) {
            if let Some(DialogState::AddPort {
                error, error_field, ..
            }) = self.dialog.as_mut()
            {
                *error = Some(FieldError::PortConflict(host_port));
                *error_field = 0;
            }
            cx.notify();
            return;
        }
        let mut ports = detail.ports.clone();
        ports.push(MachinePortVm {
            host_port,
            guest_port,
            protocol: if protocol.eq_ignore_ascii_case("udp") {
                "udp".to_string()
            } else {
                "tcp".to_string()
            },
            bind_lan: lan,
            label,
        });
        let name = detail.machine.name.clone();
        self.send(BackendCommand::SetPorts {
            id: machine_id,
            name,
            ports,
        });
        self.dialog = None;
        cx.notify();
    }

    pub fn open_palette(&mut self, cx: &mut Context<Self>) {
        self.palette_open = true;
        self.palette_query.clear();
        self.palette_index = 0;
        crate::patterns::command_palette::reset_palette_scroll();
        self.focus_request = Some(FocusTarget::Palette);
        cx.notify();
    }

    pub fn close_palette(&mut self, cx: &mut Context<Self>) {
        self.palette_open = false;
        self.palette_query.clear();
        self.palette_index = 0;
        crate::patterns::command_palette::reset_palette_scroll();
        self.focus_request = Some(self.restore_focus_target());
        cx.notify();
    }

    pub fn palette_entries(&self) -> Vec<PaletteEntry> {
        let mut out = Vec::new();
        let group_actions = palette_group("Ações", "Actions");
        let group_go = palette_group("Ir para", "Go to");
        let on_containers = palette_shows_container_actions(&self.route);
        let has_selection = !self.container_sel.is_empty();
        let sel_id = self
            .selected_container_id
            .clone()
            .or_else(|| self.container_sel.selected.iter().next().cloned())
            .or_else(|| {
                self.container_sel
                    .focused
                    .and_then(|idx| self.visible_container_ids().get(idx).cloned())
            });
        if on_containers {
            if let Some(id) = sel_id {
                let name = self
                    .containers
                    .iter()
                    .find(|c| c.id == id)
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| id.clone());
                out.push(PaletteEntry {
                    group: group_actions,
                    label: t!("Iniciar selecionado").to_string(),
                    hint: "Ctrl+Enter".into(),
                    command: PaletteCommand::StartSelected,
                });
                out.push(PaletteEntry {
                    group: group_actions,
                    label: t!("Parar selecionado").to_string(),
                    hint: String::new(),
                    command: PaletteCommand::StopSelected,
                });
                out.push(PaletteEntry {
                    group: group_actions,
                    label: t!("Reiniciar selecionado").to_string(),
                    hint: String::new(),
                    command: PaletteCommand::RestartSelected,
                });
                out.push(PaletteEntry {
                    group: group_actions,
                    label: t!("Abrir logs de %{name}", name = name).to_string(),
                    hint: "Ctrl+Shift+L".into(),
                    command: PaletteCommand::OpenLogs,
                });
                out.push(PaletteEntry {
                    group: group_actions,
                    label: t!("Abrir terminal de %{name}", name = name).to_string(),
                    hint: "Ctrl+Shift+T".into(),
                    command: PaletteCommand::OpenTerminal,
                });
                if has_selection {
                    out.push(PaletteEntry {
                        group: group_actions,
                        label: t!("Remover selecionado…").to_string(),
                        hint: "Delete".into(),
                        command: PaletteCommand::RemoveSelected,
                    });
                }
            }
        }
        for (label, hint, command) in [
            (
                t!("Novo container").to_string(),
                "Ctrl+N",
                PaletteCommand::NewContainer,
            ),
            (
                t!("Nova máquina").to_string(),
                "",
                PaletteCommand::NewMachine,
            ),
            (
                t!("Puxar imagem").to_string(),
                "",
                PaletteCommand::PullImage,
            ),
            (
                t!("Criar volume").to_string(),
                "",
                PaletteCommand::CreateVolume,
            ),
            (
                t!("Criar rede").to_string(),
                "",
                PaletteCommand::CreateNetwork,
            ),
            (
                t!("Alternar tema").to_string(),
                "",
                PaletteCommand::ToggleTheme,
            ),
            (
                if self.sidebar_collapsed {
                    t!("Expandir barra lateral").to_string()
                } else {
                    t!("Recolher barra lateral").to_string()
                },
                "Ctrl+B",
                PaletteCommand::ToggleSidebar,
            ),
        ] {
            out.push(PaletteEntry {
                group: group_actions,
                label,
                hint: hint.to_string(),
                command,
            });
        }
        if !self.approvals.is_empty() {
            out.push(PaletteEntry {
                group: group_actions,
                label: t!("Revisar aprovação pendente…").to_string(),
                hint: String::new(),
                command: PaletteCommand::ReviewApproval,
            });
        }
        for (route, label) in [
            (Route::Home, t!("Início").to_string()),
            (Route::Containers, t!("Containers").to_string()),
            (Route::Images, t!("Imagens").to_string()),
            (Route::Volumes, t!("Volumes").to_string()),
            (Route::Networks, t!("Redes").to_string()),
            (Route::Machines, t!("Máquinas").to_string()),
            (Route::Agents, t!("Agentes").to_string()),
            (Route::Settings, t!("Configurações").to_string()),
        ] {
            out.push(PaletteEntry {
                group: group_go,
                label,
                hint: String::new(),
                command: PaletteCommand::Navigate(route),
            });
        }
        out.push(PaletteEntry {
            group: group_go,
            label: t!("Abrir Agentes").to_string(),
            hint: "Alt+7".into(),
            command: PaletteCommand::OpenAgents,
        });
        out.push(PaletteEntry {
            group: group_go,
            label: t!("Abrir Auditoria").to_string(),
            hint: String::new(),
            command: PaletteCommand::OpenAudit,
        });
        if !self.daemon.is_offline() && (self.daemon.is_online() || !self.containers.is_empty()) {
            let containers_group = palette_group("Containers", "Containers");
            let images_group = palette_group("Imagens", "Images");
            let machines_group = palette_group("Máquinas", "Machines");
            for c in self.containers.iter().take(30) {
                out.push(PaletteEntry {
                    group: containers_group,
                    label: c.name.clone(),
                    hint: c.image.clone(),
                    command: PaletteCommand::FocusContainer(c.id.clone()),
                });
            }
            for i in self.images.iter().take(20) {
                out.push(PaletteEntry {
                    group: images_group,
                    label: i.repo_tag(),
                    hint: String::new(),
                    command: PaletteCommand::FocusImage(i.id.clone()),
                });
            }
            for m in self.machines.iter().take(20) {
                out.push(PaletteEntry {
                    group: machines_group,
                    label: m.name.clone(),
                    hint: m.distro_display(),
                    command: PaletteCommand::FocusMachine(m.effective_id().to_string()),
                });
            }
        }
        if !self.can_write() {
            out.retain(|entry| palette_command_allowed_offline(&entry.command));
        }
        out
    }

    pub fn filtered_palette(&self) -> Vec<PaletteEntry> {
        let entries = self.palette_entries();
        let terms: Vec<String> = crate::format::normalize_search(&self.palette_query)
            .split_whitespace()
            .map(str::to_string)
            .collect();
        entries
            .into_iter()
            .filter(|e| {
                if terms.is_empty() {
                    return true;
                }
                let hay =
                    crate::format::normalize_search(&format!("{} {} {}", e.group, e.label, e.hint));
                terms.iter().all(|t| hay.contains(t.as_str()))
            })
            .collect()
    }

    pub fn execute_palette(&mut self, command: PaletteCommand, cx: &mut Context<Self>) {
        self.palette_open = false;
        self.focus_request = Some(self.restore_focus_target());
        if !self.can_write() && !palette_command_allowed_offline(&command) {
            self.announce(t!("Recursos indisponíveis").to_string());
            cx.notify();
            return;
        }
        match command {
            PaletteCommand::NewContainer => {
                self.open_dialog(DialogState::NewContainer(ContainerForm::default()), cx);
            }
            PaletteCommand::NewMachine => {
                self.open_dialog(DialogState::NewMachine(MachineForm::default()), cx);
            }
            PaletteCommand::PullImage => {
                self.open_dialog(
                    DialogState::PullImage {
                        reference: String::new(),
                        error: None,
                        busy: false,
                    },
                    cx,
                );
            }
            PaletteCommand::CreateVolume => {
                self.open_dialog(
                    DialogState::NewVolume {
                        name: String::new(),
                        driver: "local".to_string(),
                        error: None,
                    },
                    cx,
                );
            }
            PaletteCommand::CreateNetwork => {
                self.open_dialog(
                    DialogState::NewNetwork {
                        name: String::new(),
                        driver: "bridge".to_string(),
                        subnet: String::new(),
                        gateway: String::new(),
                        error: None,
                        error_field: 0,
                    },
                    cx,
                );
            }
            PaletteCommand::StartSelected => {
                self.batch_container_action(ContainerActionKind::Start, cx);
            }
            PaletteCommand::StopSelected => {
                self.batch_container_action(ContainerActionKind::Stop, cx);
            }
            PaletteCommand::RestartSelected => {
                self.batch_container_action(ContainerActionKind::Restart, cx);
            }
            PaletteCommand::OpenLogs => {
                self.navigate(Route::Containers, cx);
                self.inspector_open = true;
                self.set_inspector_tab(InspectorTab::Logs, cx);
            }
            PaletteCommand::OpenTerminal => {
                if let Some(id) = self.selected_container_id.clone() {
                    self.send(BackendCommand::OpenTerminal {
                        target: TerminalTarget::ContainerExec { id: id.clone() },
                        label: id,
                    });
                }
            }
            PaletteCommand::ToggleTheme => {
                let next = match self.theme_mode {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::System,
                    ThemeMode::System => ThemeMode::Dark,
                };
                self.set_theme_mode(next, cx);
                self.announce(t!("Tema alterado").to_string());
            }
            PaletteCommand::ToggleSidebar => {
                self.sidebar_collapsed = !self.sidebar_collapsed;
            }
            PaletteCommand::Settings => self.navigate(Route::Settings, cx),
            PaletteCommand::ReviewApproval => {
                if let Some(first) = self.approvals.first() {
                    let id = first.id.clone();
                    self.open_approval_dialog(id, cx);
                }
            }
            PaletteCommand::OpenAgents => self.navigate(Route::Agents, cx),
            PaletteCommand::OpenAudit => {
                self.navigate(Route::Agents, cx);
                self.agents_tab = AgentsTab::Audit;
                self.request(BackendCommand::AuditQuery {
                    since: None,
                    actor: None,
                    result: None,
                });
            }
            PaletteCommand::Navigate(route) => self.navigate(route, cx),
            PaletteCommand::FocusContainer(id) => {
                self.navigate(Route::Containers, cx);
                let index = self
                    .visible_container_ids()
                    .iter()
                    .position(|candidate| candidate == &id)
                    .unwrap_or(0);
                self.select_container(&id, index, false, false, cx);
            }
            PaletteCommand::FocusImage(id) => {
                self.navigate(Route::Images, cx);
                let visible = self.visible_image_ids();
                if let Some(index) = visible.iter().position(|candidate| candidate == &id) {
                    self.image_sel.click(&id, index, &visible, false, false);
                }
            }
            PaletteCommand::FocusMachine(id) => {
                self.navigate(Route::MachineDetail(id), cx);
            }
            PaletteCommand::RemoveSelected => {
                self.open_remove_selected_confirm(cx);
            }
        }
        cx.notify();
    }

    pub fn on_palette_key(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let shift = event.keystroke.modifiers.shift;
        let entries = self.filtered_palette();
        let count = entries.len();
        match key {
            "escape" => {
                cx.stop_propagation();
                self.close_palette(cx);
                return;
            }
            "down" => {
                cx.stop_propagation();
                if count > 0 {
                    self.palette_index = (self.palette_index + 1) % count;
                }
                cx.notify();
                return;
            }
            "up" => {
                cx.stop_propagation();
                if count > 0 {
                    self.palette_index = (self.palette_index + count - 1) % count;
                }
                cx.notify();
                return;
            }
            "home" => {
                cx.stop_propagation();
                self.palette_index = 0;
                cx.notify();
                return;
            }
            "end" => {
                cx.stop_propagation();
                if count > 0 {
                    self.palette_index = count - 1;
                }
                cx.notify();
                return;
            }
            "pageup" => {
                cx.stop_propagation();
                self.palette_index = self.palette_index.saturating_sub(10);
                cx.notify();
                return;
            }
            "pagedown" => {
                cx.stop_propagation();
                if count > 0 {
                    self.palette_index = (self.palette_index + 10).min(count - 1);
                }
                cx.notify();
                return;
            }
            "enter" | "return" => {
                cx.stop_propagation();
                if let Some(entry) = entries.get(self.palette_index) {
                    let cmd = entry.command.clone();
                    self.execute_palette(cmd, cx);
                }
                return;
            }
            "tab" => {
                cx.stop_propagation();
                if count > 0 {
                    let current_group = entries
                        .get(self.palette_index)
                        .map(|e| e.group)
                        .unwrap_or("");
                    let mut found = None;
                    for offset in 1..=count {
                        let idx = if shift {
                            (self.palette_index + count - (offset % count)) % count
                        } else {
                            (self.palette_index + offset) % count
                        };
                        if entries[idx].group != current_group {
                            found = Some(idx);
                            break;
                        }
                    }
                    self.palette_index = found.unwrap_or_else(|| {
                        if shift {
                            (self.palette_index + count - 1) % count
                        } else {
                            (self.palette_index + 1) % count
                        }
                    });
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        if let TextKeyOutcome::Edited = handle_text_key(event, &mut self.palette_query, cx) {
            self.palette_index = 0;
            crate::patterns::command_palette::reset_palette_scroll();
            cx.notify();
        }
    }

    pub fn open_approval_dialog(&mut self, id: String, cx: &mut Context<Self>) {
        self.approval_dialog_id = Some(id);
        self.focus_request = Some(FocusTarget::ApprovalDeny);
        cx.notify();
    }

    pub fn decide_approval(
        &mut self,
        id: String,
        decision: ApprovalDecision,
        cx: &mut Context<Self>,
    ) {
        self.decided_approval_ids.insert(id.clone());
        self.send(BackendCommand::DecideApproval {
            id: id.clone(),
            decision,
        });
        if decision == ApprovalDecision::Deny
            && self.approval_dialog_id.as_deref() == Some(id.as_str())
        {
            self.approval_dialog_id = None;
            self.focus_request = Some(self.restore_focus_target());
        }
        cx.notify();
    }

    pub fn deny_all_approvals(&mut self, cx: &mut Context<Self>) {
        for approval in self.approvals.clone() {
            self.decided_approval_ids.insert(approval.id.clone());
            self.send(BackendCommand::DecideApproval {
                id: approval.id,
                decision: ApprovalDecision::Deny,
            });
        }
        self.approval_dialog_id = None;
        self.focus_request = Some(self.restore_focus_target());
        cx.notify();
    }

    pub fn current_approval(&self) -> Option<&ApprovalVm> {
        let id = self.approval_dialog_id.as_ref()?;
        self.approvals.iter().find(|a| &a.id == id)
    }

    pub fn revoke_connection(&mut self, id: String, cx: &mut Context<Self>) {
        self.send(BackendCommand::RevokeConnection { id });
        cx.notify();
    }

    pub fn export_audit_clipboard(&mut self, cx: &mut Context<Self>) {
        let filtered = crate::filter::filter_audit(
            &self.audit,
            &self.search_query,
            self.audit_filter,
            self.audit_client.as_deref(),
        );
        let jsonl = audit_export_jsonl(&filtered.iter().map(|e| (*e).clone()).collect::<Vec<_>>());
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(jsonl));
        self.push_toast(
            ToastKind::Success,
            t!("Auditoria copiada").to_string(),
            Some(t!("JSONL redigido no clipboard").to_string()),
            None,
        );
        cx.notify();
    }

    pub fn push_toast(
        &mut self,
        kind: ToastKind,
        title: String,
        body: Option<String>,
        action: Option<ToastAction>,
    ) {
        self.toast_seq += 1;
        let ttl = 4;
        let expires_at = if action.is_some() || kind == ToastKind::Danger {
            // Erro/danger fica persistente até o usuário fechar.
            None
        } else {
            Some(self.now + Duration::seconds(ttl))
        };
        self.toasts.push(ToastItem {
            id: self.toast_seq,
            kind,
            title: title.clone(),
            body,
            action,
            expires_at,
        });
        if self.toasts.len() > 3 {
            let excess = self.toasts.len() - 3;
            self.toasts.drain(0..excess);
        }
        self.announce(title);
    }

    pub fn dismiss_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        self.toasts.retain(|t| t.id != id);
        cx.notify();
    }

    fn add_recent(&mut self, kind: RecentKind, text: String) {
        self.recent_events.push(RecentEvent {
            at: self.now,
            kind,
            text,
        });
        if self.recent_events.len() > 12 {
            let excess = self.recent_events.len() - 12;
            self.recent_events.drain(0..excess);
        }
    }

    pub fn copy_to_clipboard(&mut self, key: String, value: String, cx: &mut Context<Self>) {
        let safe = crate::backend::view_models::redact_ui_text(&value);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(safe));
        self.copied_key = Some(key);
        self.copied_at = Some(Instant::now());
        self.announce(t!("Copiado").to_string());
        cx.notify();
    }

    pub fn take_focus_handle(&mut self, target: FocusTarget) -> Option<FocusHandle> {
        match &target {
            FocusTarget::Root => {
                self.last_content_focus = FocusTarget::Root;
                Some(self.root_focus.clone())
            }
            FocusTarget::Search => {
                self.last_content_focus = FocusTarget::Search;
                Some(self.search_focus.clone())
            }
            FocusTarget::Palette => Some(self.palette_focus.clone()),
            FocusTarget::DialogField(idx) => self.form_focus.get(*idx).cloned(),
            FocusTarget::ApprovalDeny => Some(self.approval_deny_focus.clone()),
            FocusTarget::ApprovalAllow => Some(self.approval_allow_focus.clone()),
            FocusTarget::ConfirmCancel => Some(self.confirm_cancel_focus.clone()),
            FocusTarget::ConfirmOk => Some(self.confirm_ok_focus.clone()),
            FocusTarget::ConfirmPhrase => Some(self.confirm_phrase_focus.clone()),
        }
    }

    pub fn focus_is(&self, target: &FocusTarget, window: &Window) -> bool {
        match target {
            FocusTarget::Root => self.root_focus.is_focused(window),
            FocusTarget::Search => self.search_focus.is_focused(window),
            FocusTarget::Palette => self.palette_focus.is_focused(window),
            FocusTarget::DialogField(idx) => self
                .form_focus
                .get(*idx)
                .map(|h| h.is_focused(window))
                .unwrap_or(false),
            FocusTarget::ApprovalDeny => self.approval_deny_focus.is_focused(window),
            FocusTarget::ApprovalAllow => self.approval_allow_focus.is_focused(window),
            FocusTarget::ConfirmCancel => self.confirm_cancel_focus.is_focused(window),
            FocusTarget::ConfirmOk => self.confirm_ok_focus.is_focused(window),
            FocusTarget::ConfirmPhrase => self.confirm_phrase_focus.is_focused(window),
        }
    }

    pub fn dialog_field_count(&self) -> usize {
        match &self.dialog {
            Some(DialogState::NewContainer(f)) => {
                if f.show_more {
                    11
                } else {
                    5
                }
            }
            Some(DialogState::PullImage { .. }) => 1,
            Some(DialogState::NewVolume { .. }) => 1,
            Some(DialogState::NewNetwork { .. }) => 4,
            Some(DialogState::NewMachine(_)) => 7,
            Some(DialogState::CreateSnapshot { .. }) => 1,
            Some(DialogState::AddPort { .. }) => 4,
            Some(DialogState::CloneMachine { .. }) => 1,
            Some(DialogState::EditMachine { .. }) => 3,
            Some(DialogState::EditSetting { .. }) => 1,
            None => 0,
        }
    }

    fn confirm_focus_order(&self) -> Vec<FocusTarget> {
        confirm_focus_order_for(
            self.confirm
                .as_ref()
                .and_then(|c| c.phrase.as_ref())
                .is_some(),
        )
    }

    pub fn list_mode(&self) -> bool {
        matches!(
            self.route,
            Route::Containers | Route::Images | Route::Volumes | Route::Networks | Route::Machines
        )
    }

    pub fn scroll_focused_into_view(&self, index: usize) {
        match self.route {
            Route::Containers => self.container_scroll.scroll_to_item(index),
            Route::Images => self.image_scroll.scroll_to_item(index),
            Route::Volumes => self.volume_scroll.scroll_to_item(index),
            Route::Networks => self.network_scroll.scroll_to_item(index),
            Route::Machines => self.machine_scroll.scroll_to_item(index),
            _ => {}
        }
    }

    fn open_context_for_focused(&mut self, cx: &mut Context<Self>) {
        let visible = match self.route {
            Route::Containers => self.visible_container_ids(),
            Route::Images => self.visible_image_ids(),
            Route::Volumes => self.visible_volume_ids(),
            Route::Networks => self.visible_network_ids(),
            Route::Machines => self.visible_machine_ids(),
            _ => Vec::new(),
        };
        let sel = match self.route {
            Route::Containers => &self.container_sel,
            Route::Images => &self.image_sel,
            Route::Volumes => &self.volume_sel,
            Route::Networks => &self.network_sel,
            Route::Machines => &self.machine_sel,
            _ => return,
        };
        let index = sel.focused.or_else(|| {
            sel.selected
                .iter()
                .find_map(|id| visible.iter().position(|v| v == id))
        });
        let Some(index) = index else {
            return;
        };
        let Some(id) = visible.get(index).cloned() else {
            return;
        };
        let target = match self.route {
            Route::Containers => ContextMenuTarget::Container(id),
            Route::Images => ContextMenuTarget::Image(id),
            Route::Volumes => ContextMenuTarget::Volume(id),
            Route::Networks => ContextMenuTarget::Network(id),
            Route::Machines => ContextMenuTarget::Machine(id),
            _ => return,
        };
        let vw = if self.viewport_w > 0.0 {
            self.viewport_w
        } else {
            1280.0
        };
        let x = (vw - tokens::size::MENU_MAX_W - 24.0).max(8.0);
        let y = 132.0 + index as f32 * 36.0;
        self.open_context_menu(target, MenuKind::Context, x, y, cx);
    }

    pub fn approval_dialog_open(&self) -> bool {
        self.current_approval().is_some()
    }

    pub fn selected_machine_id(&self, visible: &[String]) -> Option<String> {
        if let Some(index) = self.machine_sel.focused {
            if let Some(id) = visible.get(index) {
                return Some(id.clone());
            }
        }
        self.machine_sel
            .selected
            .iter()
            .find(|id| visible.iter().any(|v| v == *id))
            .cloned()
    }

    pub fn selected_machine(&self) -> Option<&MachineVm> {
        let id = self.machine_detail_id.as_deref()?;
        self.machines.iter().find(|m| m.effective_id() == id)
    }

    pub fn on_search_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            cx.stop_propagation();
            if !self.search_query.is_empty() {
                self.search_query.clear();
                self.on_search_changed(cx);
            } else {
                window.focus(&self.root_focus, cx);
                self.focus_request = None;
            }
            return;
        }
        if key == "enter" || key == "return" || key == "down" || key == "up" {
            cx.stop_propagation();
            return;
        }
        if let TextKeyOutcome::Edited = handle_text_key(event, &mut self.search_query, cx) {
            self.on_search_changed(cx);
        }
    }

    pub fn search_placeholder_key(&self) -> &'static str {
        match self.route {
            Route::Containers => "Buscar containers…",
            Route::Images => "Buscar imagens…",
            Route::Volumes => "Buscar volumes…",
            Route::Networks => "Buscar redes…",
            Route::Machines | Route::MachineDetail(_) => "Buscar máquinas…",
            Route::Agents => "Buscar ações, recursos, agentes…",
            Route::Settings => "Buscar configurações…",
            Route::Home => "Buscar…",
        }
    }

    pub fn inspector_is_drawer(&self, window: &Window) -> bool {
        crate::format::is_compact_layout(window.viewport_size().width.as_f32())
    }

    pub fn confirm_phrase_matches(&self) -> bool {
        match &self.confirm {
            Some(c) => match &c.phrase {
                Some(phrase) => c.typed.trim() == phrase,
                None => true,
            },
            None => false,
        }
    }

    pub fn clamp_menu_position(&self, x: f32, y: f32) -> (f32, f32) {
        let vw = if self.viewport_w > 0.0 {
            self.viewport_w
        } else {
            1280.0
        };
        let vh = if self.viewport_h > 0.0 {
            self.viewport_h
        } else {
            800.0
        };
        let max_x = (vw - tokens::size::MENU_MAX_W - 8.0).max(8.0);
        let max_y = (vh - 160.0).max(8.0);
        (x.clamp(8.0, max_x), y.clamp(8.0, max_y))
    }

    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.menu_index = 0;
        self.focus_request = Some(self.restore_focus_target());
        cx.notify();
    }

    pub fn open_context_menu(
        &mut self,
        target: ContextMenuTarget,
        kind: MenuKind,
        x: f32,
        y: f32,
        cx: &mut Context<Self>,
    ) {
        let (x, y) = self.clamp_menu_position(x, y);
        self.open_menu = Some(OpenMenu {
            target: Some(target),
            x,
            y,
            kind,
        });
        self.menu_index = 0;
        cx.notify();
    }

    pub fn open_toolbar_menu(&mut self, kind: MenuKind, cx: &mut Context<Self>) {
        let window_w = if self.viewport_w > 0.0 {
            self.viewport_w
        } else {
            1280.0
        };
        let width = tokens::size::MENU_MAX_W;
        self.open_toolbar_menu_at(kind, (window_w - width - 24.0).max(8.0), 108.0, cx);
    }

    pub fn open_toolbar_menu_at(&mut self, kind: MenuKind, x: f32, y: f32, cx: &mut Context<Self>) {
        let (x, y) = self.clamp_menu_position(x, y);
        self.open_menu = Some(OpenMenu {
            target: None,
            x,
            y,
            kind,
        });
        self.menu_index = 0;
        cx.notify();
    }

    fn audit_clients(&self) -> Vec<String> {
        let mut clients: Vec<String> = self
            .audit
            .iter()
            .map(|e| e.client.clone())
            .filter(|c| !c.is_empty() && c != "—")
            .collect();
        clients.sort();
        clients.dedup();
        clients
    }

    pub fn menu_option_count(&self) -> usize {
        let Some(menu) = self.open_menu.as_ref() else {
            return 0;
        };
        match menu.kind {
            MenuKind::Context => match menu.target.as_ref() {
                Some(ContextMenuTarget::Container(id)) => {
                    let running = self
                        .containers
                        .iter()
                        .find(|c| &c.id == id)
                        .map(|c| c.state.is_active())
                        .unwrap_or(false);
                    if running {
                        6
                    } else {
                        5
                    }
                }
                Some(ContextMenuTarget::Image(_)) => 2,
                Some(ContextMenuTarget::Volume(_)) => 1,
                Some(ContextMenuTarget::Network(_)) => 1,
                Some(ContextMenuTarget::Machine(id)) => {
                    let running = self
                        .machines
                        .iter()
                        .find(|m| m.effective_id() == id)
                        .map(|m| m.state.is_running())
                        .unwrap_or(false);
                    if running {
                        5
                    } else {
                        4
                    }
                }
                None => 0,
            },
            MenuKind::ContainerSort => 4,
            MenuKind::ImageSort => 3,
            MenuKind::MachineSort => 3,
            MenuKind::ProjectFilter => 1 + crate::filter::compose_projects(&self.containers).len(),
            MenuKind::AuditClient => 1 + self.audit_clients().len(),
            MenuKind::MachineOverflow => 4,
        }
    }

    pub fn menu_move(&mut self, key: &str, cx: &mut Context<Self>) {
        let count = self.menu_option_count();
        if count == 0 {
            return;
        }
        let next = match key {
            "up" => (self.menu_index + count - 1) % count,
            "down" => (self.menu_index + 1) % count,
            "home" => 0,
            "end" => count - 1,
            _ => self.menu_index,
        };
        if next != self.menu_index {
            self.menu_index = next;
            cx.notify();
        }
    }

    pub fn activate_menu_index(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(menu) = self.open_menu.clone() else {
            return;
        };
        if idx >= self.menu_option_count() {
            return;
        }
        match menu.kind {
            MenuKind::Context => match menu.target.clone() {
                Some(ContextMenuTarget::Container(id)) => {
                    let running = self
                        .containers
                        .iter()
                        .find(|c| c.id == id)
                        .map(|c| c.state.is_active())
                        .unwrap_or(false);
                    let mut actions = Vec::new();
                    if running {
                        actions.push(ContextMenuAction::ContainerStop(id.clone()));
                        actions.push(ContextMenuAction::ContainerRestart(id.clone()));
                    } else {
                        actions.push(ContextMenuAction::ContainerStart(id.clone()));
                    }
                    actions.push(ContextMenuAction::ContainerLogs(id.clone()));
                    actions.push(ContextMenuAction::ContainerTerminal(id.clone()));
                    actions.push(ContextMenuAction::ContainerJson(id.clone()));
                    actions.push(ContextMenuAction::ContainerRemove(id.clone()));
                    if let Some(action) = actions.get(idx).cloned() {
                        self.execute_context_action(action, cx);
                    }
                }
                Some(ContextMenuTarget::Image(id)) => {
                    let action = if idx == 0 {
                        ContextMenuAction::ImageRun(id)
                    } else {
                        ContextMenuAction::ImageRemove(id)
                    };
                    self.execute_context_action(action, cx);
                }
                Some(ContextMenuTarget::Volume(name)) => {
                    self.execute_context_action(ContextMenuAction::VolumeRemove(name), cx);
                }
                Some(ContextMenuTarget::Network(id)) => {
                    if let Some(net) = self.networks.iter().find(|n| n.id == id) {
                        if !net.is_default {
                            self.execute_context_action(ContextMenuAction::NetworkRemove(id), cx);
                        }
                    }
                }
                Some(ContextMenuTarget::Machine(id)) => {
                    let running = self
                        .machines
                        .iter()
                        .find(|m| m.effective_id() == id)
                        .map(|m| m.state.is_running())
                        .unwrap_or(false);
                    let mut actions = vec![ContextMenuAction::MachineOpen(id.clone())];
                    if running {
                        actions.push(ContextMenuAction::MachineStop(id.clone()));
                        actions.push(ContextMenuAction::MachineRestart(id.clone()));
                    } else {
                        actions.push(ContextMenuAction::MachineStart(id.clone()));
                    }
                    actions.push(ContextMenuAction::MachineSsh(id.clone()));
                    actions.push(ContextMenuAction::MachineDelete(id.clone()));
                    if let Some(action) = actions.get(idx).cloned() {
                        self.execute_context_action(action, cx);
                    }
                }
                None => {}
            },
            MenuKind::MachineOverflow => {
                if let Some(ContextMenuTarget::Machine(id)) = menu.target.clone() {
                    let action = match idx {
                        0 => ContextMenuAction::MachineClone(id),
                        1 => ContextMenuAction::MachineEdit(id),
                        2 => ContextMenuAction::MachinePorts(id),
                        _ => ContextMenuAction::MachineDelete(id),
                    };
                    self.execute_context_action(action, cx);
                }
            }
            MenuKind::ContainerSort => {
                let Some(key) = crate::filter::ContainerSort::all().get(idx).copied() else {
                    return;
                };
                let order = if self.container_sort.key == key {
                    self.container_sort.order.toggle()
                } else {
                    crate::filter::SortOrder::Asc
                };
                self.container_sort.key = key;
                self.container_sort.order = order;
                self.container_sel.clear();
                self.open_menu = None;
                self.focus_request = Some(self.restore_focus_target());
                cx.notify();
            }
            MenuKind::ImageSort => {
                let key = match idx {
                    0 => crate::filter::ImageSort::Name,
                    1 => crate::filter::ImageSort::Size,
                    _ => crate::filter::ImageSort::Usage,
                };
                let order = if self.image_sort.key == key {
                    self.image_sort.order.toggle()
                } else {
                    crate::filter::SortOrder::Asc
                };
                self.image_sort.key = key;
                self.image_sort.order = order;
                self.open_menu = None;
                self.focus_request = Some(self.restore_focus_target());
                cx.notify();
            }
            MenuKind::MachineSort => {
                let key = match idx {
                    0 => crate::filter::MachineSort::Name,
                    1 => crate::filter::MachineSort::State,
                    _ => crate::filter::MachineSort::Created,
                };
                let order = if self.machine_sort.key == key {
                    self.machine_sort.order.toggle()
                } else {
                    crate::filter::SortOrder::Asc
                };
                self.machine_sort.key = key;
                self.machine_sort.order = order;
                self.open_menu = None;
                self.focus_request = Some(self.restore_focus_target());
                cx.notify();
            }
            MenuKind::ProjectFilter => {
                let projects = crate::filter::compose_projects(&self.containers);
                self.container_project = if idx == 0 {
                    None
                } else {
                    projects.get(idx - 1).cloned()
                };
                self.container_sel.clear();
                self.open_menu = None;
                self.focus_request = Some(self.restore_focus_target());
                cx.notify();
            }
            MenuKind::AuditClient => {
                let clients = self.audit_clients();
                self.audit_client = if idx == 0 {
                    None
                } else {
                    clients.get(idx - 1).cloned()
                };
                self.request(BackendCommand::AuditQuery {
                    since: None,
                    actor: self.audit_client.clone(),
                    result: None,
                });
                self.open_menu = None;
                self.focus_request = Some(self.restore_focus_target());
                cx.notify();
            }
        }
    }

    pub fn execute_context_action(&mut self, action: ContextMenuAction, cx: &mut Context<Self>) {
        self.open_menu = None;
        match action {
            ContextMenuAction::ContainerStart(id) => {
                if let Some(c) = self.containers.iter().find(|c| c.id == id).cloned() {
                    self.container_action(id, c.name, ContainerActionKind::Start, cx);
                }
            }
            ContextMenuAction::ContainerStop(id) => {
                if let Some(c) = self.containers.iter().find(|c| c.id == id).cloned() {
                    self.container_action(id, c.name, ContainerActionKind::Stop, cx);
                }
            }
            ContextMenuAction::ContainerRestart(id) => {
                if let Some(c) = self.containers.iter().find(|c| c.id == id).cloned() {
                    self.container_action(id, c.name, ContainerActionKind::Restart, cx);
                }
            }
            ContextMenuAction::ContainerLogs(id) => {
                self.navigate(Route::Containers, cx);
                self.inspector_open = true;
                let index = self
                    .visible_container_ids()
                    .iter()
                    .position(|candidate| candidate == &id)
                    .unwrap_or(0);
                self.select_container(&id, index, false, false, cx);
                self.set_inspector_tab(InspectorTab::Logs, cx);
            }
            ContextMenuAction::ContainerTerminal(id) => {
                self.send(BackendCommand::OpenTerminal {
                    target: TerminalTarget::ContainerExec { id: id.clone() },
                    label: id,
                });
            }
            ContextMenuAction::ContainerJson(id) => {
                self.navigate(Route::Containers, cx);
                self.inspector_open = true;
                let index = self
                    .visible_container_ids()
                    .iter()
                    .position(|candidate| candidate == &id)
                    .unwrap_or(0);
                self.select_container(&id, index, false, false, cx);
                self.set_inspector_tab(InspectorTab::Json, cx);
            }
            ContextMenuAction::ContainerRemove(id) => {
                let name = self
                    .containers
                    .iter()
                    .find(|c| c.id == id)
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| id.clone());
                self.open_confirm(
                    ConfirmAction::RemoveContainers {
                        ids: vec![id],
                        names: vec![name],
                    },
                    cx,
                );
            }
            ContextMenuAction::ImageRun(id) => {
                if let Some(img) = self.images.iter().find(|i| i.id == id).cloned() {
                    let form = ContainerForm {
                        image: img.repo_tag(),
                        ..ContainerForm::default()
                    };
                    self.open_dialog(DialogState::NewContainer(form), cx);
                }
            }
            ContextMenuAction::ImageRemove(id) => {
                if let Some(img) = self.images.iter().find(|i| i.id == id).cloned() {
                    let action = confirm_remove_image(&img);
                    self.open_confirm(action, cx);
                }
            }
            ContextMenuAction::VolumeRemove(name) => {
                self.open_confirm(ConfirmAction::RemoveVolume { name }, cx);
            }
            ContextMenuAction::NetworkRemove(id) => {
                if let Some(net) = self.networks.iter().find(|n| n.id == id).cloned() {
                    let in_use = net.in_use();
                    let containers = net.connected_count();
                    self.open_confirm(
                        ConfirmAction::RemoveNetwork {
                            id: net.id,
                            name: net.name,
                            in_use,
                            containers,
                        },
                        cx,
                    );
                }
            }
            ContextMenuAction::MachineOpen(id) => {
                self.navigate(Route::MachineDetail(id), cx);
            }
            ContextMenuAction::MachineStart(id) => {
                if let Some(m) = self
                    .machines
                    .iter()
                    .find(|m| m.effective_id() == id)
                    .cloned()
                {
                    self.machine_action(
                        m.effective_id().to_string(),
                        m.name,
                        MachineActionKind::Start,
                        cx,
                    );
                }
            }
            ContextMenuAction::MachineStop(id) => {
                if let Some(m) = self
                    .machines
                    .iter()
                    .find(|m| m.effective_id() == id)
                    .cloned()
                {
                    self.machine_action(
                        m.effective_id().to_string(),
                        m.name,
                        MachineActionKind::Stop,
                        cx,
                    );
                }
            }
            ContextMenuAction::MachineRestart(id) => {
                if let Some(m) = self
                    .machines
                    .iter()
                    .find(|m| m.effective_id() == id)
                    .cloned()
                {
                    self.machine_action(
                        m.effective_id().to_string(),
                        m.name,
                        MachineActionKind::Restart,
                        cx,
                    );
                }
            }
            ContextMenuAction::MachineSsh(id) => {
                if let Some(m) = self
                    .machines
                    .iter()
                    .find(|m| m.effective_id() == id)
                    .cloned()
                {
                    self.send(BackendCommand::OpenTerminal {
                        target: TerminalTarget::MachineSsh {
                            host: m.ssh_host.clone(),
                            port: m.ssh_port,
                            user: m.user.clone(),
                        },
                        label: format!("SSH {}", m.name),
                    });
                }
            }
            ContextMenuAction::MachineClone(id) => {
                if let Some(m) = self
                    .machines
                    .iter()
                    .find(|m| m.effective_id() == id)
                    .cloned()
                {
                    let src = m.name.clone();
                    self.open_dialog(
                        DialogState::CloneMachine {
                            machine_id: m.effective_id().to_string(),
                            source_name: src.clone(),
                            name: format!("{src}-copy"),
                            error: None,
                        },
                        cx,
                    );
                }
            }
            ContextMenuAction::MachineEdit(id) => {
                if let Some(m) = self
                    .machines
                    .iter()
                    .find(|m| m.effective_id() == id)
                    .cloned()
                {
                    self.open_dialog(
                        DialogState::EditMachine {
                            machine_id: m.effective_id().to_string(),
                            name: m.name.clone(),
                            cpus: m.cpus.to_string(),
                            memory_gib: (m.memory_mib / 1024).to_string(),
                            disk_gib: m.disk_gib.to_string(),
                            error: None,
                            error_field: 0,
                        },
                        cx,
                    );
                }
            }
            ContextMenuAction::MachinePorts(id) => {
                self.navigate(Route::MachineDetail(id), cx);
                self.machine_tab = MachineTab::Ports;
                if let Some(detail_id) = self.machine_detail_id.clone() {
                    self.inflight.remove(&ResourceKind::MachinePorts);
                    self.request(BackendCommand::MachinePorts { id: detail_id });
                }
            }
            ContextMenuAction::MachineDelete(id) => {
                if let Some(m) = self
                    .machines
                    .iter()
                    .find(|m| m.effective_id() == id)
                    .cloned()
                {
                    self.open_confirm(
                        ConfirmAction::DeleteMachine {
                            id: m.effective_id().to_string(),
                            name: m.name,
                        },
                        cx,
                    );
                }
            }
        }
        self.menu_index = 0;
        if self.dialog.is_none() && self.confirm.is_none() && self.open_menu.is_none() {
            // Ação direta (sem modal): devolve foco ao conteúdo.
            self.focus_request = Some(self.restore_focus_target());
        } else if self.open_menu.is_some() {
            self.open_menu = None;
            self.focus_request = Some(self.restore_focus_target());
        }
        cx.notify();
    }

    pub fn machine_action(
        &mut self,
        id: String,
        name: String,
        action: MachineActionKind,
        cx: &mut Context<Self>,
    ) {
        if !self.can_write() {
            return;
        }
        let label = match action {
            MachineActionKind::Start => t!("Iniciando…").to_string(),
            MachineActionKind::Stop => t!("Parando…").to_string(),
            MachineActionKind::Restart => t!("Reiniciando…").to_string(),
        };
        self.machine_pending.insert(id.clone(), label);
        self.send(BackendCommand::MachineAction { id, name, action });
        cx.notify();
    }

    pub fn set_setting_value(&mut self, key: String, value: Value, cx: &mut Context<Self>) {
        self.send_settings_set(key, value);
        cx.notify();
    }

    pub fn open_setting_editor(&mut self, setting: SettingVm, cx: &mut Context<Self>) {
        let mut value = match &setting.value {
            Value::String(s) => s.clone(),
            Value::Array(items) => items
                .iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            other => other.to_string(),
        };
        if matches!(setting.kind, SettingKind::Bool | SettingKind::Enum(_)) {
            let _ = &mut value;
            return;
        }
        self.open_dialog(
            DialogState::EditSetting {
                key: setting.key.clone(),
                label: crate::i18n::setting_label(&setting.key),
                value,
                kind: setting.kind,
                error: None,
            },
            cx,
        );
    }

    pub fn open_remove_selected_confirm(&mut self, cx: &mut Context<Self>) {
        match self.route.clone() {
            Route::Containers => {
                let visible = self.visible_container_ids();
                let ids = self.container_sel.selected_ids(&visible);
                if ids.is_empty() {
                    if let Some(id) = self.selected_container_id.clone() {
                        let name = self
                            .containers
                            .iter()
                            .find(|c| c.id == id)
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| id.clone());
                        self.open_confirm(
                            ConfirmAction::RemoveContainers {
                                ids: vec![id],
                                names: vec![name],
                            },
                            cx,
                        );
                    }
                } else {
                    let names = ids
                        .iter()
                        .filter_map(|id| {
                            self.containers
                                .iter()
                                .find(|c| &c.id == id)
                                .map(|c| c.name.clone())
                        })
                        .collect();
                    self.open_confirm(ConfirmAction::RemoveContainers { ids, names }, cx);
                }
            }
            Route::Images => {
                let visible = self.visible_image_ids();
                let ids = self.image_sel.selected_ids(&visible);
                if let Some(id) = ids.first() {
                    if let Some(img) = self.images.iter().find(|i| &i.id == id).cloned() {
                        let action = confirm_remove_image(&img);
                        self.open_confirm(action, cx);
                    }
                }
            }
            Route::Volumes => {
                let visible = self.visible_volume_ids();
                let names = self.volume_sel.selected_ids(&visible);
                if let Some(name) = names.first() {
                    self.open_confirm(ConfirmAction::RemoveVolume { name: name.clone() }, cx);
                }
            }
            Route::Networks => {
                let visible = self.visible_network_ids();
                let ids = self.network_sel.selected_ids(&visible);
                if let Some(id) = ids.first() {
                    if let Some(net) = self.networks.iter().find(|n| &n.id == id).cloned() {
                        if net.is_default {
                            self.push_toast(
                                ToastKind::Info,
                                t!("Rede padrão não pode ser removida").to_string(),
                                None,
                                None,
                            );
                        } else {
                            let in_use = net.in_use();
                            let containers = net.connected_count();
                            self.open_confirm(
                                ConfirmAction::RemoveNetwork {
                                    id: net.id,
                                    name: net.name,
                                    in_use,
                                    containers,
                                },
                                cx,
                            );
                        }
                    }
                }
            }
            Route::Machines => {
                let visible = self.visible_machine_ids();
                let ids = self.machine_sel.selected_ids(&visible);
                if let Some(id) = ids.first() {
                    if let Some(machine) = self
                        .machines
                        .iter()
                        .find(|m| m.effective_id() == id)
                        .cloned()
                    {
                        self.open_confirm(
                            ConfirmAction::DeleteMachine {
                                id: machine.effective_id().to_string(),
                                name: machine.name,
                            },
                            cx,
                        );
                    }
                }
            }
            _ => {}
        }
    }

    pub fn open_machine_detail(&mut self, id: String, cx: &mut Context<Self>) {
        self.navigate(Route::MachineDetail(id), cx);
    }

    pub fn cycle_panel(&mut self, forward: bool) {
        let order = [
            PanelFocus::Sidebar,
            PanelFocus::List,
            PanelFocus::Inspector,
            PanelFocus::StatusBar,
        ];
        let current = order
            .iter()
            .position(|p| *p == self.active_panel)
            .unwrap_or(1);
        let next = if forward {
            (current + 1) % order.len()
        } else {
            (current + order.len() - 1) % order.len()
        };
        self.active_panel = order[next];
        if self.active_panel == PanelFocus::List {
            let is_list = matches!(
                self.route,
                Route::Containers
                    | Route::Images
                    | Route::Volumes
                    | Route::Networks
                    | Route::Machines
            );
            if is_list {
                let count = match self.route {
                    Route::Containers => self.visible_container_ids().len(),
                    Route::Images => self.visible_image_ids().len(),
                    Route::Volumes => self.visible_volume_ids().len(),
                    Route::Networks => self.visible_network_ids().len(),
                    Route::Machines => self.visible_machine_ids().len(),
                    _ => 0,
                };
                let sel = self.current_selection_mut();
                if count > 0 && sel.focused.is_none() {
                    sel.focused = Some(0);
                    sel.anchor = Some(0);
                }
            }
        }
    }

    fn current_selection_mut(&mut self) -> &mut Selection {
        match self.route {
            Route::Containers => &mut self.container_sel,
            Route::Images => &mut self.image_sel,
            Route::Volumes => &mut self.volume_sel,
            Route::Networks => &mut self.network_sel,
            _ => &mut self.machine_sel,
        }
    }

    fn selection_is_empty(&self) -> bool {
        match self.route {
            Route::Containers => self.container_sel.is_empty(),
            Route::Images => self.image_sel.is_empty(),
            Route::Volumes => self.volume_sel.is_empty(),
            Route::Networks => self.network_sel.is_empty(),
            Route::Machines => self.machine_sel.is_empty(),
            _ => true,
        }
    }

    pub fn on_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = event.keystroke.clone();
        let key = ks.key.as_str();
        let ctrl = ks.modifiers.control && !ks.modifiers.platform;
        let alt = ks.modifiers.alt;
        let shift = ks.modifiers.shift;

        // Ctrl+Q fecha o app mesmo com overlays abertos.
        if ctrl && key.eq_ignore_ascii_case("q") {
            cx.stop_propagation();
            cx.quit();
            return;
        }

        if self.show_first_run {
            if key == "tab" {
                // Trap de foco: impede Tab de escapar para os controles atrás do modal.
                cx.stop_propagation();
                return;
            }
            if key == "escape" || key == "enter" || key == "return" {
                cx.stop_propagation();
                self.dismiss_first_run(cx);
            }
            return;
        }
        if self.show_shortcuts {
            if key == "tab" {
                cx.stop_propagation();
                return;
            }
            if key == "escape" || key == "f1" {
                cx.stop_propagation();
                self.show_shortcuts = false;
                self.focus_request = Some(self.restore_focus_target());
                cx.notify();
            }
            return;
        }
        if self.approval_dialog_open() {
            if key == "escape" {
                cx.stop_propagation();
                if let Some(id) = self.approval_dialog_id.clone() {
                    self.decide_approval(id, ApprovalDecision::Deny, cx);
                }
                return;
            }
            if key == "tab" {
                cx.stop_propagation();
                let next = if shift {
                    if self.focus_is(&FocusTarget::ApprovalDeny, window) {
                        FocusTarget::ApprovalAllow
                    } else {
                        FocusTarget::ApprovalDeny
                    }
                } else if self.focus_is(&FocusTarget::ApprovalAllow, window) {
                    FocusTarget::ApprovalDeny
                } else {
                    FocusTarget::ApprovalAllow
                };
                self.focus_request = Some(next);
                cx.notify();
                return;
            }
            if key == "enter" || key == "return" {
                cx.stop_propagation();
                if let Some(id) = self.approval_dialog_id.clone() {
                    let decision = if self.focus_is(&FocusTarget::ApprovalAllow, window) {
                        ApprovalDecision::AllowOnce
                    } else {
                        ApprovalDecision::Deny
                    };
                    self.decide_approval(id, decision, cx);
                }
                return;
            }
            return;
        }
        if self.confirm.is_some() {
            if key == "escape" {
                cx.stop_propagation();
                self.close_confirm(cx);
                return;
            }
            if key == "tab" {
                cx.stop_propagation();
                let order = self.confirm_focus_order();
                if !order.is_empty() {
                    let cur = order
                        .iter()
                        .position(|t| self.focus_is(t, window))
                        .unwrap_or(0);
                    let next = if shift {
                        (cur + order.len() - 1) % order.len()
                    } else {
                        (cur + 1) % order.len()
                    };
                    self.focus_request = Some(order[next]);
                    cx.notify();
                }
                return;
            }
            if key == "enter" || key == "return" {
                cx.stop_propagation();
                if self.focus_is(&FocusTarget::ConfirmCancel, window) {
                    self.close_confirm(cx);
                } else {
                    self.confirm_execute(cx);
                }
                return;
            }
            return;
        }
        if self.dialog.is_some() {
            if key == "escape" {
                cx.stop_propagation();
                self.close_dialog(cx);
                return;
            }
            if key == "tab" {
                cx.stop_propagation();
                let count = self.dialog_field_count().max(1);
                let cur = (0..count)
                    .find(|i| self.focus_is(&FocusTarget::DialogField(*i), window))
                    .unwrap_or(0);
                let next = if shift {
                    (cur + count - 1) % count
                } else {
                    (cur + 1) % count
                };
                self.focus_request = Some(FocusTarget::DialogField(next));
                cx.notify();
                return;
            }
            if key == "enter" || key == "return" {
                cx.stop_propagation();
                self.submit_dialog(window, cx);
                return;
            }
            return;
        }
        if self.palette_open {
            if key == "escape"
                || matches!(
                    key,
                    "up" | "down"
                        | "home"
                        | "end"
                        | "pageup"
                        | "pagedown"
                        | "tab"
                        | "enter"
                        | "return"
                )
            {
                self.on_palette_key(event, window, cx);
            }
            return;
        }
        if self.open_menu.is_some() {
            if key == "escape" {
                cx.stop_propagation();
                self.close_menu(cx);
                return;
            }
            if matches!(key, "up" | "down" | "home" | "end") {
                cx.stop_propagation();
                self.menu_move(key, cx);
                return;
            }
            if matches!(key, "enter" | "return" | "space") {
                cx.stop_propagation();
                let idx = self.menu_index;
                self.activate_menu_index(idx, cx);
                return;
            }
            if key == "tab" {
                cx.stop_propagation();
            }
            return;
        }

        // Atalhos globais (funcionam inclusive com a busca focada quando usam Ctrl).
        if ctrl && key.eq_ignore_ascii_case("k") {
            cx.stop_propagation();
            self.open_palette(cx);
            return;
        }
        if ctrl && key == "," {
            cx.stop_propagation();
            self.navigate(Route::Settings, cx);
            return;
        }
        if ctrl && shift && key.eq_ignore_ascii_case("b") {
            cx.stop_propagation();
            self.inspector_open = !self.inspector_open;
            cx.notify();
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("b") && !shift {
            cx.stop_propagation();
            self.sidebar_collapsed = !self.sidebar_collapsed;
            cx.notify();
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("f") {
            cx.stop_propagation();
            self.focus_request = Some(FocusTarget::Search);
            cx.notify();
            return;
        }
        if ctrl && shift && key.eq_ignore_ascii_case("d") {
            cx.stop_propagation();
            let next = match self.density {
                Density::Comfortable => Density::Compact,
                Density::Compact => Density::Comfortable,
            };
            self.set_density(next, cx);
            return;
        }
        if ctrl && shift && key.eq_ignore_ascii_case("l") {
            cx.stop_propagation();
            if self.route == Route::Containers {
                self.inspector_open = true;
                self.set_inspector_tab(InspectorTab::Logs, cx);
            } else if matches!(self.route, Route::MachineDetail(_)) {
                self.machine_tab = MachineTab::Logs;
                self.machine_logs_loading = true;
                if let Some(id) = self.machine_detail_id.clone() {
                    self.inflight.remove(&ResourceKind::MachineLogs);
                    self.request(BackendCommand::MachineLogs { id });
                }
                cx.notify();
            }
            return;
        }
        if ctrl && shift && key.eq_ignore_ascii_case("t") {
            cx.stop_propagation();
            if self.route == Route::Containers {
                self.inspector_open = true;
                self.set_inspector_tab(InspectorTab::Terminal, cx);
            } else if matches!(self.route, Route::MachineDetail(_)) {
                self.machine_tab = MachineTab::Terminal;
                cx.notify();
            }
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("n") {
            cx.stop_propagation();
            if !self.can_write() {
                self.announce(t!("Recursos indisponíveis").to_string());
                cx.notify();
                return;
            }
            match self.route {
                Route::Images => {
                    self.open_dialog(
                        DialogState::PullImage {
                            reference: String::new(),
                            error: None,
                            busy: false,
                        },
                        cx,
                    );
                }
                Route::Machines | Route::MachineDetail(_) => {
                    self.open_dialog(DialogState::NewMachine(MachineForm::default()), cx);
                }
                Route::Volumes => {
                    self.open_dialog(
                        DialogState::NewVolume {
                            name: String::new(),
                            driver: "local".to_string(),
                            error: None,
                        },
                        cx,
                    );
                }
                Route::Networks => {
                    self.open_dialog(
                        DialogState::NewNetwork {
                            name: String::new(),
                            driver: "bridge".to_string(),
                            subnet: String::new(),
                            gateway: String::new(),
                            error: None,
                            error_field: 0,
                        },
                        cx,
                    );
                }
                _ => {
                    self.open_dialog(DialogState::NewContainer(ContainerForm::default()), cx);
                }
            }
            return;
        }
        if key == "f1" {
            cx.stop_propagation();
            crate::views::first_run::reset_shortcuts_scroll();
            self.show_shortcuts = true;
            cx.notify();
            return;
        }
        if key == "f5" {
            cx.stop_propagation();
            self.refresh_current(cx);
            return;
        }
        if alt {
            if let Some(digit) = key.chars().next().and_then(|c| c.to_digit(10)) {
                let route = match digit {
                    1 => Some(Route::Home),
                    2 => Some(Route::Containers),
                    3 => Some(Route::Images),
                    4 => Some(Route::Volumes),
                    5 => Some(Route::Networks),
                    6 => Some(Route::Machines),
                    7 => Some(Route::Agents),
                    _ => None,
                };
                if let Some(route) = route {
                    cx.stop_propagation();
                    self.navigate(route, cx);
                    return;
                }
            }
        }
        if key == "f6" {
            cx.stop_propagation();
            self.cycle_panel(!shift);
            if self.active_panel == PanelFocus::List && self.list_mode() {
                let focused = self.current_selection_mut().focused;
                if let Some(idx) = focused {
                    self.scroll_focused_into_view(idx);
                }
            }
            self.focus_request = Some(FocusTarget::Root);
            cx.notify();
            return;
        }

        // Campo de busca focado: teclas de texto já foram consumidas pelo campo.
        if self.search_focus.is_focused(window) {
            if key == "escape" {
                cx.stop_propagation();
                if !self.search_query.is_empty() {
                    self.search_query.clear();
                    self.on_search_changed(cx);
                } else {
                    window.focus(&self.root_focus, cx);
                }
            }
            return;
        }

        if key == "/" && self.route != Route::Home {
            cx.stop_propagation();
            self.focus_request = Some(FocusTarget::Search);
            cx.notify();
            return;
        }
        if key.eq_ignore_ascii_case("r") && !ctrl && !alt && !shift {
            cx.stop_propagation();
            self.refresh_current(cx);
            return;
        }
        if key == "escape" {
            cx.stop_propagation();
            if matches!(self.route, Route::MachineDetail(_)) {
                self.navigate(Route::Machines, cx);
                return;
            }
            if self.list_mode() {
                let drawer_open = self.inspector_is_drawer(window)
                    && self.inspector_open
                    && self.has_inspector_selection();
                if drawer_open {
                    self.inspector_open = false;
                    cx.notify();
                    return;
                }
                if !self.selection_is_empty() {
                    self.clear_selections();
                    self.announce(t!("Seleção limpa").to_string());
                    cx.notify();
                    return;
                }
                if self.route == Route::Containers && self.selected_container_id.is_some() {
                    self.clear_container_inspector();
                    cx.notify();
                    return;
                }
            }
            if self.route == Route::Agents {
                if self.selected_audit.take().is_some() {
                    cx.notify();
                    return;
                }
                if self.selected_connection.take().is_some() {
                    cx.notify();
                    return;
                }
            }
            cx.notify();
            return;
        }

        if !self.list_mode() {
            return;
        }
        let visible = match self.route {
            Route::Containers => self.visible_container_ids(),
            Route::Images => self.visible_image_ids(),
            Route::Volumes => self.visible_volume_ids(),
            Route::Networks => self.visible_network_ids(),
            Route::Machines => self.visible_machine_ids(),
            _ => Vec::new(),
        };
        let count = visible.len();
        if ctrl && key.eq_ignore_ascii_case("a") {
            cx.stop_propagation();
            self.current_selection_mut().select_all_visible(&visible);
            self.announce_selection();
            cx.notify();
            return;
        }
        if ctrl && shift && key.eq_ignore_ascii_case("c") {
            cx.stop_propagation();
            let focused = self.current_selection_mut().focused;
            if let Some(id) = focused.and_then(|idx| visible.get(idx)).cloned() {
                self.copy_to_clipboard("focused-id".to_string(), id, cx);
            }
            return;
        }
        if (key == "f10" && shift) || key == "menu" || key == "contextmenu" {
            cx.stop_propagation();
            self.open_context_for_focused(cx);
            return;
        }
        if count == 0 {
            return;
        }
        match key {
            "down" | "up" | "home" | "end" | "pageup" | "pagedown" => {
                cx.stop_propagation();
                let sel = self.current_selection_mut();
                if key == "home" {
                    sel.move_to(Some(0), shift, &visible);
                } else if key == "end" {
                    sel.move_to(Some(count - 1), shift, &visible);
                } else {
                    let delta: isize = match key {
                        "down" => 1,
                        "up" => -1,
                        "pageup" => -10,
                        _ => 10,
                    };
                    sel.move_focus(delta, count, shift, &visible);
                }
                if let Some(index) = self.current_selection_mut().focused {
                    self.scroll_focused_into_view(index);
                    if shift {
                        self.announce_selection();
                    }
                }
                cx.notify();
            }
            "space" => {
                cx.stop_propagation();
                self.current_selection_mut().toggle_focused(&visible);
                if self.route == Route::Containers {
                    if let Some(index) = self.container_sel.focused {
                        if let Some(id) = visible.get(index).cloned() {
                            if self.container_sel.is_selected(&id) {
                                self.selected_container_id = Some(id);
                            } else if self.selected_container_id.as_deref() == Some(id.as_str()) {
                                self.clear_container_inspector();
                            }
                        }
                    }
                }
                self.announce_selection();
                cx.notify();
            }
            "enter" | "return" if ctrl => {
                cx.stop_propagation();
                if self.route == Route::Containers {
                    let ids: Vec<String> = self.container_sel.selected_ids(&visible);
                    let target_id = ids.first().cloned().or_else(|| {
                        self.container_sel
                            .focused
                            .and_then(|idx| visible.get(idx).cloned())
                    });
                    if let Some(id) = target_id {
                        if let Some(c) = self.containers.iter().find(|c| c.id == id).cloned() {
                            let action = if c.state.is_active() {
                                ContainerActionKind::Stop
                            } else {
                                ContainerActionKind::Start
                            };
                            self.container_action(id, c.name, action, cx);
                        }
                    }
                } else if self.route == Route::Machines {
                    if let Some(id) = self.selected_machine_id(&visible) {
                        if let Some(m) = self
                            .machines
                            .iter()
                            .find(|m| m.effective_id() == id)
                            .cloned()
                        {
                            let action = if m.state.is_running() {
                                MachineActionKind::Stop
                            } else {
                                MachineActionKind::Start
                            };
                            self.machine_action(id, m.name, action, cx);
                        }
                    }
                }
            }
            "enter" | "return" => {
                cx.stop_propagation();
                match self.route {
                    Route::Containers => {
                        if let Some(index) = self.container_sel.focused {
                            if let Some(id) = visible.get(index).cloned() {
                                self.select_container(&id, index, false, false, cx);
                                return;
                            }
                        }
                        if self.selected_container_id.is_some() {
                            self.inspector_open = true;
                            cx.notify();
                        }
                    }
                    Route::Images => {
                        if let Some(index) = self.image_sel.focused {
                            if let Some(id) = visible.get(index).cloned() {
                                self.image_sel.click(&id, index, &visible, false, false);
                                self.inspector_open = true;
                                self.announce_selection();
                                cx.notify();
                            }
                        }
                    }
                    Route::Volumes => {
                        if let Some(index) = self.volume_sel.focused {
                            if let Some(id) = visible.get(index).cloned() {
                                self.volume_sel.click(&id, index, &visible, false, false);
                                self.inspector_open = true;
                                self.announce_selection();
                                cx.notify();
                            }
                        }
                    }
                    Route::Networks => {
                        if let Some(index) = self.network_sel.focused {
                            if let Some(id) = visible.get(index).cloned() {
                                self.network_sel.click(&id, index, &visible, false, false);
                                self.inspector_open = true;
                                self.announce_selection();
                                cx.notify();
                            }
                        }
                    }
                    Route::Machines => {
                        if let Some(index) = self.machine_sel.focused {
                            if let Some(id) = visible.get(index).cloned() {
                                self.machine_sel.click(&id, index, &visible, false, false);
                                self.open_machine_detail(id, cx);
                            }
                        }
                    }
                    _ => {}
                }
            }
            "delete" => {
                cx.stop_propagation();
                self.open_remove_selected_confirm(cx);
            }
            _ => {}
        }
    }
}

impl Render for AppModel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        self.viewport_w = viewport.width.as_f32();
        self.viewport_h = viewport.height.as_f32();
        let theme = Theme::resolve(
            self.theme_mode,
            self.density,
            self.reduced_motion,
            window_appearance_dark(window),
        );
        crate::theme::update(cx, |current| {
            *current = theme;
        });
        if let Some(target) = self.focus_request.take() {
            cx.defer_in(window, move |this, window, cx| {
                if let Some(handle) = this.take_focus_handle(target) {
                    window.focus(&handle, cx);
                }
                cx.notify();
            });
        }
        crate::views::render_root(self, &theme, window, cx)
    }
}

/// Evento de auditoria serializado para copiar/exportar, já redigido no cliente.
pub fn audit_event_export_json(event: &AuditEventVm) -> Value {
    let payload = json!({
        "id": event.id,
        "ts": event.ts.map(|t| t.to_rfc3339()),
        "client": event.client,
        "session": event.session,
        "origin": event.origin,
        "action": event.capability,
        "resource": event.resource,
        "result": crate::i18n::audit_result_label(event.result),
        "policy": event.policy,
        "decision": event.decision,
        "command": event.command,
        "args": event.args_redacted,
        "durationMs": event.duration_ms,
        "exitCode": event.exit_code,
        "traceId": event.trace_id,
        "approvalId": event.approval_id,
    });
    crate::backend::view_models::redact_ui_json(&payload)
}

pub fn audit_export_jsonl(events: &[AuditEventVm]) -> String {
    events
        .iter()
        .map(|e| audit_event_export_json(e).to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn confirm_focus_order_for(has_phrase: bool) -> Vec<FocusTarget> {
    let mut order = vec![FocusTarget::ConfirmCancel];
    if has_phrase {
        order.push(FocusTarget::ConfirmPhrase);
    }
    order.push(FocusTarget::ConfirmOk);
    order
}

pub fn palette_shows_container_actions(route: &Route) -> bool {
    matches!(route, Route::Containers)
}

fn palette_group(pt: &'static str, en: &'static str) -> &'static str {
    if crate::i18n::is_pt_br() {
        pt
    } else {
        en
    }
}

pub fn confirm_phrase_for(action: &ConfirmAction) -> Option<String> {
    match action {
        ConfirmAction::SetPolicyTrusted => Some(t!("LIBERAR TUDO").to_string()),
        ConfirmAction::PruneVolumes { .. } => Some(t!("remover tudo").to_string()),
        _ => None,
    }
}

/// Diálogos de recurso exigem daemon online; editar preferência local não.
pub fn pending_dialog_requires_daemon(dialog: &DialogState) -> bool {
    !matches!(dialog, DialogState::EditSetting { .. })
}

/// Confirmações destrutivas/de recursos não podem ser abertas offline.
pub fn pending_confirm_requires_daemon(action: &ConfirmAction) -> bool {
    matches!(
        action,
        ConfirmAction::RemoveContainers { .. }
            | ConfirmAction::RemoveImage { .. }
            | ConfirmAction::RemoveVolume { .. }
            | ConfirmAction::PruneImages { .. }
            | ConfirmAction::PruneVolumes { .. }
            | ConfirmAction::RemoveNetwork { .. }
            | ConfirmAction::DeleteMachine { .. }
            | ConfirmAction::SnapshotRestore { .. }
            | ConfirmAction::SnapshotRemove { .. }
            | ConfirmAction::RevokeAllConnections
    )
}

/// Comandos da paleta que continuam válidos offline (tema, sidebar, Settings/Home).
pub fn palette_command_allowed_offline(command: &PaletteCommand) -> bool {
    match command {
        PaletteCommand::NewContainer
        | PaletteCommand::NewMachine
        | PaletteCommand::PullImage
        | PaletteCommand::CreateVolume
        | PaletteCommand::CreateNetwork
        | PaletteCommand::StartSelected
        | PaletteCommand::StopSelected
        | PaletteCommand::RestartSelected
        | PaletteCommand::OpenLogs
        | PaletteCommand::OpenTerminal
        | PaletteCommand::RemoveSelected
        | PaletteCommand::FocusContainer(_)
        | PaletteCommand::FocusImage(_)
        | PaletteCommand::FocusMachine(_)
        | PaletteCommand::OpenAgents
        | PaletteCommand::OpenAudit
        | PaletteCommand::ReviewApproval => false,
        PaletteCommand::Navigate(route) => !route.requires_daemon(),
        PaletteCommand::ToggleTheme | PaletteCommand::ToggleSidebar | PaletteCommand::Settings => {
            true
        }
    }
}

/// O inspetor só é exibido se estiver aberto E houver seleção existente.
pub fn inspector_visible(inspector_open: bool, has_selection: bool) -> bool {
    inspector_open && has_selection
}

/// Confirmação de remoção de imagem carregando o uso real (força explícita só
/// após a confirmação "Remover mesmo assim").
pub fn confirm_remove_image(image: &ImageVm) -> ConfirmAction {
    ConfirmAction::RemoveImage {
        id: image.id.clone(),
        reference: image.repo_tag(),
        in_use: image.in_use(),
        used_by: image.containers.max(image.used_by.len()),
    }
}

/// Destrava o diálogo de pull em caso de erro do backend (mantém o modal
/// aberto com mensagem acionável para o usuário tentar de novo ou cancelar).
pub fn apply_pull_error(dialog: &mut Option<DialogState>, message: &str) {
    if let Some(DialogState::PullImage { busy, error, .. }) = dialog.as_mut() {
        *busy = false;
        *error = Some(message.to_string());
    }
}

fn set_container_error(model: &mut AppModel, field: usize, err: FieldError) {
    if let Some(DialogState::NewContainer(f)) = model.dialog.as_mut() {
        f.error = Some(err);
        f.error_field = field;
    }
    model.focus_request = Some(FocusTarget::DialogField(field));
}

fn set_machine_error(model: &mut AppModel, field: usize, err: FieldError) {
    if let Some(DialogState::NewMachine(f)) = model.dialog.as_mut() {
        f.error = Some(err);
        f.error_field = field;
    }
    model.focus_request = Some(FocusTarget::DialogField(field));
}

fn set_edit_machine_error(model: &mut AppModel, field: usize, err: FieldError) {
    if let Some(DialogState::EditMachine {
        error, error_field, ..
    }) = model.dialog.as_mut()
    {
        *error = Some(err);
        *error_field = field;
    }
    model.focus_request = Some(FocusTarget::DialogField(field));
}

pub fn choose_initial_locale() -> String {
    let config_locale = fs::read_to_string(Paths::from_env().config_file)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| {
            value
                .get("general.language")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
    let env_locale = std::env::var("LC_ALL")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var("LC_MESSAGES").ok().filter(|v| !v.is_empty()))
        .or_else(|| std::env::var("LANG").ok().filter(|v| !v.is_empty()));
    crate::i18n::resolve_locale(config_locale.as_deref(), env_locale.as_deref())
}

pub fn window_appearance_dark(window: &Window) -> bool {
    matches!(
        window.appearance(),
        gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
    )
}

pub fn policy_from_str(raw: &str) -> Option<PolicyMode> {
    match raw {
        "read-only" => Some(PolicyMode::ReadOnly),
        "ask" => Some(PolicyMode::Ask),
        "trusted" => Some(PolicyMode::Trusted),
        _ => None,
    }
}

pub fn parse_setting_input(value: &str, kind: &SettingKind) -> Result<Value, FieldError> {
    match kind {
        SettingKind::Bool => match value.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "sim" | "on" => Ok(json!(true)),
            "false" | "0" | "nao" | "off" => Ok(json!(false)),
            _ => Err(FieldError::Required),
        },
        SettingKind::Int { min, max } => {
            let parsed: i64 = value.trim().parse().map_err(|_| FieldError::Required)?;
            if let Some(min) = min {
                if parsed < *min {
                    return Err(FieldError::Required);
                }
            }
            if let Some(max) = max {
                if parsed > *max {
                    return Err(FieldError::Required);
                }
            }
            Ok(json!(parsed))
        }
        SettingKind::String | SettingKind::Enum(_) => Ok(json!(value.trim())),
        SettingKind::Array => Ok(Value::Array(
            value
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| json!(s))
                .collect(),
        )),
        SettingKind::Object => serde_json::from_str(value).map_err(|_| FieldError::Required),
    }
}

pub fn validate_container_form(
    form: &ContainerForm,
    existing: &[ContainerVm],
) -> Result<(), (usize, FieldError)> {
    if let Err(e) = validate_image_ref(&form.image) {
        return Err((0, e));
    }
    if !form.name.trim().is_empty() {
        if let Err(e) = validate_container_name(&form.name) {
            return Err((1, e));
        }
        if existing.iter().any(|c| c.name == form.name.trim()) {
            return Err((1, FieldError::NameInvalid));
        }
    }
    let mut host_ports = Vec::new();
    for spec in form
        .ports
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        match parse_port_mapping(spec, &host_ports) {
            Ok(p) => host_ports.push(p.host_port),
            Err(e) => return Err((2, e)),
        }
    }
    for spec in form
        .volumes
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Err(e) = validate_volume_spec(spec) {
            return Err((3, e));
        }
    }
    for spec in form.env.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Err(e) = crate::validation::validate_env_spec(spec) {
            return Err((4, e));
        }
    }
    if !form.command.trim().is_empty() && crate::backend::rpc::shell_split(&form.command).is_err() {
        return Err((5, FieldError::CommandInvalid));
    }
    if !form.cpus.trim().is_empty() && form.cpus.trim().parse::<f32>().is_err() {
        return Err((9, FieldError::Required));
    }
    if !form.memory_mb.trim().is_empty() && form.memory_mb.trim().parse::<u64>().is_err() {
        return Err((10, FieldError::Required));
    }
    Ok(())
}

pub fn container_spec_from_form(
    form: &ContainerForm,
) -> Result<ContainerCreateSpec, (usize, FieldError)> {
    let split_list = |raw: &str| -> Vec<String> {
        raw.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    };
    let cpus = if form.cpus.trim().is_empty() {
        None
    } else {
        match form.cpus.trim().parse::<f32>() {
            Ok(v) if v > 0.0 => Some(v),
            _ => return Err((9, FieldError::Required)),
        }
    };
    let memory_mb = if form.memory_mb.trim().is_empty() {
        None
    } else {
        match form.memory_mb.trim().parse::<u64>() {
            Ok(v) if v > 0 => Some(v),
            _ => return Err((10, FieldError::Required)),
        }
    };
    Ok(ContainerCreateSpec {
        image: form.image.trim().to_string(),
        name: form.name.trim().to_string(),
        ports: split_list(&form.ports),
        volumes: split_list(&form.volumes),
        env: split_list(&form.env),
        command: (!form.command.trim().is_empty()).then(|| form.command.trim().to_string()),
        workdir: (!form.workdir.trim().is_empty()).then(|| form.workdir.trim().to_string()),
        user: (!form.user.trim().is_empty()).then(|| form.user.trim().to_string()),
        restart_policy: (!form.restart_policy.trim().is_empty())
            .then(|| form.restart_policy.trim().to_string()),
        cpus,
        memory_mb,
    })
}

pub fn validate_machine_form(
    form: &MachineForm,
    existing: &[MachineVm],
) -> Result<(), (usize, FieldError)> {
    if let Err(e) = validate_machine_name(&form.name) {
        return Err((0, e));
    }
    if existing.iter().any(|m| m.name == form.name.trim()) {
        return Err((0, FieldError::NameInvalid));
    }
    if form.distro.trim().is_empty() {
        return Err((1, FieldError::Required));
    }
    let cpus = form
        .cpus
        .trim()
        .parse::<u32>()
        .map_err(|_| (2, FieldError::CpuRange))?;
    let mem_gib = form
        .memory_gib
        .trim()
        .parse::<u64>()
        .map_err(|_| (3, FieldError::MemoryMin))?;
    let disk_gib = form
        .disk_gib
        .trim()
        .parse::<u64>()
        .map_err(|_| (4, FieldError::DiskMin))?;
    if let Err(e) = validate_machine_resources(cpus, mem_gib * 1024, disk_gib) {
        let field = match e {
            FieldError::CpuRange => 2,
            FieldError::MemoryMin => 3,
            _ => 4,
        };
        return Err((field, e));
    }
    if let Err(e) = validate_linux_user(&form.user) {
        return Err((5, e));
    }
    Ok(())
}

pub fn machine_spec_from_form(
    form: &MachineForm,
) -> Result<MachineCreateSpec, (usize, FieldError)> {
    let cpus = form
        .cpus
        .trim()
        .parse::<u32>()
        .map_err(|_| (2, FieldError::CpuRange))?;
    let mem_gib = form
        .memory_gib
        .trim()
        .parse::<u64>()
        .map_err(|_| (3, FieldError::MemoryMin))?;
    let disk_gib = form
        .disk_gib
        .trim()
        .parse::<u64>()
        .map_err(|_| (4, FieldError::DiskMin))?;
    Ok(MachineCreateSpec {
        name: form.name.trim().to_string(),
        distro: form.distro.trim().to_string(),
        cpus,
        memory_mib: mem_gib * 1024,
        disk_gib,
        user: form.user.trim().to_string(),
        forward_ssh_agent: if form.isolated {
            false
        } else {
            form.forward_ssh_agent
        },
        isolated: form.isolated,
        cloud_init: (!form.cloud_init.trim().is_empty())
            .then(|| form.cloud_init.trim().to_string()),
        ports: Vec::new(),
        mounts: Vec::new(),
    })
}

/// Resumo do engine para sidebar/status bar.
pub fn engine_summary(daemon: &DaemonStatus) -> (String, String) {
    match daemon {
        DaemonStatus::Online {
            engine_mode,
            engine_version,
            engine_reachable,
            ..
        } => {
            let mode = if engine_mode == "rootful" {
                "root"
            } else {
                "rootless"
            };
            let version = engine_version
                .as_deref()
                .map(str::trim)
                .filter(|version| !version.is_empty())
                .unwrap_or("—");
            let suffix = if *engine_reachable {
                String::new()
            } else {
                format!(" · {}", t!("aguardando engine"))
            };
            (
                t!(
                    "Podman %{version} · %{mode}",
                    version = version,
                    mode = mode
                )
                .to_string(),
                suffix,
            )
        }
        DaemonStatus::Offline { .. } => (t!("Daemon offline").to_string(), String::new()),
        DaemonStatus::Unknown => (t!("Conectando ao daemon…").to_string(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::view_models::{AuditEventVm, AuditResult};

    #[test]
    fn confirm_phrases_follow_locale() {
        let _guard = crate::i18n::locale_guard();
        crate::i18n::set_locale("pt-BR");
        assert_eq!(
            confirm_phrase_for(&ConfirmAction::SetPolicyTrusted).as_deref(),
            Some("LIBERAR TUDO")
        );
        assert_eq!(
            confirm_phrase_for(&ConfirmAction::PruneVolumes { count: 2 }).as_deref(),
            Some("remover tudo")
        );
        assert_eq!(
            confirm_phrase_for(&ConfirmAction::RevokeAllConnections),
            None
        );
        crate::i18n::set_locale("en-US");
        assert_eq!(
            confirm_phrase_for(&ConfirmAction::SetPolicyTrusted).as_deref(),
            Some("ALLOW EVERYTHING")
        );
        assert_eq!(
            confirm_phrase_for(&ConfirmAction::PruneVolumes { count: 2 }).as_deref(),
            Some("remove all")
        );
        crate::i18n::set_locale("pt-BR");
    }

    #[test]
    fn gui_prefs_roundtrip_and_permissions() {
        let _guard = crate::i18n::locale_guard();
        let dir = std::env::temp_dir().join(format!(
            "podstack-gui-prefs-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let path = dir.join("gui.json");
        let prefs = GuiPrefs {
            first_run_done: true,
            density: Some("compact".into()),
            reduced_motion: Some(true),
            theme: Some("light".into()),
        };
        save_gui_prefs(&path, &prefs).unwrap();
        let loaded = load_gui_prefs(&path);
        assert_eq!(loaded, prefs);
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn palette_entries_are_route_contextual() {
        let _guard = crate::i18n::locale_guard();
        crate::i18n::set_locale("pt-BR");
        assert!(palette_shows_container_actions(&Route::Containers));
        assert!(!palette_shows_container_actions(&Route::Settings));
        assert!(!palette_shows_container_actions(&Route::Home));
        assert!(!palette_shows_container_actions(&Route::Agents));
        assert!(Route::Settings.nav_index().is_none());
        assert_eq!(Route::Containers.nav_index(), Some(2));
    }

    #[test]
    fn confirm_focus_trap_order_is_safe_and_contained() {
        let _guard = crate::i18n::locale_guard();
        assert_eq!(
            confirm_focus_order_for(false),
            vec![FocusTarget::ConfirmCancel, FocusTarget::ConfirmOk]
        );
        assert_eq!(
            confirm_focus_order_for(true),
            vec![
                FocusTarget::ConfirmCancel,
                FocusTarget::ConfirmPhrase,
                FocusTarget::ConfirmOk
            ]
        );
        // A ordem nunca sai do modal: primeiro foco é sempre Cancelar.
        assert_eq!(confirm_focus_order_for(true)[0], FocusTarget::ConfirmCancel);
    }

    #[test]
    fn offline_disables_resource_nav_actions_and_palette_writes() {
        let _guard = crate::i18n::locale_guard();
        assert!(!Route::Home.requires_daemon());
        assert!(!Route::Settings.requires_daemon());
        for route in [
            Route::Containers,
            Route::Images,
            Route::Volumes,
            Route::Networks,
            Route::Machines,
            Route::MachineDetail("m1".into()),
            Route::Agents,
        ] {
            assert!(route.requires_daemon(), "{route:?} deveria exigir daemon");
            assert!(!palette_command_allowed_offline(&PaletteCommand::Navigate(
                route
            )));
        }
        assert!(palette_command_allowed_offline(&PaletteCommand::Navigate(
            Route::Home
        )));
        assert!(palette_command_allowed_offline(&PaletteCommand::Navigate(
            Route::Settings
        )));
        assert!(palette_command_allowed_offline(
            &PaletteCommand::ToggleTheme
        ));
        assert!(!palette_command_allowed_offline(
            &PaletteCommand::NewContainer
        ));
        assert!(!palette_command_allowed_offline(&PaletteCommand::PullImage));
        assert!(!palette_command_allowed_offline(
            &PaletteCommand::CreateVolume
        ));
        assert!(!palette_command_allowed_offline(&PaletteCommand::OpenLogs));
        assert!(!palette_command_allowed_offline(
            &PaletteCommand::RemoveSelected
        ));
    }

    #[test]
    fn offline_blocks_write_dialogs_and_confirmations() {
        let _guard = crate::i18n::locale_guard();
        assert!(pending_dialog_requires_daemon(&DialogState::NewContainer(
            ContainerForm::default()
        )));
        assert!(!pending_dialog_requires_daemon(&DialogState::EditSetting {
            key: "appearance.theme".into(),
            label: "Tema".into(),
            value: "light".into(),
            kind: SettingKind::String,
            error: None,
        }));
        assert!(pending_confirm_requires_daemon(
            &ConfirmAction::RemoveVolume { name: "v".into() }
        ));
        assert!(!pending_confirm_requires_daemon(&ConfirmAction::EnableMcp));
    }

    #[test]
    fn inspector_only_shows_with_existing_selection() {
        let _guard = crate::i18n::locale_guard();
        assert!(!inspector_visible(true, false));
        assert!(!inspector_visible(false, true));
        assert!(inspector_visible(true, true));
    }

    #[test]
    fn engine_summary_uses_engine_version_not_daemon_version() {
        let _guard = crate::i18n::locale_guard();
        crate::i18n::set_locale("pt-BR");
        let online = DaemonStatus::Online {
            version: "0.1.8".into(),
            engine_mode: "rootless".into(),
            engine_socket: "/tmp/podman.sock".into(),
            engine_reachable: true,
            engine_version: Some("6.2.1".into()),
        };
        assert_eq!(
            engine_summary(&online),
            ("Podman 6.2.1 · rootless".to_string(), String::new())
        );
        let without_version = DaemonStatus::Online {
            version: "0.1.8".into(),
            engine_mode: "rootless".into(),
            engine_socket: "/tmp/podman.sock".into(),
            engine_reachable: false,
            engine_version: None,
        };
        assert_eq!(
            engine_summary(&without_version),
            (
                "Podman — · rootless".to_string(),
                " · aguardando engine".to_string()
            )
        );
        crate::i18n::set_locale("en-US");
        assert_eq!(
            engine_summary(&without_version),
            (
                "Podman — · rootless".to_string(),
                " · waiting for engine".to_string()
            )
        );
        crate::i18n::set_locale("pt-BR");
    }

    #[test]
    fn first_run_prefs_default_not_done() {
        let _guard = crate::i18n::locale_guard();
        assert!(!GuiPrefs::default().first_run_done);
    }

    #[test]
    fn audit_export_json_redacts_secrets() {
        let _guard = crate::i18n::locale_guard();
        crate::i18n::set_locale("pt-BR");
        let event = AuditEventVm {
            id: "ev_1".into(),
            seq: 1,
            ts: None,
            client: "Claude Code".into(),
            session: "7f3a".into(),
            origin: "MCP".into(),
            capability: "containers.remove".into(),
            action_label: "remover um container".into(),
            resource: "api".into(),
            result: AuditResult::DeniedUser,
            policy: "ask".into(),
            decision: "user".into(),
            command: Some("curl -H 'Authorization: Bearer segredo123'".into()),
            args_redacted: "{\"token\":\"segredo123\"}".into(),
            duration_ms: Some(10),
            exit_code: None,
            trace_id: None,
            approval_id: None,
        };
        let value = audit_event_export_json(&event);
        let text = value.to_string();
        assert!(!text.contains("segredo123"));
        assert!(text.contains("Negada"));
        let jsonl = audit_export_jsonl(&[event]);
        assert!(!jsonl.contains("segredo123"));
    }
    #[test]
    fn pull_dialog_error_clears_busy_and_shows_message() {
        let mut dialog = Some(DialogState::PullImage {
            reference: "nginx:1.27".into(),
            error: None,
            busy: true,
        });
        apply_pull_error(&mut dialog, "PODSTACK_TIMEOUT: pull demorou");
        match dialog {
            Some(DialogState::PullImage { busy, error, .. }) => {
                assert!(!busy);
                assert_eq!(error.as_deref(), Some("PODSTACK_TIMEOUT: pull demorou"));
            }
            other => panic!("diálogo inesperado: {other:?}"),
        }
    }

    #[test]
    fn container_form_command_quotes_are_preserved_or_rejected() {
        let mut form = ContainerForm {
            image: "alpine:3.20".into(),
            command: "sh -c \"echo hello world\"".into(),
            ..ContainerForm::default()
        };
        assert!(validate_container_form(&form, &[]).is_ok());
        let spec = container_spec_from_form(&form).expect("spec");
        let params = spec.to_params();
        assert_eq!(params["command"], json!(["sh", "-c", "echo hello world"]));

        form.command = "sh -c 'echo aberto".into();
        assert_eq!(
            validate_container_form(&form, &[]),
            Err((5, FieldError::CommandInvalid))
        );
    }

    #[test]
    fn container_form_volumes_validate_and_convert_for_engine() {
        let dir = std::env::temp_dir().join(format!(
            "podstack-form-volume-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let source = dir.to_string_lossy().into_owned();
        let mut form = ContainerForm {
            image: "nginx:1.27".into(),
            volumes: format!("{source}:/data:ro"),
            ..ContainerForm::default()
        };
        assert!(validate_container_form(&form, &[]).is_ok());
        let spec = container_spec_from_form(&form).expect("spec");
        let params = spec.to_params();
        assert_eq!(
            params["mounts"][0],
            json!({"source": source, "target": "/data", "readOnly": true})
        );
        // Formas que o engine recusa (volume nomeado e caminho inexistente).
        form.volumes = "data:/data".into();
        assert_eq!(
            validate_container_form(&form, &[]),
            Err((3, FieldError::VolumeInvalid))
        );
        form.volumes = "/nao/existe/mount:/data".into();
        assert_eq!(
            validate_container_form(&form, &[]),
            Err((3, FieldError::VolumeInvalid))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn test_approval(id: &str, risk: podstack_core::policy::RiskClass) -> ApprovalVm {
        ApprovalVm {
            id: id.to_string(),
            client: "Claude Code".into(),
            session: String::new(),
            capability: "containers.remove".into(),
            action_label: "remover um container".into(),
            target: "api".into(),
            risk,
            summary: "remover api".into(),
            args_preview: "{}".into(),
            command: None,
            expires_at: Utc::now() + Duration::seconds(120),
            created_at: None,
        }
    }

    #[test]
    fn offline_to_online_recovers_status_lists_and_approvals() {
        let home = base_poll_commands(&Route::Home);
        assert!(home.iter().any(|c| c.resource() == ResourceKind::System));

        let offline = DaemonStatus::Offline {
            message: "socket ausente".into(),
            since: Utc::now(),
        };
        assert!(offline.is_offline());
        let recovery = recovery_commands(true);
        for resource in [
            ResourceKind::System,
            ResourceKind::Containers,
            ResourceKind::Images,
            ResourceKind::Volumes,
            ResourceKind::Networks,
            ResourceKind::Machines,
            ResourceKind::Settings,
            ResourceKind::Agents,
            ResourceKind::Audit,
        ] {
            assert!(
                recovery.iter().any(|c| c.resource() == resource),
                "recuperação deve revalidar {resource:?}"
            );
        }
        // Sem include_status (ACK de System já chegou), não duplica SystemStatus.
        let after_system = recovery_commands(false);
        assert!(!after_system
            .iter()
            .any(|c| c.resource() == ResourceKind::System));
        assert!(after_system
            .iter()
            .any(|c| c.resource() == ResourceKind::Agents));

        // Transição de status: Offline → Online real (nunca Unknown persistente).
        let online = DaemonStatus::Online {
            version: "0.1.8".into(),
            engine_mode: "rootless".into(),
            engine_socket: "/tmp/podman.sock".into(),
            engine_reachable: true,
            engine_version: Some("6.2.1".into()),
        };
        assert!(online.is_online());
        assert!(!online.is_offline());
        assert_eq!(engine_summary(&online).0, "Podman 6.2.1 · rootless");
    }

    #[test]
    fn settings_ack_uses_ack_value_and_clears_pending_on_error() {
        use podstack_core::policy::RiskClass;
        let mut pending = HashMap::new();
        pending.insert("agent.policy".to_string(), json!("ask"));
        pending.insert("agent.policy".to_string(), json!("read-only"));
        let mut approvals = vec![
            test_approval("a", RiskClass::Destructive),
            test_approval("b", RiskClass::Destructive),
        ];
        let mut dialog = Some("a".to_string());

        // ACK atrasado de "ask" chega antes do ACK de "read-only": não pode
        // usar o pendente mais recente nem negar aprovações.
        let (applied, denied) = apply_settings_ack(
            &mut pending,
            "agent.policy",
            Some(&json!("ask")),
            &mut approvals,
            &mut dialog,
        );
        assert_eq!(applied, Some(json!("ask")));
        assert!(denied.is_empty());
        assert_eq!(approvals.len(), 2);
        assert_eq!(dialog.as_deref(), Some("a"));
        assert_eq!(pending.get("agent.policy"), Some(&json!("read-only")));

        // ACK de "read-only" nega todas as pendências e fecha o modal.
        let (applied, denied) = apply_settings_ack(
            &mut pending,
            "agent.policy",
            Some(&json!("read-only")),
            &mut approvals,
            &mut dialog,
        );
        assert_eq!(applied, Some(json!("read-only")));
        assert_eq!(denied, vec!["a".to_string(), "b".to_string()]);
        assert!(approvals.is_empty());
        assert!(dialog.is_none());
        assert!(!pending.contains_key("agent.policy"));

        // Rollback (erro): remove o pendente sem confirmar nada.
        let mut pending = HashMap::new();
        pending.insert("agent.policy".to_string(), json!("read-only"));
        assert_eq!(
            remove_pending_setting_on_error(&mut pending, Some("settings.set:agent.policy")),
            Some("agent.policy".to_string())
        );
        assert!(pending.is_empty());

        // Sem value no ACK (compatibilidade), usa o pendente e persiste o deny.
        pending.insert("agent.policy".to_string(), json!("read-only"));
        let mut approvals = vec![test_approval("c", RiskClass::Destructive)];
        let mut dialog = Some("c".to_string());
        let (applied, denied) = apply_settings_ack(
            &mut pending,
            "agent.policy",
            None,
            &mut approvals,
            &mut dialog,
        );
        assert_eq!(applied, Some(json!("read-only")));
        assert_eq!(denied, vec!["c".to_string()]);
        assert!(approvals.is_empty());
        assert!(dialog.is_none());
    }

    #[test]
    fn offline_containers_recovery_requests_only_system_status_without_loop() {
        let commands = offline_containers_recovery_commands();
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].resource(), ResourceKind::System);
        assert!(!commands
            .iter()
            .any(|command| command.resource() == ResourceKind::Containers));
        // Enquanto SystemStatus está em voo, novas respostas de Containers não
        // duplicam requests nem reenviam ContainersList.
        let mut inflight = HashSet::new();
        assert!(reserve_inflight(&mut inflight, &commands[0]));
        for command in offline_containers_recovery_commands() {
            assert!(!reserve_inflight(&mut inflight, &command));
        }
        assert!(!inflight.contains(&ResourceKind::Containers));
        // Quando o ACK de System chega, recovery_commands(false) revalida listas.
        let after_system = recovery_commands(false);
        assert!(after_system
            .iter()
            .any(|command| command.resource() == ResourceKind::Containers));
    }

    #[test]
    fn approvals_error_preserves_state_and_stale_snapshot_ignores_decided() {
        use podstack_core::policy::RiskClass;
        let mut approvals = vec![test_approval("b", RiskClass::Destructive)];
        let mut dialog = Some("b".to_string());
        let mut decided = HashSet::new();

        // Erro transitório em AgentsLoad (None) mantém lista e modal.
        apply_agent_approvals(&mut approvals, &mut dialog, &decided, None);
        assert_eq!(approvals.len(), 1);
        assert_eq!(approvals[0].id, "b");
        assert_eq!(dialog.as_deref(), Some("b"));

        // Snapshot atrasado com A (já decidida) não ressuscita A nem troca o modal.
        decided.insert("a".to_string());
        apply_agent_approvals(
            &mut approvals,
            &mut dialog,
            &decided,
            Some(vec![
                test_approval("a", RiskClass::Destructive),
                test_approval("b", RiskClass::Destructive),
            ]),
        );
        assert_eq!(
            approvals.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            vec!["b"]
        );
        assert_eq!(dialog.as_deref(), Some("b"));

        // Depois de B decidida, snapshot antigo não reabre o modal destrutivo.
        decided.insert("b".to_string());
        apply_approvals_snapshot(
            &mut approvals,
            &mut dialog,
            &decided,
            vec![
                test_approval("a", RiskClass::Destructive),
                test_approval("b", RiskClass::Destructive),
            ],
        );
        assert!(approvals.is_empty());
        assert!(dialog.is_none());
    }

    #[test]
    fn approval_poll_runs_on_home_and_containers_without_duplicate_requests() {
        use podstack_core::policy::RiskClass;
        for route in [
            Route::Home,
            Route::Containers,
            Route::Settings,
            Route::Agents,
        ] {
            let commands = base_poll_commands(&route);
            let agents: Vec<_> = commands
                .iter()
                .filter(|command| command.resource() == ResourceKind::Agents)
                .collect();
            assert_eq!(agents.len(), 1, "rota {route:?} deve pedir aprovações 1x");
        }
        // Home e Containers pedem aprovações e também seus recursos de tela.
        let home = base_poll_commands(&Route::Home);
        assert!(home
            .iter()
            .any(|command| command.resource() == ResourceKind::Agents));
        assert!(home
            .iter()
            .any(|command| command.resource() == ResourceKind::Containers));
        let containers = base_poll_commands(&Route::Containers);
        assert!(containers
            .iter()
            .any(|command| command.resource() == ResourceKind::Agents));

        // Request em voo não é reenviado no ciclo seguinte (sem spam).
        let mut inflight = HashSet::new();
        for command in &home {
            assert!(reserve_inflight(&mut inflight, command));
        }
        for command in base_poll_commands(&Route::Home) {
            assert!(!reserve_inflight(&mut inflight, &command));
        }

        // Aprovação destrutiva detectada fora de Agentes abre o diálogo;
        // decisão remove o pedido e fecha o diálogo.
        let mut approvals = vec![test_approval("apr_1", RiskClass::Destructive)];
        let mut dialog = reconcile_approval_dialog(&approvals, None, false);
        assert_eq!(dialog.as_deref(), Some("apr_1"));
        assert_eq!(
            reconcile_approval_dialog(&approvals, dialog.as_deref(), false).as_deref(),
            Some("apr_1")
        );
        // Enquanto digita, cartão persiste sem abrir modal.
        assert_eq!(reconcile_approval_dialog(&approvals, None, true), None);

        apply_approval_decision(&mut approvals, &mut dialog, "apr_1");
        assert!(approvals.is_empty());
        assert_eq!(dialog, None);

        // Decidir outro pedido não fecha o diálogo atual.
        let mut approvals = vec![
            test_approval("a", RiskClass::Destructive),
            test_approval("b", RiskClass::Destructive),
        ];
        let mut dialog = Some("a".to_string());
        apply_approval_decision(&mut approvals, &mut dialog, "b");
        assert_eq!(approvals.len(), 1);
        assert_eq!(dialog.as_deref(), Some("a"));
    }
}
