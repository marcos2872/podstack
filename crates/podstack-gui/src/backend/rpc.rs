// SPDX-License-Identifier: GPL-3.0-or-later
//! Cliente RPC actor rodando em thread/tokio próprios; a UI só recebe eventos
//! pelo canal e nunca bloqueia em I/O.

use crate::backend::view_models::{
    parse_approvals, parse_audit_events, parse_connections, parse_container_inspect,
    parse_containers, parse_files, parse_images, parse_logs, parse_machine_detail,
    parse_machine_ports, parse_machines, parse_networks, parse_settings, parse_settings_values,
    parse_snapshots, parse_stats_result, parse_volumes, ApprovalVm, AuditEventVm, ConnectionVm,
    ContainerInspectVm, ContainerVm, FileEntryVm, ImageVm, LogLine, MachineDetailVm, MachinePortVm,
    MachineVm, NetworkVm, PolicyVm, SettingVm, SnapshotVm, StatsVm, VolumeVm,
};
use crate::components::toast::ToastKind;
use podstack_core::policy::ApprovalDecision;
use podstack_core::Settings;
use podstack_protocol::{code_name, codes, RpcClient, RpcError};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

/// Identifica o recurso cuja carga/ação gerou o evento (para limpar `inflight`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceKind {
    System,
    Containers,
    Images,
    Volumes,
    Networks,
    Machines,
    MachineDetail,
    MachineSnapshots,
    MachinePorts,
    Inspect,
    Logs,
    MachineLogs,
    Stats,
    Files,
    Agents,
    Connections,
    Approvals,
    Audit,
    Settings,
    Terminal,
}

/// Erro RPC já mapeado para a UI (código estável + mensagem + remediação).
#[derive(Clone, Debug, PartialEq)]
pub struct ErrorInfo {
    pub method: String,
    pub code: String,
    pub rpc_code: i32,
    pub message: String,
    pub remediation: Option<String>,
    pub retryable: bool,
}

impl ErrorInfo {
    pub fn from_rpc(method: &str, err: &RpcError) -> Self {
        let remediation = err
            .data
            .as_ref()
            .and_then(|d| {
                d.get("remediation")
                    .or_else(|| d.get("hint"))
                    .or_else(|| d.get("detail"))
                    .and_then(Value::as_str)
            })
            .map(crate::backend::view_models::redact_ui_text);
        let retryable = err
            .data
            .as_ref()
            .and_then(|d| d.get("retryable"))
            .and_then(Value::as_bool)
            .unwrap_or(matches!(
                err.code,
                codes::PODSTACK_DAEMON_UNAVAILABLE | codes::PODSTACK_TIMEOUT
            ));
        Self {
            method: method.to_string(),
            code: code_name(err.code).to_string(),
            rpc_code: err.code,
            message: crate::backend::view_models::redact_ui_text(&err.message),
            remediation,
            retryable,
        }
    }

    pub fn is_unavailable(&self) -> bool {
        self.rpc_code == codes::JSONRPC_METHOD_NOT_FOUND
            || self.rpc_code == codes::PODSTACK_NOT_IMPLEMENTED
    }

    pub fn is_offline(&self) -> bool {
        self.rpc_code == codes::PODSTACK_DAEMON_UNAVAILABLE
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerActionKind {
    Start,
    Stop,
    Restart,
    Pause,
    Unpause,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineActionKind {
    Start,
    Stop,
    Restart,
}

#[derive(Clone, Debug)]
pub struct ContainerCreateSpec {
    pub image: String,
    pub name: String,
    pub ports: Vec<String>,
    pub volumes: Vec<String>,
    pub env: Vec<String>,
    pub command: Option<String>,
    pub workdir: Option<String>,
    pub user: Option<String>,
    pub restart_policy: Option<String>,
    pub cpus: Option<f32>,
    pub memory_mb: Option<u64>,
}

fn port_specs_to_params(specs: &[String]) -> Vec<Value> {
    specs
        .iter()
        .map(
            |spec| match crate::validation::parse_port_mapping(spec, &[]) {
                Ok(port) => json!({
                    "hostPort": port.host_port,
                    "containerPort": port.container_port,
                    "protocol": port.protocol,
                    "hostIp": port.host_ip,
                }),
                Err(_) => json!(spec),
            },
        )
        .collect()
}

fn volume_specs_to_mounts(specs: &[String]) -> Vec<Value> {
    specs
        .iter()
        .map(|spec| match crate::validation::parse_volume_spec(spec) {
            Ok((source, target, read_only)) => json!({
                "source": source,
                "target": target,
                "readOnly": read_only,
            }),
            Err(_) => json!(spec),
        })
        .collect()
}

fn machine_update_params(id: &str, cpus: u32, memory_mib: u64, disk_gib: u64) -> Value {
    json!({
        "id": id,
        "cpus": cpus,
        "memoryBytes": memory_mib.saturating_mul(1024 * 1024),
        "diskBytes": disk_gib.saturating_mul(1024 * 1024 * 1024),
    })
}

fn machine_ports_payload(ports: &[MachinePortVm]) -> Vec<Value> {
    ports
        .iter()
        .map(|p| {
            json!({
                "hostPort": p.host_port,
                "guestPort": p.guest_port,
                "protocol": p.protocol,
                "exposeLan": p.bind_lan,
                "label": p.label,
            })
        })
        .collect()
}

impl ContainerCreateSpec {
    pub fn to_params(&self) -> Value {
        let mut map = Map::new();
        map.insert("image".into(), json!(self.image));
        if !self.name.trim().is_empty() {
            map.insert("name".into(), json!(self.name.trim()));
        }
        if !self.ports.is_empty() {
            map.insert("ports".into(), json!(port_specs_to_params(&self.ports)));
        }
        if !self.volumes.is_empty() {
            map.insert(
                "mounts".into(),
                json!(volume_specs_to_mounts(&self.volumes)),
            );
        }
        if !self.env.is_empty() {
            map.insert("env".into(), json!(self.env));
        }
        if let Some(command) = self.command.as_ref().filter(|s| !s.trim().is_empty()) {
            // Comando inválido é barrado na validação do formulário; fallback
            // mantém um único argv para não quebrar chamadas diretas.
            let parts = shell_split(command).unwrap_or_else(|_| vec![command.trim().to_string()]);
            map.insert("command".into(), json!(parts));
        }
        if let Some(workdir) = self.workdir.as_ref().filter(|s| !s.is_empty()) {
            map.insert("workDir".into(), json!(workdir));
        }
        if let Some(user) = self.user.as_ref().filter(|s| !s.is_empty()) {
            map.insert("user".into(), json!(user));
        }
        if let Some(policy) = self.restart_policy.as_ref().filter(|s| !s.is_empty()) {
            map.insert("restartPolicy".into(), json!(policy));
        }
        if let Some(cpus) = self.cpus {
            map.insert("cpus".into(), json!(cpus));
        }
        if let Some(memory_mb) = self.memory_mb {
            map.insert("memoryMb".into(), json!(memory_mb));
        }
        Value::Object(map)
    }
}

/// Erro de divisão shell-like do campo de comando.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellSplitError {
    UnclosedQuote,
    DanglingEscape,
}

/// Divide um comando em argv respeitando aspas simples/duplas e escapes,
/// sem invocar shell. Aspas vazias preservam um argumento vazio.
pub fn shell_split(input: &str) -> Result<Vec<String>, ShellSplitError> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut quote: Option<char> = None;
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        match quote {
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            Some('"') => match ch {
                '"' => quote = None,
                '\\' => match chars.next() {
                    // Dentro de aspas duplas o shell só trata `\` como escape
                    // antes de `"`, `\`, `$`, `` ` `` e newline; nos demais
                    // casos a barra invertida é literal.
                    Some(next) if matches!(next, '"' | '\\' | '$' | '`' | '\n') => {
                        current.push(next)
                    }
                    Some(next) => {
                        current.push('\\');
                        current.push(next);
                    }
                    None => return Err(ShellSplitError::DanglingEscape),
                },
                other => current.push(other),
            },
            Some(_) => unreachable!("apenas aspas simples/duplas são abertas"),
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    has_token = true;
                }
                '\\' => match chars.next() {
                    Some(next) => {
                        current.push(next);
                        has_token = true;
                    }
                    None => return Err(ShellSplitError::DanglingEscape),
                },
                c if c.is_whitespace() => {
                    if has_token {
                        args.push(std::mem::take(&mut current));
                        has_token = false;
                    }
                }
                c => {
                    current.push(c);
                    has_token = true;
                }
            },
        }
    }
    if quote.is_some() {
        return Err(ShellSplitError::UnclosedQuote);
    }
    if has_token {
        args.push(current);
    }
    Ok(args)
}

#[derive(Clone, Debug)]
pub struct NetworkCreateSpec {
    pub name: String,
    pub driver: String,
    pub subnet: Option<String>,
    pub gateway: Option<String>,
}

impl NetworkCreateSpec {
    pub fn to_params(&self) -> Value {
        let mut map = Map::new();
        map.insert("name".into(), json!(self.name));
        map.insert("driver".into(), json!(self.driver));
        if let Some(s) = self.subnet.as_ref().filter(|s| !s.is_empty()) {
            map.insert("subnet".into(), json!(s));
        }
        if let Some(g) = self.gateway.as_ref().filter(|s| !s.is_empty()) {
            map.insert("gateway".into(), json!(g));
        }
        Value::Object(map)
    }
}

#[derive(Clone, Debug)]
pub struct MachineCreateSpec {
    pub name: String,
    pub distro: String,
    pub cpus: u32,
    pub memory_mib: u64,
    pub disk_gib: u64,
    pub user: String,
    pub forward_ssh_agent: bool,
    pub isolated: bool,
    pub cloud_init: Option<String>,
    pub ports: Vec<String>,
    pub mounts: Vec<String>,
}

impl MachineCreateSpec {
    pub fn to_params(&self) -> Value {
        let mut map = Map::new();
        map.insert("distro".into(), json!(self.distro));
        map.insert("name".into(), json!(self.name));
        map.insert("cpus".into(), json!(self.cpus));
        map.insert(
            "memoryBytes".into(),
            json!(self.memory_mib.saturating_mul(1024 * 1024)),
        );
        map.insert(
            "diskBytes".into(),
            json!(self.disk_gib.saturating_mul(1024 * 1024 * 1024)),
        );
        map.insert("user".into(), json!(self.user));
        map.insert("forwardSshAgent".into(), json!(self.forward_ssh_agent));
        map.insert("isolated".into(), json!(self.isolated));
        if let Some(cloud_init) = self.cloud_init.as_ref().filter(|s| !s.trim().is_empty()) {
            map.insert("userData".into(), json!(cloud_init));
        }
        if !self.ports.is_empty() {
            map.insert("ports".into(), json!(port_specs_to_params(&self.ports)));
        }
        if !self.mounts.is_empty() {
            map.insert("mounts".into(), json!(volume_specs_to_mounts(&self.mounts)));
        }
        Value::Object(map)
    }
}

#[derive(Clone, Debug)]
pub enum TerminalTarget {
    ContainerExec {
        id: String,
    },
    MachineSsh {
        host: String,
        port: u16,
        user: String,
    },
}

impl TerminalTarget {
    pub fn argv(&self) -> Vec<String> {
        match self {
            TerminalTarget::ContainerExec { id } => {
                let bin =
                    std::env::var("PODSTACK_CLI_BIN").unwrap_or_else(|_| "podstack".to_string());
                vec![
                    bin,
                    "container".into(),
                    "exec".into(),
                    "-it".into(),
                    id.clone(),
                ]
            }
            TerminalTarget::MachineSsh { host, port, user } => vec![
                "ssh".into(),
                "-p".into(),
                port.to_string(),
                format!("{user}@{host}"),
            ],
        }
    }
}

#[derive(Clone, Debug)]
pub enum BackendCommand {
    SystemStatus,
    ContainersList,
    ImagesList,
    VolumesList,
    NetworksList,
    MachinesList,
    MachineDetail {
        id: String,
    },
    MachineLogs {
        id: String,
    },
    MachineSnapshots {
        id: String,
    },
    MachinePorts {
        id: String,
    },
    MachineFiles {
        id: String,
        path: String,
    },
    ContainerInspect {
        id: String,
    },
    ContainerLogs {
        id: String,
        tail: u32,
    },
    ContainerStats {
        id: String,
        previous: Option<StatsVm>,
    },
    ContainerFiles {
        id: String,
        path: String,
    },
    ContainerAction {
        id: String,
        name: String,
        action: ContainerActionKind,
    },
    RemoveContainers {
        ids: Vec<String>,
        volumes: bool,
    },
    CreateContainer(ContainerCreateSpec),
    PullImage {
        reference: String,
    },
    RemoveImage {
        id: String,
        reference: String,
        force: bool,
    },
    PruneImages,
    CreateVolume {
        name: String,
        driver: String,
    },
    RemoveVolume {
        name: String,
    },
    PruneVolumes,
    CreateNetwork(NetworkCreateSpec),
    RemoveNetwork {
        id: String,
        name: String,
    },
    CreateMachine(MachineCreateSpec),
    MachineAction {
        id: String,
        name: String,
        action: MachineActionKind,
    },
    DeleteMachine {
        id: String,
        name: String,
    },
    CloneMachine {
        id: String,
        source_name: String,
        name: String,
    },
    UpdateMachine {
        id: String,
        name: String,
        cpus: u32,
        memory_mib: u64,
        disk_gib: u64,
    },
    SnapshotCreate {
        id: String,
        name: String,
        snapshot: String,
    },
    SnapshotRestore {
        id: String,
        name: String,
        snapshot: String,
    },
    SnapshotRemove {
        id: String,
        snapshot: String,
    },
    SetPorts {
        id: String,
        name: String,
        ports: Vec<MachinePortVm>,
    },
    SettingsLoad,
    SettingsSet {
        key: String,
        value: Value,
    },
    AgentsLoad,
    ConnectionsLoad,
    ApprovalsLoad,
    DecideApproval {
        id: String,
        decision: ApprovalDecision,
    },
    RevokeConnection {
        id: String,
    },
    RevokeAllConnections,
    AuditQuery {
        since: Option<String>,
        actor: Option<String>,
        result: Option<String>,
    },
    OpenTerminal {
        target: TerminalTarget,
        label: String,
    },
}

impl BackendCommand {
    pub fn resource(&self) -> ResourceKind {
        match self {
            BackendCommand::SystemStatus => ResourceKind::System,
            BackendCommand::ContainersList
            | BackendCommand::ContainerAction { .. }
            | BackendCommand::RemoveContainers { .. }
            | BackendCommand::CreateContainer(_) => ResourceKind::Containers,
            BackendCommand::ImagesList
            | BackendCommand::PullImage { .. }
            | BackendCommand::RemoveImage { .. }
            | BackendCommand::PruneImages => ResourceKind::Images,
            BackendCommand::VolumesList
            | BackendCommand::CreateVolume { .. }
            | BackendCommand::RemoveVolume { .. }
            | BackendCommand::PruneVolumes => ResourceKind::Volumes,
            BackendCommand::NetworksList
            | BackendCommand::CreateNetwork(_)
            | BackendCommand::RemoveNetwork { .. } => ResourceKind::Networks,
            BackendCommand::MachinesList
            | BackendCommand::CreateMachine(_)
            | BackendCommand::MachineAction { .. }
            | BackendCommand::DeleteMachine { .. }
            | BackendCommand::CloneMachine { .. }
            | BackendCommand::UpdateMachine { .. } => ResourceKind::Machines,
            BackendCommand::MachineDetail { .. } => ResourceKind::MachineDetail,
            BackendCommand::MachineLogs { .. } => ResourceKind::MachineLogs,
            BackendCommand::MachineSnapshots { .. } => ResourceKind::MachineSnapshots,
            BackendCommand::MachinePorts { .. } | BackendCommand::SetPorts { .. } => {
                ResourceKind::MachinePorts
            }
            BackendCommand::MachineFiles { .. } | BackendCommand::ContainerFiles { .. } => {
                ResourceKind::Files
            }
            BackendCommand::ContainerInspect { .. } => ResourceKind::Inspect,
            BackendCommand::ContainerLogs { .. } => ResourceKind::Logs,
            BackendCommand::ContainerStats { .. } => ResourceKind::Stats,
            BackendCommand::SnapshotCreate { .. }
            | BackendCommand::SnapshotRestore { .. }
            | BackendCommand::SnapshotRemove { .. } => ResourceKind::MachineSnapshots,
            BackendCommand::SettingsLoad | BackendCommand::SettingsSet { .. } => {
                ResourceKind::Settings
            }
            BackendCommand::AgentsLoad => ResourceKind::Agents,
            BackendCommand::ConnectionsLoad
            | BackendCommand::RevokeConnection { .. }
            | BackendCommand::RevokeAllConnections => ResourceKind::Connections,
            BackendCommand::ApprovalsLoad | BackendCommand::DecideApproval { .. } => {
                ResourceKind::Approvals
            }
            BackendCommand::AuditQuery { .. } => ResourceKind::Audit,
            BackendCommand::OpenTerminal { .. } => ResourceKind::Terminal,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ToastInfo {
    pub kind: ToastKind,
    pub title: String,
    pub body: Option<String>,
}

/// Conclusão de uma ação mutável (a UI gera o toast localizado).
#[derive(Clone, Debug)]
pub struct Completed {
    pub resource: ResourceKind,
    pub action: String,
    pub target: String,
    /// Valor efetivamente confirmado pelo daemon em `settings.set` (ACK).
    pub value: Option<Value>,
}

#[derive(Clone, Debug)]
pub enum BackendEvent {
    System {
        daemon_version: String,
        engine_mode: String,
        engine_socket: String,
        engine_reachable: bool,
        engine_version: Option<String>,
        rootful: bool,
        agent_policy: String,
        agent_running: bool,
    },
    Containers {
        items: Vec<ContainerVm>,
    },
    ContainerInspect {
        id: String,
        inspect: ContainerInspectVm,
    },
    ContainerLogs {
        id: String,
        lines: Vec<LogLine>,
    },
    ContainerStats {
        id: String,
        stats: StatsVm,
    },
    ContainerFiles {
        id: String,
        path: String,
        entries: Vec<FileEntryVm>,
    },
    Images {
        items: Vec<ImageVm>,
    },
    Volumes {
        items: Vec<VolumeVm>,
    },
    Networks {
        items: Vec<NetworkVm>,
    },
    Machines {
        items: Vec<MachineVm>,
    },
    MachineDetail {
        id: String,
        detail: Box<MachineDetailVm>,
    },
    MachineLogs {
        id: String,
        lines: Vec<LogLine>,
    },
    MachineSnapshots {
        id: String,
        snapshots: Vec<SnapshotVm>,
    },
    MachinePorts {
        id: String,
        ports: Vec<MachinePortVm>,
    },
    MachineFiles {
        id: String,
        path: String,
        entries: Vec<FileEntryVm>,
    },
    Settings {
        settings: Vec<SettingVm>,
        local_fallback: bool,
    },
    Agent {
        policy: PolicyVm,
        connections: Vec<ConnectionVm>,
        /// `None` quando `agent.approvals.list` falhou de forma transitória
        /// (preserva a lista/modal já carregados em vez de limpar).
        approvals: Option<Vec<ApprovalVm>>,
    },
    Connections {
        items: Vec<ConnectionVm>,
    },
    Approvals {
        items: Vec<ApprovalVm>,
    },
    Audit {
        events: Vec<AuditEventVm>,
    },
    ApprovalDecided {
        id: String,
        decision: ApprovalDecision,
    },
    Completed(Completed),
    Toast(ToastInfo),
    /// Método ainda não existe no daemon: estado esvaziado + aviso.
    MethodUnavailable {
        resource: ResourceKind,
        method: String,
    },
    Offline {
        resource: ResourceKind,
        message: String,
    },
    ActionError {
        resource: ResourceKind,
        action: Option<String>,
        error: ErrorInfo,
    },
}

/// Handle clonável para enviar comandos ao ator de backend.
#[derive(Clone)]
pub struct BackendHandle {
    tx: UnboundedSender<BackendCommand>,
}

impl BackendHandle {
    pub fn send(&self, command: BackendCommand) -> bool {
        self.tx.send(command).is_ok()
    }

    /// Cria o par handle + stream de eventos e inicia a thread do runtime.
    pub fn spawn(socket: PathBuf) -> (Self, UnboundedReceiver<BackendEvent>) {
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<BackendCommand>();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel::<BackendEvent>();
        let socket = Arc::new(socket);
        std::thread::Builder::new()
            .name("podstack-gui-rpc".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                let Ok(runtime) = runtime else {
                    let _ = ev_tx.send(BackendEvent::Offline {
                        resource: ResourceKind::System,
                        message: "falha ao iniciar runtime tokio do backend".into(),
                    });
                    return;
                };
                runtime.block_on(async move {
                    while let Some(command) = cmd_rx.recv().await {
                        let socket = socket.clone();
                        let ev_tx = ev_tx.clone();
                        tokio::spawn(async move {
                            execute_command(socket, command, ev_tx).await;
                        });
                    }
                });
            })
            .ok();
        (Self { tx: cmd_tx }, ev_rx)
    }
}

/// Extrai `engine.version` de `system.status`, ignorando nulos/vazios.
pub(crate) fn parse_engine_version(engine: &Value) -> Option<String> {
    engine
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .map(str::to_string)
}

async fn rpc_call(socket: &Path, method: &str, params: Value) -> Result<Value, RpcError> {
    let mut client = RpcClient::connect(socket).await?;
    let timeout = podstack_protocol::operation_timeout(method, &params)
        .unwrap_or_else(|| Duration::from_secs(20));
    client = client.with_timeout(Some(timeout));
    client.call(method, params).await
}

fn emit_error(
    tx: &UnboundedSender<BackendEvent>,
    resource: ResourceKind,
    method: &str,
    action: Option<String>,
    err: RpcError,
) {
    let info = ErrorInfo::from_rpc(method, &err);
    if info.is_offline() {
        let _ = tx.send(BackendEvent::Offline {
            resource,
            message: info.message,
        });
    } else if info.is_unavailable() {
        let _ = tx.send(BackendEvent::MethodUnavailable {
            resource,
            method: method.to_string(),
        });
        // Ação sobre método inexistente também é reportada para não ficar em loading.
        if let Some(action) = action {
            let _ = tx.send(BackendEvent::ActionError {
                resource,
                action: Some(action),
                error: info,
            });
        }
    } else {
        let _ = tx.send(BackendEvent::ActionError {
            resource,
            action,
            error: info,
        });
    }
}

async fn list_call(
    socket: &Path,
    tx: &UnboundedSender<BackendEvent>,
    resource: ResourceKind,
    method: &str,
    params: Value,
) -> Option<Value> {
    match rpc_call(socket, method, params).await {
        Ok(value) => Some(value),
        Err(err) => {
            emit_error(tx, resource, method, None, err);
            None
        }
    }
}

async fn execute_command(
    socket: Arc<PathBuf>,
    command: BackendCommand,
    tx: UnboundedSender<BackendEvent>,
) {
    let socket = socket.as_path();
    let resource = command.resource();
    match command {
        BackendCommand::SystemStatus => {
            let Some(value) = list_call(socket, &tx, resource, "system.status", json!({})).await
            else {
                return;
            };
            let engine = value.get("engine").cloned().unwrap_or(Value::Null);
            let agent = value.get("agent").cloned().unwrap_or(Value::Null);
            let daemon_version = value
                .get("daemonVersion")
                .and_then(Value::as_str)
                .unwrap_or("—")
                .to_string();
            let engine_mode = engine
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("rootless")
                .to_string();
            let engine_socket = engine
                .get("socket")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let engine_reachable = engine
                .get("reachable")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let engine_version = parse_engine_version(&engine);
            let agent_policy = agent
                .get("policy")
                .and_then(Value::as_str)
                .unwrap_or("trusted")
                .to_string();
            let agent_running = agent
                .get("mcpRunning")
                .or_else(|| agent.get("running"))
                .and_then(Value::as_bool)
                .unwrap_or_else(|| {
                    agent
                        .get("enabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                });
            let _ = tx.send(BackendEvent::System {
                daemon_version,
                engine_mode: engine_mode.clone(),
                engine_socket,
                engine_reachable,
                engine_version,
                rootful: engine_mode == "rootful",
                agent_policy,
                agent_running,
            });
        }
        BackendCommand::ContainersList => {
            if let Some(value) = list_call(
                socket,
                &tx,
                resource,
                "containers.list",
                json!({"all": true}),
            )
            .await
            {
                let items = parse_containers(&value);
                let _ = tx.send(BackendEvent::Containers { items });
            }
        }
        BackendCommand::ImagesList => {
            if let Some(value) = list_call(socket, &tx, resource, "images.list", json!({})).await {
                let _ = tx.send(BackendEvent::Images {
                    items: parse_images(&value),
                });
            }
        }
        BackendCommand::VolumesList => {
            if let Some(value) = list_call(socket, &tx, resource, "volumes.list", json!({})).await {
                let _ = tx.send(BackendEvent::Volumes {
                    items: parse_volumes(&value),
                });
            }
        }
        BackendCommand::NetworksList => {
            if let Some(value) = list_call(socket, &tx, resource, "networks.list", json!({})).await
            {
                let _ = tx.send(BackendEvent::Networks {
                    items: parse_networks(&value),
                });
            }
        }
        BackendCommand::MachinesList => {
            if let Some(value) = list_call(socket, &tx, resource, "machines.list", json!({})).await
            {
                let _ = tx.send(BackendEvent::Machines {
                    items: parse_machines(&value),
                });
            }
        }
        BackendCommand::MachineDetail { id } => {
            let Some(value) =
                list_call(socket, &tx, resource, "machines.get", json!({"id": id})).await
            else {
                return;
            };
            let machine = parse_machines(&value)
                .into_iter()
                .next()
                .unwrap_or_else(|| {
                    crate::backend::view_models::parse_machine_from_get(&value, &id)
                });
            let detail = parse_machine_detail(machine, &value);
            let _ = tx.send(BackendEvent::MachineDetail {
                id,
                detail: Box::new(detail),
            });
        }
        BackendCommand::MachineLogs { id } => {
            if let Some(value) = list_call(
                socket,
                &tx,
                resource,
                "machines.console.read",
                json!({"id": id, "tailBytes": 64 * 1024}),
            )
            .await
            {
                let _ = tx.send(BackendEvent::MachineLogs {
                    id,
                    lines: parse_logs(&value),
                });
            }
        }
        BackendCommand::MachineSnapshots { id } => {
            if let Some(value) = list_call(
                socket,
                &tx,
                resource,
                "machines.snapshots.list",
                json!({"id": id}),
            )
            .await
            {
                let _ = tx.send(BackendEvent::MachineSnapshots {
                    id,
                    snapshots: parse_snapshots(&value),
                });
            }
        }
        BackendCommand::MachinePorts { id } => {
            if let Some(value) = list_call(
                socket,
                &tx,
                resource,
                "machines.ports.list",
                json!({"id": id}),
            )
            .await
            {
                let _ = tx.send(BackendEvent::MachinePorts {
                    id,
                    ports: parse_machine_ports(&value),
                });
            }
        }
        BackendCommand::MachineFiles { id, path } => {
            if let Some(value) = list_call(
                socket,
                &tx,
                resource,
                "machines.files.list",
                json!({"id": id, "path": path}),
            )
            .await
            {
                let entries = parse_files(&value, &path);
                let _ = tx.send(BackendEvent::MachineFiles { id, path, entries });
            }
        }
        BackendCommand::ContainerInspect { id } => {
            if let Some(value) = list_call(
                socket,
                &tx,
                resource,
                "containers.inspect",
                json!({"id": id}),
            )
            .await
            {
                let inspect = parse_container_inspect(&value);
                let _ = tx.send(BackendEvent::ContainerInspect { id, inspect });
            }
        }
        BackendCommand::ContainerLogs { id, tail } => {
            if let Some(value) = list_call(
                socket,
                &tx,
                resource,
                "containers.logs.subscribe",
                json!({"id": id, "tail": tail, "follow": false}),
            )
            .await
            {
                let _ = tx.send(BackendEvent::ContainerLogs {
                    id,
                    lines: parse_logs(&value),
                });
            }
        }
        BackendCommand::ContainerStats { id, previous } => {
            if let Some(value) = list_call(
                socket,
                &tx,
                resource,
                "containers.stats.subscribe",
                json!({"id": id, "follow": false}),
            )
            .await
            {
                let stats = parse_stats_result(&value, previous.as_ref());
                let _ = tx.send(BackendEvent::ContainerStats { id, stats });
            }
        }
        BackendCommand::ContainerFiles { id, path } => {
            if let Some(value) = list_call(
                socket,
                &tx,
                resource,
                "containers.files.list",
                json!({"id": id, "path": path}),
            )
            .await
            {
                let entries = parse_files(&value, &path);
                let _ = tx.send(BackendEvent::ContainerFiles { id, path, entries });
            }
        }
        BackendCommand::ContainerAction { id, name, action } => {
            let (method, action_code) = match action {
                ContainerActionKind::Start => ("containers.start", "container.start"),
                ContainerActionKind::Stop => ("containers.stop", "container.stop"),
                ContainerActionKind::Restart => ("containers.restart", "container.restart"),
                ContainerActionKind::Pause => ("containers.pause", "container.pause"),
                ContainerActionKind::Unpause => ("containers.unpause", "container.unpause"),
            };
            match rpc_call(socket, method, json!({"id": id})).await {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Containers,
                        action: action_code.to_string(),
                        target: name,
                        value: None,
                    }));
                }
                Err(err) => emit_error(&tx, resource, method, Some(action_code.to_string()), err),
            }
        }
        BackendCommand::RemoveContainers { ids, volumes } => {
            let mut failed = false;
            for id in &ids {
                match rpc_call(
                    socket,
                    "containers.remove",
                    json!({"id": id, "force": true, "volumes": volumes}),
                )
                .await
                {
                    Ok(_) => {}
                    Err(err) => {
                        failed = true;
                        emit_error(
                            &tx,
                            resource,
                            "containers.remove",
                            Some("container.remove".to_string()),
                            err,
                        );
                        break;
                    }
                }
            }
            if !failed {
                let _ = tx.send(BackendEvent::Completed(Completed {
                    resource: ResourceKind::Containers,
                    action: "container.remove".to_string(),
                    target: ids.len().to_string(),
                    value: None,
                }));
            }
        }
        BackendCommand::CreateContainer(spec) => {
            let target = if spec.name.trim().is_empty() {
                spec.image.clone()
            } else {
                spec.name.trim().to_string()
            };
            match rpc_call(socket, "containers.create", spec.to_params()).await {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Containers,
                        action: "container.create".to_string(),
                        target,
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "containers.create",
                    Some("container.create".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::PullImage { reference } => {
            match rpc_call(socket, "images.pull", json!({"reference": reference})).await {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Images,
                        action: "image.pull".to_string(),
                        target: reference,
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "images.pull",
                    Some("image.pull".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::RemoveImage {
            id,
            reference,
            force,
        } => match rpc_call(socket, "images.remove", json!({"id": id, "force": force})).await {
            Ok(_) => {
                let _ = tx.send(BackendEvent::Completed(Completed {
                    resource: ResourceKind::Images,
                    action: "image.remove".to_string(),
                    target: reference,
                    value: None,
                }));
            }
            Err(err) => emit_error(
                &tx,
                resource,
                "images.remove",
                Some("image.remove".to_string()),
                err,
            ),
        },
        BackendCommand::PruneImages => match rpc_call(socket, "images.prune", json!({})).await {
            Ok(value) => {
                let removed = value
                    .get("removed")
                    .or_else(|| value.get("count"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let _ = tx.send(BackendEvent::Completed(Completed {
                    resource: ResourceKind::Images,
                    action: "image.prune".to_string(),
                    target: removed.to_string(),
                    value: None,
                }));
            }
            Err(err) => emit_error(
                &tx,
                resource,
                "images.prune",
                Some("image.prune".to_string()),
                err,
            ),
        },
        BackendCommand::CreateVolume { name, driver } => {
            match rpc_call(
                socket,
                "volumes.create",
                json!({"name": name, "driver": driver}),
            )
            .await
            {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Volumes,
                        action: "volume.create".to_string(),
                        target: name,
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "volumes.create",
                    Some("volume.create".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::RemoveVolume { name } => {
            match rpc_call(
                socket,
                "volumes.remove",
                json!({"name": name, "force": true}),
            )
            .await
            {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Volumes,
                        action: "volume.remove".to_string(),
                        target: name,
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "volumes.remove",
                    Some("volume.remove".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::PruneVolumes => match rpc_call(socket, "volumes.prune", json!({})).await {
            Ok(value) => {
                let removed = value
                    .get("removed")
                    .or_else(|| value.get("count"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let _ = tx.send(BackendEvent::Completed(Completed {
                    resource: ResourceKind::Volumes,
                    action: "volume.prune".to_string(),
                    target: removed.to_string(),
                    value: None,
                }));
            }
            Err(err) => emit_error(
                &tx,
                resource,
                "volumes.prune",
                Some("volume.prune".to_string()),
                err,
            ),
        },
        BackendCommand::CreateNetwork(spec) => {
            let target = spec.name.clone();
            match rpc_call(socket, "networks.create", spec.to_params()).await {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Networks,
                        action: "network.create".to_string(),
                        target,
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "networks.create",
                    Some("network.create".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::RemoveNetwork { id, name } => {
            match rpc_call(socket, "networks.remove", json!({"id": id, "name": name})).await {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Networks,
                        action: "network.remove".to_string(),
                        target: name,
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "networks.remove",
                    Some("network.remove".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::CreateMachine(spec) => {
            let name = spec.name.clone();
            match rpc_call(socket, "machines.create", spec.to_params()).await {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Machines,
                        action: "machine.create".to_string(),
                        target: name,
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "machines.create",
                    Some("machine.create".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::MachineAction { id, name, action } => {
            let (method, code) = match action {
                MachineActionKind::Start => ("machines.start", "machine.start"),
                MachineActionKind::Stop => ("machines.stop", "machine.stop"),
                MachineActionKind::Restart => ("machines.restart", "machine.restart"),
            };
            match rpc_call(socket, method, json!({"id": id})).await {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Machines,
                        action: code.to_string(),
                        target: name,
                        value: None,
                    }));
                }
                Err(err) => emit_error(&tx, resource, method, Some(code.to_string()), err),
            }
        }
        BackendCommand::DeleteMachine { id, name } => {
            match rpc_call(socket, "machines.delete", json!({"id": id})).await {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Machines,
                        action: "machine.delete".to_string(),
                        target: name,
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "machines.delete",
                    Some("machine.delete".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::CloneMachine {
            id,
            source_name,
            name,
        } => match rpc_call(socket, "machines.clone", json!({"id": id, "name": name})).await {
            Ok(_) => {
                let _ = tx.send(BackendEvent::Completed(Completed {
                    resource: ResourceKind::Machines,
                    action: "machine.clone".to_string(),
                    target: format!("{source_name} → {name}"),
                    value: None,
                }));
            }
            Err(err) => emit_error(
                &tx,
                resource,
                "machines.clone",
                Some("machine.clone".to_string()),
                err,
            ),
        },
        BackendCommand::UpdateMachine {
            id,
            name,
            cpus,
            memory_mib,
            disk_gib,
        } => {
            match rpc_call(
                socket,
                "machines.update",
                machine_update_params(&id, cpus, memory_mib, disk_gib),
            )
            .await
            {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Machines,
                        action: "machine.update".to_string(),
                        target: name,
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "machines.update",
                    Some("machine.update".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::SnapshotCreate { id, name, snapshot } => {
            match rpc_call(
                socket,
                "machines.snapshots.create",
                json!({"id": id, "name": snapshot}),
            )
            .await
            {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::MachineDetail,
                        action: "snapshot.create".to_string(),
                        target: format!("{name} · {snapshot}"),
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "machines.snapshots.create",
                    Some("snapshot.create".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::SnapshotRestore { id, name, snapshot } => {
            match rpc_call(
                socket,
                "machines.snapshots.restore",
                json!({"id": id, "name": snapshot}),
            )
            .await
            {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::MachineDetail,
                        action: "snapshot.restore".to_string(),
                        target: format!("{name} · {snapshot}"),
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "machines.snapshots.restore",
                    Some("snapshot.restore".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::SnapshotRemove { id, snapshot } => {
            match rpc_call(
                socket,
                "machines.snapshots.remove",
                json!({"id": id, "name": snapshot}),
            )
            .await
            {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::MachineDetail,
                        action: "snapshot.remove".to_string(),
                        target: snapshot,
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "machines.snapshots.remove",
                    Some("snapshot.remove".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::SetPorts { id, name, ports } => {
            match rpc_call(
                socket,
                "machines.ports.set",
                json!({"id": id, "ports": machine_ports_payload(&ports)}),
            )
            .await
            {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::MachineDetail,
                        action: "ports.set".to_string(),
                        target: name,
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "machines.ports.set",
                    Some("ports.set".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::SettingsLoad => {
            let get = rpc_call(socket, "settings.get", json!({})).await;
            let schema = rpc_call(socket, "settings.schema", json!({})).await;
            let mut get_value: Option<Value> = None;
            let mut schema_value: Option<Value> = None;
            let mut unavailable_count = 0;
            match get {
                Ok(v) => get_value = Some(v),
                Err(e) => {
                    let info = ErrorInfo::from_rpc("settings.get", &e);
                    if info.is_unavailable() {
                        unavailable_count += 1;
                    } else {
                        emit_error(&tx, resource, "settings.get", None, e);
                        return;
                    }
                }
            }
            match schema {
                Ok(v) => schema_value = Some(v),
                Err(e) => {
                    let info = ErrorInfo::from_rpc("settings.schema", &e);
                    if info.is_unavailable() {
                        unavailable_count += 1;
                    } else {
                        emit_error(&tx, resource, "settings.schema", None, e);
                        return;
                    }
                }
            }
            let local_fallback = unavailable_count == 2;
            if unavailable_count > 0 && !local_fallback {
                let method = if get_value.is_none() {
                    "settings.get"
                } else {
                    "settings.schema"
                };
                let _ = tx.send(BackendEvent::MethodUnavailable {
                    resource,
                    method: method.to_string(),
                });
            }
            let settings = parse_settings(schema_value.as_ref(), get_value.as_ref());
            let _ = tx.send(BackendEvent::Settings {
                settings,
                local_fallback,
            });
        }
        BackendCommand::SettingsSet { key, value } => {
            let key_for_error = key.clone();
            let value_for_ack = value.clone();
            match rpc_call(socket, "settings.set", json!({"key": key, "value": value})).await {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Settings,
                        action: "settings.set".to_string(),
                        target: key_for_error,
                        value: Some(value_for_ack),
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "settings.set",
                    Some(format!("settings.set:{}", key_for_error)),
                    err,
                ),
            }
        }
        BackendCommand::AgentsLoad => {
            let values = match rpc_call(socket, "settings.get", json!({})).await {
                Ok(v) => parse_settings_values(&v),
                Err(err) => {
                    let info = ErrorInfo::from_rpc("settings.get", &err);
                    if info.is_offline() {
                        let _ = tx.send(BackendEvent::Offline {
                            resource,
                            message: info.message,
                        });
                        return;
                    }
                    if info.is_unavailable() {
                        let _ = tx.send(BackendEvent::MethodUnavailable {
                            resource,
                            method: "settings.get".to_string(),
                        });
                    } else {
                        emit_error(&tx, resource, "settings.get", None, err);
                        return;
                    }
                    Settings::defaults()
                        .to_json()
                        .as_object()
                        .cloned()
                        .unwrap_or_default()
                }
            };
            let mut policy = crate::backend::view_models::policy_from_settings(&values);
            if let Ok(status) = rpc_call(socket, "system.status", json!({})).await {
                if let Some(agent) = status.get("agent") {
                    if let Some(running) = agent
                        .get("mcpRunning")
                        .or_else(|| agent.get("running"))
                        .and_then(Value::as_bool)
                    {
                        policy.server_running = running;
                    }
                    if let Some(enabled) = agent.get("enabled").and_then(Value::as_bool) {
                        policy.server_enabled = enabled;
                    }
                    // A política efetiva vem dos settings (`settings.get`), que
                    // são a mesma fonte usada pelo daemon em `agent.policy.get`.
                }
            }
            let connections = match rpc_call(socket, "agent.connections.list", json!({})).await {
                Ok(v) => parse_connections(&v),
                Err(err) => {
                    let info = ErrorInfo::from_rpc("agent.connections.list", &err);
                    if info.is_unavailable() {
                        let _ = tx.send(BackendEvent::MethodUnavailable {
                            resource: ResourceKind::Connections,
                            method: "agent.connections.list".to_string(),
                        });
                        Vec::new()
                    } else if info.is_offline() {
                        let _ = tx.send(BackendEvent::Offline {
                            resource,
                            message: info.message,
                        });
                        return;
                    } else {
                        emit_error(
                            &tx,
                            ResourceKind::Connections,
                            "agent.connections.list",
                            None,
                            err,
                        );
                        Vec::new()
                    }
                }
            };
            let approvals = match rpc_call(socket, "agent.approvals.list", json!({})).await {
                Ok(v) => Some(parse_approvals(&v, chrono::Utc::now())),
                Err(err) => {
                    let info = ErrorInfo::from_rpc("agent.approvals.list", &err);
                    if info.is_unavailable() {
                        let _ = tx.send(BackendEvent::MethodUnavailable {
                            resource: ResourceKind::Approvals,
                            method: "agent.approvals.list".to_string(),
                        });
                        Some(Vec::new())
                    } else if info.is_offline() {
                        let _ = tx.send(BackendEvent::Offline {
                            resource,
                            message: info.message,
                        });
                        return;
                    } else {
                        // Erro transitório: preserva lista/modal existentes.
                        emit_error(
                            &tx,
                            ResourceKind::Approvals,
                            "agent.approvals.list",
                            None,
                            err,
                        );
                        None
                    }
                }
            };
            let _ = tx.send(BackendEvent::Agent {
                policy,
                connections,
                approvals,
            });
        }
        BackendCommand::ConnectionsLoad => {
            if let Some(value) =
                list_call(socket, &tx, resource, "agent.connections.list", json!({})).await
            {
                let _ = tx.send(BackendEvent::Connections {
                    items: parse_connections(&value),
                });
            }
        }
        BackendCommand::ApprovalsLoad => {
            if let Some(value) =
                list_call(socket, &tx, resource, "agent.approvals.list", json!({})).await
            {
                let _ = tx.send(BackendEvent::Approvals {
                    items: parse_approvals(&value, chrono::Utc::now()),
                });
            }
        }
        BackendCommand::DecideApproval { id, decision } => {
            let decision_value = serde_json::to_value(decision).unwrap_or_else(|_| json!("deny"));
            match rpc_call(
                socket,
                "agent.approvals.decide",
                json!({"id": id, "decision": decision_value}),
            )
            .await
            {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::ApprovalDecided { id, decision });
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "agent.approvals.decide",
                    Some(if decision == ApprovalDecision::Deny {
                        "approval.deny".to_string()
                    } else {
                        "approval.allow".to_string()
                    }),
                    err,
                ),
            }
        }
        BackendCommand::RevokeConnection { id } => {
            match rpc_call(
                socket,
                "agent.connections.revoke",
                json!({"id": id, "session": id}),
            )
            .await
            {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Connections,
                        action: "connection.revoke".to_string(),
                        target: id,
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "agent.connections.revoke",
                    Some("connection.revoke".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::RevokeAllConnections => {
            match rpc_call(socket, "agent.connections.revokeAll", json!({})).await {
                Ok(_) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Connections,
                        action: "connection.revokeAll".to_string(),
                        target: String::new(),
                        value: None,
                    }));
                }
                Err(err) => emit_error(
                    &tx,
                    resource,
                    "agent.connections.revokeAll",
                    Some("connection.revokeAll".to_string()),
                    err,
                ),
            }
        }
        BackendCommand::AuditQuery {
            since,
            actor,
            result,
        } => {
            // O contrato do daemon filtra por `client`/`result`.
            let params = audit_query_params(since, actor, result);
            if let Some(value) = list_call(socket, &tx, resource, "audit.query", params).await {
                let _ = tx.send(BackendEvent::Audit {
                    events: parse_audit_events(&value),
                });
            }
        }
        BackendCommand::OpenTerminal { target, label } => {
            let argv = target.argv();
            match launch_terminal(&argv) {
                Ok(()) => {
                    let _ = tx.send(BackendEvent::Completed(Completed {
                        resource: ResourceKind::Terminal,
                        action: "terminal.open".to_string(),
                        target: label,
                        value: None,
                    }));
                }
                Err(message) => {
                    let _ = tx.send(BackendEvent::Toast(ToastInfo {
                        kind: ToastKind::Danger,
                        title: "Não foi possível abrir o terminal".to_string(),
                        body: Some(message),
                    }));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Terminal externo (D5)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalSpec {
    pub program: String,
    pub prefix_args: Vec<String>,
}

/// Escolhe o emulador externo: `$TERMINAL` → `xdg-terminal-exec` → `xterm`.
pub fn find_terminal(env_terminal: Option<&str>, exists: impl Fn(&str) -> bool) -> TerminalSpec {
    if let Some(program) = env_terminal.map(str::trim).filter(|p| !p.is_empty()) {
        return TerminalSpec {
            program: program.to_string(),
            prefix_args: prefix_args_for(program),
        };
    }
    if exists("xdg-terminal-exec") {
        return TerminalSpec {
            program: "xdg-terminal-exec".to_string(),
            prefix_args: Vec::new(),
        };
    }
    TerminalSpec {
        program: "xterm".to_string(),
        prefix_args: vec!["-e".to_string()],
    }
}

fn prefix_args_for(program: &str) -> Vec<String> {
    let base = program.rsplit('/').next().unwrap_or(program);
    match base {
        "xdg-terminal-exec" | "foot" => Vec::new(),
        "gnome-terminal" | "kgx" | "ptyxis" => vec!["--".to_string()],
        "wezterm" => vec!["start".to_string(), "--".to_string()],
        _ => vec!["-e".to_string()],
    }
}

pub fn terminal_command_line(
    program: &str,
    prefix_args: &[String],
    argv: &[String],
) -> Vec<String> {
    let mut line = Vec::with_capacity(1 + prefix_args.len() + argv.len());
    line.push(program.to_string());
    line.extend(prefix_args.iter().cloned());
    line.extend(argv.iter().cloned());
    line
}

fn program_exists(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).exists();
    }
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).exists()))
        .unwrap_or(false)
}

pub fn launch_terminal(argv: &[String]) -> Result<(), String> {
    if argv.is_empty() {
        return Err("comando vazio".to_string());
    }
    let env_terminal = std::env::var("TERMINAL").ok();
    let spec = find_terminal(env_terminal.as_deref(), program_exists);
    let line = terminal_command_line(&spec.program, &spec.prefix_args, argv);
    use std::process::{Command, Stdio};
    let mut command = Command::new(&line[0]);
    command
        .args(&line[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match command.spawn() {
        Ok(_) => Ok(()),
        Err(err) => Err(format!("{}: {err}", line.join(" "))),
    }
}

pub(crate) fn audit_query_params(
    since: Option<String>,
    actor: Option<String>,
    result: Option<String>,
) -> Value {
    let mut params = Map::new();
    params.insert("limit".into(), json!(500));
    if let Some(since) = since {
        params.insert("since".into(), json!(since));
    }
    if let Some(actor) = actor {
        params.insert("client".into(), json!(actor));
    }
    if let Some(result) = result {
        params.insert("result".into(), json!(result));
    }
    Value::Object(params)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_engine_version_from_status() {
        assert_eq!(
            parse_engine_version(&json!({"version": "6.2.1"})).as_deref(),
            Some("6.2.1")
        );
        assert_eq!(parse_engine_version(&json!({"version": " "})), None);
        assert_eq!(parse_engine_version(&json!({"version": null})), None);
        assert_eq!(parse_engine_version(&json!({})), None);
    }

    #[test]
    fn terminal_selection_prefers_env_then_xdg_then_xterm() {
        let spec = find_terminal(Some("kitty"), |_| true);
        assert_eq!(spec.program, "kitty");
        assert_eq!(spec.prefix_args, vec!["-e"]);
        let spec = find_terminal(None, |p| p == "xdg-terminal-exec");
        assert_eq!(spec.program, "xdg-terminal-exec");
        assert!(spec.prefix_args.is_empty());
        let spec = find_terminal(None, |_| false);
        assert_eq!(spec.program, "xterm");
        assert_eq!(spec.prefix_args, vec!["-e"]);
        let spec = find_terminal(Some("gnome-terminal"), |_| true);
        assert_eq!(spec.prefix_args, vec!["--"]);
    }

    #[test]
    fn terminal_command_lines_for_container_and_machine() {
        let argv = TerminalTarget::ContainerExec { id: "api".into() }.argv();
        assert_eq!(argv[1..], ["container", "exec", "-it", "api"]);
        let line = terminal_command_line("xterm", &["-e".into()], &argv);
        assert_eq!(line[0], "xterm");
        assert_eq!(line[1], "-e");
        assert_eq!(&line[line.len() - 4..], ["container", "exec", "-it", "api"]);
        let ssh = TerminalTarget::MachineSsh {
            host: "127.0.0.1".into(),
            port: 2222,
            user: "dev".into(),
        }
        .argv();
        assert_eq!(ssh, vec!["ssh", "-p", "2222", "dev@127.0.0.1"]);
    }

    #[test]
    fn shell_split_respects_quotes_escapes_and_rejects_invalid() {
        assert_eq!(shell_split("").unwrap(), Vec::<String>::new());
        assert_eq!(shell_split("   \t  ").unwrap(), Vec::<String>::new());
        assert_eq!(shell_split("nginx").unwrap(), vec!["nginx"]);
        assert_eq!(
            shell_split("sh -c \"echo hello world\"").unwrap(),
            vec!["sh", "-c", "echo hello world"]
        );
        assert_eq!(
            shell_split("sh -c 'echo hi; echo bye'").unwrap(),
            vec!["sh", "-c", "echo hi; echo bye"]
        );
        assert_eq!(
            shell_split("foo\\ bar baz\\ qux").unwrap(),
            vec!["foo bar", "baz qux"]
        );
        assert_eq!(shell_split("\"a b\"c 'd e'").unwrap(), vec!["a bc", "d e"]);
        assert_eq!(shell_split("\"\"").unwrap(), vec![""]);
        assert_eq!(shell_split("arg\\\"").unwrap(), vec!["arg\""]);
        assert_eq!(
            shell_split("'unclosed").unwrap_err(),
            ShellSplitError::UnclosedQuote
        );
        assert_eq!(
            shell_split("\"unclosed").unwrap_err(),
            ShellSplitError::UnclosedQuote
        );
        assert_eq!(
            shell_split("trailing\\").unwrap_err(),
            ShellSplitError::DanglingEscape
        );
        // Dentro de aspas duplas: barra só escapa " \\ $ ` e newline.
        assert_eq!(
            shell_split(r#"sh -c "printf 'a\nb'""#).unwrap(),
            vec!["sh", "-c", r"printf 'a\nb'"]
        );
        assert_eq!(
            shell_split(r#"sh -c "echo \"hi\" \$HOME \`id\` \\ end""#).unwrap(),
            vec!["sh", "-c", r#"echo "hi" $HOME `id` \ end"#]
        );
        assert_eq!(
            shell_split(r#""path\to\file""#).unwrap(),
            vec![r"path\to\file"]
        );
    }

    #[test]
    fn create_specs_build_rpc_params() {
        let mount_dir = std::env::temp_dir().join(format!(
            "podstack-gui-mount-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&mount_dir).expect("mount dir");
        let mount_dir_str = mount_dir.to_string_lossy().into_owned();
        let spec = ContainerCreateSpec {
            image: "nginx:1.27".into(),
            name: "api".into(),
            ports: vec!["8080:80".into()],
            volumes: vec![format!("{mount_dir_str}:/data:ro")],
            env: vec!["PORT=8080".into()],
            command: Some("nginx -g daemon off;".into()),
            workdir: Some("/app".into()),
            user: None,
            restart_policy: Some("unless-stopped".into()),
            cpus: Some(1.5),
            memory_mb: Some(512),
        };
        let params = spec.to_params();
        assert_eq!(params["image"], "nginx:1.27");
        assert_eq!(params["command"][0], "nginx");
        assert_eq!(
            params["ports"][0],
            json!({"hostPort": 8080, "containerPort": 80, "protocol": "tcp", "hostIp": "127.0.0.1"})
        );
        assert_eq!(
            params["mounts"][0],
            json!({"source": mount_dir_str, "target": "/data", "readOnly": true})
        );
        let _ = std::fs::remove_dir_all(&mount_dir);
        assert_eq!(params["user"], Value::Null);
        let machine = MachineCreateSpec {
            name: "web-01".into(),
            distro: "ubuntu:24.04".into(),
            cpus: 2,
            memory_mib: 4096,
            disk_gib: 40,
            user: "dev".into(),
            forward_ssh_agent: false,
            isolated: false,
            cloud_init: None,
            ports: vec![],
            mounts: vec![],
        };
        let params = machine.to_params();
        assert_eq!(params["distro"], "ubuntu:24.04");
        assert_eq!(params["memoryBytes"], 4096u64 * 1024 * 1024);
        assert_eq!(params["diskBytes"], 40u64 * 1024 * 1024 * 1024);
        assert!(params.get("ssh").is_none());
        assert_eq!(params["forwardSshAgent"], false);
        assert!(params.get("userData").is_none());
        let updated = machine_update_params("m1", 4, 4096, 80);
        assert_eq!(updated["cpus"], 4);
        assert_eq!(updated["memoryBytes"], 4096u64 * 1024 * 1024);
        assert_eq!(updated["diskBytes"], 80u64 * 1024 * 1024 * 1024);
        let ports = machine_ports_payload(&[MachinePortVm {
            host_port: 8080,
            guest_port: 80,
            protocol: "tcp".into(),
            bind_lan: true,
            label: "web".into(),
        }]);
        assert_eq!(ports[0]["exposeLan"], true);
        assert!(ports[0].get("bindLan").is_none());
    }

    #[test]
    fn machine_create_params_include_cloud_init_as_user_data() {
        let machine = MachineCreateSpec {
            name: "ci".into(),
            distro: "ubuntu:24.04".into(),
            cpus: 2,
            memory_mib: 8192,
            disk_gib: 80,
            user: "dev".into(),
            forward_ssh_agent: false,
            isolated: false,
            cloud_init: Some("#cloud-config\npackages: []".into()),
            ports: vec![],
            mounts: vec![],
        };
        let params = machine.to_params();
        assert_eq!(params["memoryBytes"], 8192u64 * 1024 * 1024);
        assert_eq!(params["diskBytes"], 80u64 * 1024 * 1024 * 1024);
        assert_eq!(params["userData"], "#cloud-config\npackages: []");
        assert!(params.get("cloudInit").is_none());
        assert!(params.get("memoryMiB").is_none());
        assert!(params.get("diskGiB").is_none());
    }

    #[test]
    fn machine_subresources_have_distinct_resource_kinds() {
        let detail = BackendCommand::MachineDetail { id: "m".into() };
        let snaps = BackendCommand::MachineSnapshots { id: "m".into() };
        let ports = BackendCommand::MachinePorts { id: "m".into() };
        let logs = BackendCommand::MachineLogs { id: "m".into() };
        assert_eq!(detail.resource(), ResourceKind::MachineDetail);
        assert_eq!(snaps.resource(), ResourceKind::MachineSnapshots);
        assert_eq!(ports.resource(), ResourceKind::MachinePorts);
        assert_eq!(logs.resource(), ResourceKind::MachineLogs);
        let all = [
            detail.resource(),
            snaps.resource(),
            ports.resource(),
            logs.resource(),
        ];
        for (i, a) in all.iter().enumerate() {
            for b in all.iter().skip(i + 1) {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn audit_query_params_use_daemon_contract_names() {
        let params = audit_query_params(
            Some("2026-12-25T00:00:00Z".into()),
            Some("claude-code".into()),
            Some("denied-policy".into()),
        );
        assert_eq!(params["limit"], json!(500));
        assert_eq!(params["since"], json!("2026-12-25T00:00:00Z"));
        assert_eq!(params["client"], json!("claude-code"));
        assert_eq!(params["result"], json!("denied-policy"));
        assert!(params.get("actor").is_none());
        let empty = audit_query_params(None, None, None);
        assert_eq!(empty["limit"], json!(500));
        assert!(empty.get("client").is_none());
        assert!(empty.get("result").is_none());
    }

    #[test]
    fn maps_rpc_errors_to_actionable_info() {
        let err = RpcError::method_not_found("containers.list");
        let info = ErrorInfo::from_rpc("containers.list", &err);
        assert!(info.is_unavailable());
        assert!(!info.is_offline());
        assert_eq!(info.code, "PODSTACK_METHOD_NOT_FOUND");
        let err = RpcError::daemon_unavailable("socket ausente");
        let info = ErrorInfo::from_rpc("system.status", &err);
        assert!(info.is_offline());
        assert!(info.retryable);
        let err = RpcError::with_data(
            codes::PODSTACK_PERMISSION_DENIED,
            "negado",
            json!({"remediation": "ajuste a política", "retryable": false}),
        );
        let info = ErrorInfo::from_rpc("containers.remove", &err);
        assert_eq!(info.remediation.as_deref(), Some("ajuste a política"));
        assert!(!info.retryable);
        assert_eq!(info.code, "PODSTACK_PERMISSION_DENIED");
        let err = RpcError::with_data(
            codes::PODSTACK_PERMISSION_DENIED,
            "failed API_TOKEN=segredo123",
            json!({"remediation": "password=segredo123"}),
        );
        let info = ErrorInfo::from_rpc("containers.remove", &err);
        assert!(!info.message.contains("segredo123"));
        assert!(!info
            .remediation
            .as_deref()
            .unwrap_or_default()
            .contains("segredo123"));
    }
}
