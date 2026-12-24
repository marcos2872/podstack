// SPDX-License-Identifier: GPL-3.0-or-later
//! Estado central da aplicação GPUI, loop de eventos do backend, atalhos e
//! orquestração entre telas/pattern.

use crate::backend::backend::{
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
use gpui::{Context, FocusHandle, KeyDownEvent, Render, Window};
use podstack_core::paths::Paths;
use podstack_core::policy::ApprovalDecision;
use podstack_core::PolicyMode;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::{Duration as StdDuration, Instant};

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
}

#[derive(Clone, Debug, PartialEq)]
pub enum DaemonStatus {
    Unknown,
    Online {
        version: String,
        engine_mode: String,
        engine_socket: String,
        engine_reachable: bool,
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
    pub ssh: bool,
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
            ssh: true,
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
        error: Option<FieldError>,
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
    pub policy: PolicyVm,
    pub connections: Vec<ConnectionVm>,
    pub approvals: Vec<ApprovalVm>,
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
    pub now: DateTime<Utc>,
    pub poll_countdown: u32,
    pub poll_failures: u32,
}

impl AppModel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = choose_initial_locale();
        crate::i18n::set_locale(&locale);
        let theme = Theme::resolve(
            ThemeMode::System,
            Density::Comfortable,
            false,
            window_appearance_dark(window),
        );
        crate::theme::install(cx, theme);
        let (backend, mut rx) = BackendHandle::spawn(Paths::from_env().control_socket);
        let root_focus = cx.focus_handle();
        let search_focus = cx.focus_handle();
        let palette_focus = cx.focus_handle();
        let form_focus = (0..16).map(|_| cx.focus_handle()).collect();
        let mut model = Self {
            theme_mode: ThemeMode::System,
            density: Density::Comfortable,
            reduced_motion: false,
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
            show_first_run: true,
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
            policy: PolicyVm::default(),
            connections: Vec::new(),
            approvals: Vec::new(),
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

    pub fn request(&mut self, command: BackendCommand) -> bool {
        let kind = command.resource();
        if !self.inflight.insert(kind) {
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
            if at.elapsed() > StdDuration::from_millis(1500) {
                self.applied_at = None;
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
        match self.route.clone() {
            Route::Containers => {
                self.request(BackendCommand::ContainersList);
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
                self.request(BackendCommand::MachineDetail { id: id.clone() });
                if self.machine_tab == MachineTab::Logs {
                    self.request(BackendCommand::MachineLogs { id });
                }
            }
            Route::Agents => {
                self.request(BackendCommand::AgentsLoad);
                if self.agents_tab == AgentsTab::Audit && self.audit_follow {
                    self.request(BackendCommand::AuditQuery {
                        since: None,
                        actor: self.audit_client.clone(),
                        result: None,
                    });
                }
            }
            Route::Home => {
                self.request(BackendCommand::ContainersList);
                self.request(BackendCommand::MachinesList);
            }
            Route::Settings => {}
        }
    }

    pub fn on_backend_event(&mut self, event: BackendEvent, cx: &mut Context<Self>) {
        match event {
            BackendEvent::System {
                daemon_version,
                engine_mode,
                engine_socket,
                engine_reachable,
                rootful,
                agent_policy,
                agent_running,
            } => {
                self.inflight.remove(&ResourceKind::System);
                self.daemon = DaemonStatus::Online {
                    version: daemon_version,
                    engine_mode,
                    engine_socket,
                    engine_reachable,
                };
                self.policy.rootful = rootful;
                self.policy.server_running = agent_running;
                if let Some(mode) = policy_from_str(&agent_policy) {
                    self.policy.mode = mode;
                }
                self.last_success = Some(self.now);
            }
            BackendEvent::Containers { items } => {
                self.inflight.remove(&ResourceKind::Containers);
                self.containers = items;
                self.containers_loaded = true;
                self.last_success = Some(self.now);
                self.poll_failures = 0;
                if matches!(self.daemon, DaemonStatus::Offline { .. }) {
                    self.daemon = DaemonStatus::Unknown;
                }
                let visible = self.visible_container_ids();
                self.container_sel.retain_existing(&visible);
                if let Some(selected) = self.selected_container_id.clone() {
                    if !self.containers.iter().any(|c| c.id == selected) {
                        self.selected_container_id = None;
                        self.container_inspect = None;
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
                    self.machine_detail = Some(detail);
                    self.machine_detail_error = None;
                }
            }
            BackendEvent::MachineLogs { id, lines } => {
                self.inflight.remove(&ResourceKind::Logs);
                if self.machine_detail_id.as_deref() == Some(id.as_str())
                    || matches!(&self.route, Route::MachineDetail(route_id) if route_id == &id)
                {
                    self.machine_logs = lines;
                    self.machine_logs_loading = false;
                }
            }
            BackendEvent::MachineSnapshots { id, snapshots } => {
                if let Some(detail) = self.machine_detail.as_mut() {
                    if detail.machine.effective_id() == id {
                        detail.snapshots = snapshots;
                    }
                }
            }
            BackendEvent::MachinePorts { id, ports } => {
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
                self.approvals = approvals;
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
                self.approvals = items;
                self.after_approvals_changed(cx);
            }
            BackendEvent::Audit { events } => {
                self.inflight.remove(&ResourceKind::Audit);
                self.audit = events;
                self.audit_loaded = true;
            }
            BackendEvent::ApprovalDecided { id, decision } => {
                self.inflight.remove(&ResourceKind::Approvals);
                self.approvals.retain(|a| a.id != id);
                if self.approval_dialog_id.as_deref() == Some(id.as_str()) {
                    self.approval_dialog_id = None;
                }
                if decision == ApprovalDecision::Deny {
                    self.announce("Ação de agente negada".to_string());
                } else {
                    self.announce("Ação de agente permitida".to_string());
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
                        format!("Recurso indisponível neste daemon: {method}"),
                    );
                }
            }
            BackendEvent::Offline { resource, message } => {
                self.inflight.remove(&resource);
                self.poll_failures = self.poll_failures.saturating_add(1);
                let was_online = !self.daemon.is_offline();
                self.daemon = DaemonStatus::Offline {
                    message: message.clone(),
                    since: self.now,
                };
                if was_online {
                    self.add_recent(
                        RecentKind::Danger,
                        format!("Daemon indisponível: {message}"),
                    );
                    self.announce("Daemon offline".to_string());
                }
            }
            BackendEvent::ActionError {
                resource,
                action,
                error,
            } => {
                self.inflight.remove(&resource);
                if error.is_offline() {
                    self.daemon = DaemonStatus::Offline {
                        message: error.message.clone(),
                        since: self.now,
                    };
                }
                if let Some(action) = action.as_deref() {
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
                self.add_recent(RecentKind::Danger, title.clone());
                self.push_toast(ToastKind::Danger, title, Some(error.message.clone()), None);
                self.last_error = Some(error);
            }
        }
        cx.notify();
    }

    fn on_completed(&mut self, done: Completed, cx: &mut Context<Self>) {
        self.inflight.remove(&done.resource);
        self.pending_container_actions.clear();
        self.machine_pending.clear();
        let (kind, title) = crate::i18n::completion_text(&done.action, &done.target);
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
                self.request(BackendCommand::SettingsLoad);
                self.request(BackendCommand::AgentsLoad);
            }
            _ => {}
        }
        cx.notify();
    }

    fn after_approvals_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.approval_dialog_id.clone() {
            if !self.approvals.iter().any(|a| a.id == id) {
                self.approval_dialog_id = None;
            }
        }
        if self.approval_dialog_id.is_none() {
            let typing =
                self.dialog.is_some() || self.palette_open || !self.search_query.is_empty();
            if let Some(first) = self.approvals.first().cloned() {
                if first.is_destructive() && !typing {
                    self.approval_dialog_id = Some(first.id.clone());
                    self.focus_request = Some(FocusTarget::ApprovalDeny);
                    self.announce(format!("Aprovação pendente: {}", first.title()));
                }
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
                "appearance.density" => {
                    if let Some(value) = setting.value.as_str() {
                        self.density = if value == "compact" {
                            Density::Compact
                        } else {
                            Density::Comfortable
                        };
                    }
                }
                "appearance.reducedMotion" => {
                    if let Some(value) = setting.value.as_bool() {
                        self.reduced_motion = value;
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
        if self.route != route {
            self.search_query.clear();
            self.open_menu = None;
        }
        self.route = route;
        self.container_sel.clear();
        self.image_sel.clear();
        self.volume_sel.clear();
        self.network_sel.clear();
        self.machine_sel.clear();
        self.selected_connection = None;
        self.selected_audit = None;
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

    fn clear_selections(&mut self) {
        self.container_sel.clear();
        self.image_sel.clear();
        self.volume_sel.clear();
        self.network_sel.clear();
        self.machine_sel.clear();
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
                self.announce(format!("Logs conectados: {id}"));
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

    fn announce_selection(&mut self) {
        let n = self.container_sel.len();
        let message = match n {
            0 => "Seleção limpa".to_string(),
            1 => "1 recurso selecionado".to_string(),
            other => format!("{other} recursos selecionados"),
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
        let label = match action {
            ContainerActionKind::Start => "Iniciando…",
            ContainerActionKind::Stop => "Parando…",
            ContainerActionKind::Restart => "Reiniciando…",
            ContainerActionKind::Pause => "Pausando…",
            ContainerActionKind::Unpause => "Retomando…",
        };
        self.pending_container_actions
            .insert(id.clone(), label.to_string());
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
                .insert(id.clone(), "Aguarde…".to_string());
            self.send(BackendCommand::ContainerAction { id, name, action });
        }
        cx.notify();
    }

    pub fn open_confirm(&mut self, action: ConfirmAction, cx: &mut Context<Self>) {
        let phrase = match &action {
            ConfirmAction::SetPolicyTrusted => Some("LIBERAR TUDO".to_string()),
            ConfirmAction::PruneVolumes { .. } => Some("remover tudo".to_string()),
            _ => None,
        };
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
        self.focus_request = Some(FocusTarget::Root);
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
                self.container_sel.clear();
                self.selected_container_id = None;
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
                self.send(BackendCommand::SettingsSet {
                    key: "agent.mcp.enabled".to_string(),
                    value: json!(true),
                });
            }
            ConfirmAction::DisableMcp { .. } => {
                self.send(BackendCommand::SettingsSet {
                    key: "agent.mcp.enabled".to_string(),
                    value: json!(false),
                });
                for approval in self.approvals.clone() {
                    self.send(BackendCommand::DecideApproval {
                        id: approval.id,
                        decision: ApprovalDecision::Deny,
                    });
                }
            }
            ConfirmAction::SetPolicyTrusted => {
                self.send(BackendCommand::SettingsSet {
                    key: "agent.policy".to_string(),
                    value: json!("trusted"),
                });
            }
        }
        self.confirm = None;
        self.focus_request = Some(FocusTarget::Root);
        cx.notify();
    }

    pub fn open_dialog(&mut self, dialog: DialogState, cx: &mut Context<Self>) {
        self.dialog = Some(dialog);
        self.focus_request = Some(FocusTarget::DialogField(0));
        cx.notify();
    }

    pub fn close_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        self.focus_request = Some(FocusTarget::Root);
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
                        *error = Some(err);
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
                    self.send(BackendCommand::SettingsSet { key, value });
                    self.dialog = None;
                    self.focus_request = Some(FocusTarget::Root);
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
        self.focus_request = Some(FocusTarget::Palette);
        cx.notify();
    }

    pub fn close_palette(&mut self, cx: &mut Context<Self>) {
        self.palette_open = false;
        self.palette_query.clear();
        self.palette_index = 0;
        self.focus_request = Some(FocusTarget::Root);
        cx.notify();
    }

    pub fn palette_entries(&self) -> Vec<PaletteEntry> {
        let mut out = Vec::new();
        let has_selection = !self.container_sel.is_empty();
        let sel_id = self
            .selected_container_id
            .clone()
            .or_else(|| self.container_sel.selected.iter().next().cloned());
        if let Some(id) = sel_id {
            let name = self
                .containers
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.name.clone())
                .unwrap_or_else(|| id.clone());
            out.push(PaletteEntry {
                group: "Ações",
                label: "Iniciar selecionado".into(),
                hint: "Ctrl+Enter".into(),
                command: PaletteCommand::StartSelected,
            });
            out.push(PaletteEntry {
                group: "Ações",
                label: "Parar selecionado".into(),
                hint: String::new(),
                command: PaletteCommand::StopSelected,
            });
            out.push(PaletteEntry {
                group: "Ações",
                label: "Reiniciar selecionado".into(),
                hint: String::new(),
                command: PaletteCommand::RestartSelected,
            });
            out.push(PaletteEntry {
                group: "Ações",
                label: format!("Abrir logs de {name}"),
                hint: "Ctrl+Shift+L".into(),
                command: PaletteCommand::OpenLogs,
            });
            out.push(PaletteEntry {
                group: "Ações",
                label: format!("Abrir terminal de {name}"),
                hint: "Ctrl+Shift+T".into(),
                command: PaletteCommand::OpenTerminal,
            });
            if has_selection {
                out.push(PaletteEntry {
                    group: "Ações",
                    label: "Remover selecionado…".into(),
                    hint: "Delete".into(),
                    command: PaletteCommand::RemoveSelected,
                });
            }
        }
        for (label, hint, command) in [
            ("Novo container", "Ctrl+N", PaletteCommand::NewContainer),
            ("Nova máquina", "", PaletteCommand::NewMachine),
            ("Puxar imagem", "", PaletteCommand::PullImage),
            ("Criar volume", "", PaletteCommand::CreateVolume),
            ("Criar rede", "", PaletteCommand::CreateNetwork),
            ("Alternar tema", "", PaletteCommand::ToggleTheme),
            ("Recolher sidebar", "Ctrl+B", PaletteCommand::ToggleSidebar),
        ] {
            out.push(PaletteEntry {
                group: "Ações",
                label: label.to_string(),
                hint: hint.to_string(),
                command,
            });
        }
        if !self.approvals.is_empty() {
            out.push(PaletteEntry {
                group: "Ações",
                label: "Revisar aprovação pendente…".into(),
                hint: String::new(),
                command: PaletteCommand::ReviewApproval,
            });
        }
        for (route, label) in [
            (Route::Home, "Início"),
            (Route::Containers, "Containers"),
            (Route::Images, "Imagens"),
            (Route::Volumes, "Volumes"),
            (Route::Networks, "Redes"),
            (Route::Machines, "Máquinas"),
            (Route::Agents, "Agentes"),
            (Route::Settings, "Configurações"),
        ] {
            out.push(PaletteEntry {
                group: "Ir para",
                label: label.into(),
                hint: String::new(),
                command: PaletteCommand::Navigate(route),
            });
        }
        out.push(PaletteEntry {
            group: "Ir para",
            label: "Abrir Agentes".into(),
            hint: "Alt+7".into(),
            command: PaletteCommand::OpenAgents,
        });
        out.push(PaletteEntry {
            group: "Ir para",
            label: "Abrir Auditoria".into(),
            hint: String::new(),
            command: PaletteCommand::OpenAudit,
        });
        if self.daemon.is_online() || !self.containers.is_empty() {
            for c in self.containers.iter().take(30) {
                out.push(PaletteEntry {
                    group: "Containers",
                    label: c.name.clone(),
                    hint: c.image.clone(),
                    command: PaletteCommand::FocusContainer(c.id.clone()),
                });
            }
            for i in self.images.iter().take(20) {
                out.push(PaletteEntry {
                    group: "Imagens",
                    label: i.repo_tag(),
                    hint: String::new(),
                    command: PaletteCommand::FocusImage(i.id.clone()),
                });
            }
            for m in self.machines.iter().take(20) {
                out.push(PaletteEntry {
                    group: "Máquinas",
                    label: m.name.clone(),
                    hint: m.distro.clone(),
                    command: PaletteCommand::FocusMachine(m.effective_id().to_string()),
                });
            }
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
        self.focus_request = Some(FocusTarget::Root);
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
                self.theme_mode = match self.theme_mode {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::System,
                    ThemeMode::System => ThemeMode::Dark,
                };
                self.announce("Tema alterado".to_string());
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
        let entries = self.filtered_palette();
        match key {
            "escape" => {
                cx.stop_propagation();
                self.close_palette(cx);
                return;
            }
            "down" => {
                cx.stop_propagation();
                if !entries.is_empty() {
                    self.palette_index = (self.palette_index + 1) % entries.len();
                }
                cx.notify();
                return;
            }
            "up" => {
                cx.stop_propagation();
                if !entries.is_empty() {
                    self.palette_index = self.palette_index.saturating_sub(1);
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
                if !entries.is_empty() {
                    self.palette_index = (self.palette_index + 1) % entries.len();
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        if let TextKeyOutcome::Edited = handle_text_key(event, &mut self.palette_query, cx) {
            self.palette_index = 0;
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
        self.send(BackendCommand::DecideApproval {
            id: id.clone(),
            decision,
        });
        if decision == ApprovalDecision::Deny
            && self.approval_dialog_id.as_deref() == Some(id.as_str())
        {
            self.approval_dialog_id = None;
            self.focus_request = Some(FocusTarget::Root);
        }
        cx.notify();
    }

    pub fn deny_all_approvals(&mut self, cx: &mut Context<Self>) {
        for approval in self.approvals.clone() {
            self.send(BackendCommand::DecideApproval {
                id: approval.id,
                decision: ApprovalDecision::Deny,
            });
        }
        self.approval_dialog_id = None;
        self.focus_request = Some(FocusTarget::Root);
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
        let events: Vec<Value> = crate::filter::filter_audit(
            &self.audit,
            &self.search_query,
            self.audit_filter,
            self.audit_client.as_deref(),
        )
        .iter()
        .map(|e| {
            json!({
                "id": e.id,
                "ts": e.ts.map(|t| t.to_rfc3339()),
                "client": e.client,
                "session": e.session,
                "action": e.capability,
                "resource": e.resource,
                "result": e.result.label_key(),
                "policy": e.policy,
                "args": e.args_redacted,
                "durationMs": e.duration_ms,
            })
        })
        .collect();
        let jsonl = events
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(jsonl));
        self.push_toast(
            ToastKind::Success,
            "Auditoria copiada".to_string(),
            Some("JSONL redigido no clipboard".to_string()),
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
        let ttl = match kind {
            ToastKind::Danger => 8,
            _ => 4,
        };
        let expires_at = if action.is_some() {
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
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(value));
        self.copied_key = Some(key);
        self.announce("Copiado".to_string());
        cx.notify();
    }

    pub fn take_focus_handle(&mut self, target: FocusTarget) -> Option<FocusHandle> {
        match target {
            FocusTarget::Root => Some(self.root_focus.clone()),
            FocusTarget::Search => Some(self.search_focus.clone()),
            FocusTarget::Palette => Some(self.palette_focus.clone()),
            FocusTarget::DialogField(idx) => self.form_focus.get(idx).cloned(),
            FocusTarget::ApprovalDeny => Some(self.approval_deny_focus.clone()),
            FocusTarget::ApprovalAllow => Some(self.approval_allow_focus.clone()),
            FocusTarget::ConfirmCancel => Some(self.confirm_cancel_focus.clone()),
            FocusTarget::ConfirmOk => Some(self.confirm_ok_focus.clone()),
            FocusTarget::ConfirmPhrase => Some(self.confirm_phrase_focus.clone()),
        }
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
        visible.first().cloned()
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

    pub fn open_context_menu(
        &mut self,
        target: ContextMenuTarget,
        kind: MenuKind,
        x: f32,
        y: f32,
        cx: &mut Context<Self>,
    ) {
        self.open_menu = Some(OpenMenu {
            target: Some(target),
            x,
            y,
            kind,
        });
        cx.notify();
    }

    pub fn open_toolbar_menu(&mut self, kind: MenuKind, cx: &mut Context<Self>) {
        let window_w = 1200.0_f32;
        let width = tokens::size::MENU_MAX_W;
        self.open_menu = Some(OpenMenu {
            target: None,
            x: (window_w - width - 24.0).max(0.0),
            y: 108.0,
            kind,
        });
        cx.notify();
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
                    let mut form = ContainerForm::default();
                    form.image = img.repo_tag();
                    self.open_dialog(DialogState::NewContainer(form), cx);
                }
            }
            ContextMenuAction::ImageRemove(id) => {
                if let Some(img) = self.images.iter().find(|i| i.id == id).cloned() {
                    self.open_confirm(
                        ConfirmAction::RemoveImage {
                            id: img.id.clone(),
                            reference: img.repo_tag(),
                            in_use: img.in_use(),
                            used_by: img.containers.max(img.used_by.len()),
                        },
                        cx,
                    );
                }
            }
            ContextMenuAction::VolumeRemove(name) => {
                self.open_confirm(ConfirmAction::RemoveVolume { name }, cx);
            }
            ContextMenuAction::NetworkRemove(id) => {
                if let Some(net) = self.networks.iter().find(|n| n.id == id).cloned() {
                    self.open_confirm(
                        ConfirmAction::RemoveNetwork {
                            id: net.id,
                            name: net.name,
                            in_use: !net.containers.is_empty(),
                            containers: net.containers.len(),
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
        self.focus_request = Some(FocusTarget::Root);
        cx.notify();
    }

    pub fn machine_action(
        &mut self,
        id: String,
        name: String,
        action: MachineActionKind,
        cx: &mut Context<Self>,
    ) {
        let label = match action {
            MachineActionKind::Start => "Iniciando…",
            MachineActionKind::Stop => "Parando…",
            MachineActionKind::Restart => "Reiniciando…",
        };
        self.machine_pending.insert(id.clone(), label.to_string());
        self.send(BackendCommand::MachineAction { id, name, action });
        cx.notify();
    }

    pub fn set_setting_value(&mut self, key: String, value: Value, cx: &mut Context<Self>) {
        self.send(BackendCommand::SettingsSet { key, value });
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
                label: setting.key,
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
                        self.open_confirm(
                            ConfirmAction::RemoveImage {
                                id: img.id.clone(),
                                reference: img.repo_tag(),
                                in_use: img.in_use(),
                                used_by: img.containers.max(img.used_by.len()),
                            },
                            cx,
                        );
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
                        self.open_confirm(
                            ConfirmAction::RemoveNetwork {
                                id: net.id,
                                name: net.name,
                                in_use: !net.containers.is_empty(),
                                containers: net.containers.len(),
                            },
                            cx,
                        );
                    }
                }
            }
            Route::Machines => {
                let visible = self.visible_machine_ids();
                if let Some(id) = self.selected_machine_id(&visible) {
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
        let order = [PanelFocus::Sidebar, PanelFocus::List, PanelFocus::Inspector];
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

        if self.show_first_run {
            if key == "escape" || key == "enter" || key == "return" {
                cx.stop_propagation();
                self.show_first_run = false;
                self.focus_request = Some(FocusTarget::Root);
                cx.notify();
            }
            return;
        }
        if self.show_shortcuts {
            if key == "escape" || key == "f1" {
                cx.stop_propagation();
                self.show_shortcuts = false;
                self.focus_request = Some(FocusTarget::Root);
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
                window.focus_next(cx);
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
                window.focus_next(cx);
            }
            return;
        }
        if self.dialog.is_some() {
            if key == "escape" {
                cx.stop_propagation();
                self.close_dialog(cx);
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
            return;
        }
        if self.open_menu.is_some() {
            if key == "escape" {
                cx.stop_propagation();
                self.open_menu = None;
                self.focus_request = Some(FocusTarget::Root);
                cx.notify();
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
        if ctrl && key.eq_ignore_ascii_case("b") && !shift {
            cx.stop_propagation();
            self.sidebar_collapsed = !self.sidebar_collapsed;
            cx.notify();
            return;
        }
        if ctrl && shift && key.eq_ignore_ascii_case("b") {
            cx.stop_propagation();
            self.inspector_open = !self.inspector_open;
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
            self.density = match self.density {
                Density::Comfortable => Density::Compact,
                Density::Compact => Density::Comfortable,
            };
            cx.notify();
            return;
        }
        if ctrl && shift && key.eq_ignore_ascii_case("l") {
            cx.stop_propagation();
            if self.route == Route::Containers {
                self.inspector_open = true;
                self.set_inspector_tab(InspectorTab::Logs, cx);
            }
            return;
        }
        if ctrl && shift && key.eq_ignore_ascii_case("t") {
            cx.stop_propagation();
            if self.route == Route::Containers {
                self.inspector_open = true;
                self.set_inspector_tab(InspectorTab::Terminal, cx);
            }
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("q") {
            cx.stop_propagation();
            cx.quit();
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("n") {
            cx.stop_propagation();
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
            if self.approval_dialog_id.is_some() {
                self.approval_dialog_id = None;
            } else if !self.selection_is_empty() {
                self.clear_selections();
                self.announce("Seleção limpa".to_string());
            } else if matches!(self.route, Route::MachineDetail(_)) {
                self.navigate(Route::Machines, cx);
                return;
            } else if self.route == Route::Agents && self.selected_audit.is_some() {
                self.selected_audit = None;
            } else if self.route == Route::Agents && self.selected_connection.is_some() {
                self.selected_connection = None;
            } else if self.route == Route::Containers && self.inspector_open {
                if self.inspector_is_drawer(window) {
                    self.inspector_open = false;
                } else {
                    self.selected_container_id = None;
                }
            }
            cx.notify();
            return;
        }

        let list_mode = matches!(
            self.route,
            Route::Containers | Route::Images | Route::Volumes | Route::Networks | Route::Machines
        );
        if !list_mode {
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
                let focused = self.current_selection_mut().focused;
                if self.route == Route::Containers {
                    if let Some(index) = focused {
                        if let Some(id) = visible.get(index).cloned() {
                            self.select_container(&id, index, false, shift, cx);
                        }
                    }
                } else if self.route == Route::Machines {
                    if let Some(index) = focused {
                        if let Some(id) = visible.get(index).cloned() {
                            self.machine_sel.anchor = Some(index);
                            let _ = id;
                        }
                    }
                }
                cx.notify();
            }
            "space" => {
                cx.stop_propagation();
                self.current_selection_mut().toggle_focused(&visible);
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
                if self.route == Route::Containers {
                    self.inspector_open = true;
                    self.focus_request = Some(FocusTarget::Root);
                } else if self.route == Route::Machines {
                    if let Some(id) = self.selected_machine_id(&visible) {
                        self.navigate(Route::MachineDetail(id), cx);
                    }
                }
                cx.notify();
            }
            "delete" | "backspace" if !ctrl && !shift => {
                cx.stop_propagation();
                self.open_remove_selected_confirm(cx);
            }
            _ => {}
        }
    }
}

impl Render for AppModel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
    "pt-BR".to_string()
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
        ssh: form.ssh,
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
            version,
            engine_reachable,
            ..
        } => {
            let mode = if engine_mode == "rootful" {
                "root"
            } else {
                "rootless"
            };
            let suffix = if *engine_reachable {
                String::new()
            } else {
                " · aguardando engine".to_string()
            };
            (format!("Podman {version} · {mode}"), suffix)
        }
        DaemonStatus::Offline { .. } => ("Daemon offline".to_string(), String::new()),
        DaemonStatus::Unknown => ("Conectando ao daemon…".to_string(), String::new()),
    }
}
