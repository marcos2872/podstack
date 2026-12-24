// SPDX-License-Identifier: GPL-3.0-or-later
//! Catálogo único de capabilities agênticas (dados estáticos).
//!
//! Fonte compartilhada entre daemon (política/auditoria), MCP (`tools/list` e
//! tradução tool → argv) e `podstack agent` (skill gerada). O catálogo tem 59
//! tools fixas (Sistema 10, Containers 12, Imagens 7, Volumes 4, Redes 5,
//! Máquinas 21) + 10 condicionais (Compose 5, Pods 4, Build 1) = 69.

use crate::policy::RiskClass;
use sha2::{Digest, Sha256};

/// Entrada declarativa de uma capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capability {
    /// Id estável (= prefixo do RPC, ex.: `containers.remove`).
    pub id: &'static str,
    /// Nome da tool MCP (`podstack_<domínio>_<verbo>`).
    pub tool: &'static str,
    /// Classe de risco 0..4.
    pub risk: RiskClass,
    /// Nível de exposição: `R` leitura, `M` mutações comuns, `C` completo.
    pub level: char,
    /// Métodos RPC que a capability cobre.
    pub rpc: &'static [&'static str],
    /// `true` para Compose/pods/build (condicionais).
    pub conditional: bool,
    /// `true` para operações longas (retornam `operationId`/`jobId`).
    pub long_operation: bool,
}

const R: RiskClass = RiskClass::Read;
const M: RiskClass = RiskClass::Mutate;
const D: RiskClass = RiskClass::Destructive;
const H: RiskClass = RiskClass::HighRisk;

/// Catálogo completo, em ordem determinística (a mesma de `tools/list`).
pub const CAPABILITIES: &[Capability] = &[
    // ── Sistema e operações (10) ──────────────────────────────────────────
    Capability {
        id: "system.status",
        tool: "podstack_status",
        risk: R,
        level: 'R',
        rpc: &["system.status", "system.hello"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "system.doctor",
        tool: "podstack_doctor",
        risk: R,
        level: 'R',
        rpc: &["system.doctor"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "system.df",
        tool: "podstack_system_df",
        risk: R,
        level: 'R',
        rpc: &["system.df"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "system.events",
        tool: "podstack_system_events",
        risk: R,
        level: 'C',
        rpc: &["events.subscribe", "events.unsubscribe"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "operations.get",
        tool: "podstack_operation_status",
        risk: R,
        level: 'R',
        rpc: &["operations.get", "operations.list"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "operations.cancel",
        tool: "podstack_operation_cancel",
        risk: D,
        level: 'M',
        rpc: &["operations.cancel"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "settings.get",
        tool: "podstack_settings_get",
        risk: R,
        level: 'R',
        rpc: &["settings.get", "settings.schema"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "settings.set",
        tool: "podstack_settings_set",
        risk: H,
        level: 'C',
        rpc: &["settings.set"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "contexts.list",
        tool: "podstack_contexts_list",
        risk: R,
        level: 'R',
        rpc: &["contexts.list"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "contexts.select",
        tool: "podstack_contexts_select",
        risk: H,
        level: 'C',
        rpc: &["contexts.select"],
        conditional: false,
        long_operation: false,
    },
    // ── Containers (12) ───────────────────────────────────────────────────
    Capability {
        id: "containers.list",
        tool: "podstack_containers_list",
        risk: R,
        level: 'R',
        rpc: &["containers.list"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "containers.inspect",
        tool: "podstack_containers_inspect",
        risk: R,
        level: 'R',
        rpc: &["containers.get", "containers.inspect"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "containers.logs",
        tool: "podstack_containers_logs",
        risk: R,
        level: 'R',
        rpc: &[
            "containers.logs",
            "containers.logs.subscribe",
            "containers.logs.unsubscribe",
        ],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "containers.stats",
        tool: "podstack_containers_stats",
        risk: R,
        level: 'R',
        rpc: &[
            "containers.stats",
            "containers.stats.subscribe",
            "containers.stats.unsubscribe",
        ],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "containers.create",
        tool: "podstack_containers_create",
        risk: M,
        level: 'M',
        rpc: &["containers.create"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "containers.lifecycle",
        tool: "podstack_containers_lifecycle",
        risk: M,
        level: 'M',
        rpc: &[
            "containers.start",
            "containers.stop",
            "containers.restart",
            "containers.pause",
            "containers.unpause",
        ],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "containers.kill",
        tool: "podstack_containers_kill",
        risk: D,
        level: 'M',
        rpc: &["containers.kill"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "containers.remove",
        tool: "podstack_containers_remove",
        risk: D,
        level: 'M',
        rpc: &["containers.remove"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "containers.rename",
        tool: "podstack_containers_rename",
        risk: M,
        level: 'M',
        rpc: &["containers.rename"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "containers.duplicate",
        tool: "podstack_containers_duplicate",
        risk: M,
        level: 'C',
        rpc: &["containers.duplicate"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "containers.files",
        tool: "podstack_containers_files",
        risk: H,
        level: 'C',
        rpc: &[
            "containers.files.list",
            "containers.files.download",
            "containers.files.upload",
        ],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "containers.publish_lan",
        tool: "podstack_containers_publish_lan",
        risk: H,
        level: 'C',
        rpc: &["containers.exposeLan"],
        conditional: false,
        long_operation: false,
    },
    // ── Imagens (7) ───────────────────────────────────────────────────────
    Capability {
        id: "images.list",
        tool: "podstack_images_list",
        risk: R,
        level: 'R',
        rpc: &["images.list"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "images.inspect",
        tool: "podstack_images_inspect",
        risk: R,
        level: 'R',
        rpc: &["images.inspect", "images.get"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "images.pull",
        tool: "podstack_images_pull",
        risk: M,
        level: 'M',
        rpc: &["images.pull", "images.pull.unsubscribe"],
        conditional: false,
        long_operation: true,
    },
    Capability {
        id: "images.tag",
        tool: "podstack_images_tag",
        risk: D,
        level: 'M',
        rpc: &["images.tag", "images.untag"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "images.remove",
        tool: "podstack_images_remove",
        risk: D,
        level: 'M',
        rpc: &["images.remove"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "images.prune",
        tool: "podstack_images_prune",
        risk: D,
        level: 'C',
        rpc: &["images.prune"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "images.push",
        tool: "podstack_images_push",
        risk: H,
        level: 'C',
        rpc: &["images.push", "images.push.unsubscribe"],
        conditional: false,
        long_operation: true,
    },
    // ── Volumes (4) ───────────────────────────────────────────────────────
    Capability {
        id: "volumes.list",
        tool: "podstack_volumes_list",
        risk: R,
        level: 'R',
        rpc: &["volumes.list"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "volumes.create",
        tool: "podstack_volumes_create",
        risk: M,
        level: 'M',
        rpc: &["volumes.create"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "volumes.remove",
        tool: "podstack_volumes_remove",
        risk: D,
        level: 'M',
        rpc: &["volumes.remove"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "volumes.prune",
        tool: "podstack_volumes_prune",
        risk: D,
        level: 'C',
        rpc: &["volumes.prune"],
        conditional: false,
        long_operation: false,
    },
    // ── Redes (5) ─────────────────────────────────────────────────────────
    Capability {
        id: "networks.list",
        tool: "podstack_networks_list",
        risk: R,
        level: 'R',
        rpc: &["networks.list"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "networks.create",
        tool: "podstack_networks_create",
        risk: M,
        level: 'M',
        rpc: &["networks.create"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "networks.remove",
        tool: "podstack_networks_remove",
        risk: D,
        level: 'M',
        rpc: &["networks.remove"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "networks.connect",
        tool: "podstack_networks_connect",
        risk: M,
        level: 'M',
        rpc: &["networks.connect"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "networks.disconnect",
        tool: "podstack_networks_disconnect",
        risk: M,
        level: 'M',
        rpc: &["networks.disconnect"],
        conditional: false,
        long_operation: false,
    },
    // ── Máquinas VMs (21) ─────────────────────────────────────────────────
    Capability {
        id: "machines.list",
        tool: "podstack_machines_list",
        risk: R,
        level: 'R',
        rpc: &["machines.list"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.inspect",
        tool: "podstack_machines_inspect",
        risk: R,
        level: 'R',
        rpc: &["machines.get"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.create",
        tool: "podstack_machines_create",
        risk: M,
        level: 'M',
        rpc: &["machines.create"],
        conditional: false,
        long_operation: true,
    },
    Capability {
        id: "machines.lifecycle",
        tool: "podstack_machines_lifecycle",
        risk: M,
        level: 'M',
        rpc: &["machines.start", "machines.stop", "machines.restart"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.delete",
        tool: "podstack_machines_delete",
        risk: D,
        level: 'M',
        rpc: &["machines.delete"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.update",
        tool: "podstack_machines_update",
        risk: M,
        level: 'M',
        rpc: &["machines.update"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.exec",
        tool: "podstack_machines_exec",
        risk: H,
        level: 'C',
        rpc: &["machines.exec", "machines.run"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.files",
        tool: "podstack_machines_files",
        risk: H,
        level: 'C',
        rpc: &[
            "machines.files.list",
            "machines.files.download",
            "machines.files.upload",
        ],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.logs",
        tool: "podstack_machines_logs",
        risk: R,
        level: 'R',
        rpc: &[
            "machines.logs",
            "machines.console.read",
            "machines.console",
            "machines.console.unsubscribe",
        ],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.stats",
        tool: "podstack_machines_stats",
        risk: R,
        level: 'R',
        rpc: &[
            "machines.stats",
            "machines.stats.subscribe",
            "machines.stats.unsubscribe",
        ],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.ports.list",
        tool: "podstack_machines_ports_list",
        risk: R,
        level: 'R',
        rpc: &["machines.ports.list"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.snapshots.list",
        tool: "podstack_machines_snapshots_list",
        risk: R,
        level: 'R',
        rpc: &["machines.snapshots.list"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.ports.set",
        tool: "podstack_machines_ports_set",
        risk: H,
        level: 'C',
        rpc: &["machines.ports.set"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.snapshots.create",
        tool: "podstack_machines_snapshots_create",
        risk: M,
        level: 'C',
        rpc: &["machines.snapshots.create"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.snapshots.restore",
        tool: "podstack_machines_snapshots_restore",
        risk: D,
        level: 'C',
        rpc: &["machines.snapshots.restore"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.snapshots.remove",
        tool: "podstack_machines_snapshots_remove",
        risk: D,
        level: 'C',
        rpc: &["machines.snapshots.remove"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.rename",
        tool: "podstack_machines_rename",
        risk: M,
        level: 'M',
        rpc: &["machines.rename"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.clone",
        tool: "podstack_machines_clone",
        risk: M,
        level: 'C',
        rpc: &["machines.clone"],
        conditional: false,
        long_operation: true,
    },
    Capability {
        id: "machines.default",
        tool: "podstack_machines_default",
        risk: M,
        level: 'M',
        rpc: &["machines.default"],
        conditional: false,
        long_operation: false,
    },
    Capability {
        id: "machines.export",
        tool: "podstack_machines_export",
        risk: H,
        level: 'C',
        rpc: &["machines.export"],
        conditional: false,
        long_operation: true,
    },
    Capability {
        id: "machines.import",
        tool: "podstack_machines_import",
        risk: H,
        level: 'C',
        rpc: &["machines.import"],
        conditional: false,
        long_operation: true,
    },
    // ── Compose (5) ───────────────────────────────────────────────────────
    Capability {
        id: "compose.list",
        tool: "podstack_compose_list",
        risk: R,
        level: 'R',
        rpc: &["compose.projects.list"],
        conditional: true,
        long_operation: false,
    },
    Capability {
        id: "compose.up",
        tool: "podstack_compose_up",
        risk: H,
        level: 'C',
        rpc: &["compose.up"],
        conditional: true,
        long_operation: true,
    },
    Capability {
        id: "compose.lifecycle",
        tool: "podstack_compose_lifecycle",
        risk: M,
        level: 'M',
        rpc: &["compose.start", "compose.stop", "compose.restart"],
        conditional: true,
        long_operation: false,
    },
    Capability {
        id: "compose.down",
        tool: "podstack_compose_down",
        risk: D,
        level: 'M',
        rpc: &["compose.down"],
        conditional: true,
        long_operation: false,
    },
    Capability {
        id: "compose.logs",
        tool: "podstack_compose_logs",
        risk: R,
        level: 'R',
        rpc: &[
            "compose.logs",
            "compose.logs.subscribe",
            "compose.logs.unsubscribe",
        ],
        conditional: true,
        long_operation: false,
    },
    // ── Pods (4) ──────────────────────────────────────────────────────────
    Capability {
        id: "pods.list",
        tool: "podstack_pods_list",
        risk: R,
        level: 'R',
        rpc: &["pods.list"],
        conditional: true,
        long_operation: false,
    },
    Capability {
        id: "pods.create",
        tool: "podstack_pods_create",
        risk: M,
        level: 'M',
        rpc: &["pods.create"],
        conditional: true,
        long_operation: false,
    },
    Capability {
        id: "pods.lifecycle",
        tool: "podstack_pods_lifecycle",
        risk: M,
        level: 'M',
        rpc: &["pods.start", "pods.stop", "pods.restart"],
        conditional: true,
        long_operation: false,
    },
    Capability {
        id: "pods.remove",
        tool: "podstack_pods_remove",
        risk: D,
        level: 'M',
        rpc: &["pods.remove"],
        conditional: true,
        long_operation: false,
    },
    // ── Build (1) ─────────────────────────────────────────────────────────
    Capability {
        id: "images.build",
        tool: "podstack_images_build",
        risk: H,
        level: 'C',
        rpc: &["builds.start"],
        conditional: true,
        long_operation: true,
    },
];

/// Busca capability pelo id estável.
pub fn by_id(id: &str) -> Option<&'static Capability> {
    CAPABILITIES.iter().find(|cap| cap.id == id)
}

/// Busca capability pelo nome da tool MCP.
pub fn by_tool(tool: &str) -> Option<&'static Capability> {
    CAPABILITIES.iter().find(|cap| cap.tool == tool)
}

/// Busca capability que cobre o método RPC.
pub fn by_rpc(method: &str) -> Option<&'static Capability> {
    CAPABILITIES.iter().find(|cap| cap.rpc.contains(&method))
}

/// Métodos RPC explicitamente proibidos para conexões de agente (classe 4 /
/// fora do catálogo, mesmo em modo `trusted`).
pub fn is_forbidden_rpc(method: &str) -> bool {
    if method.starts_with("helper.")
        || method.starts_with("setup.")
        || method.starts_with("updates.")
        || method.starts_with("k8s.")
        || method.starts_with("domains.")
    {
        return true;
    }
    matches!(
        method,
        "system.report"
            | "system.reset"
            | "system.engineStart"
            | "system.shutdown"
            | "system.logs"
            | "system.stats.subscribe"
            | "system.stats.unsubscribe"
            | "machines.serial.list"
            | "machines.serial.attach"
            | "machines.serial.detach"
            | "machines.usb.list"
            | "machines.usb.attach"
            | "machines.usb.detach"
            | "machines.audio.set"
            | "machines.ssh"
            | "containers.checkpoint"
            | "containers.restore"
            | "containers.top"
            | "containers.changes"
            | "containers.exec"
            | "containers.export"
            | "containers.commit"
            | "images.history"
            | "images.export"
            | "images.load"
            | "volumes.clone"
            | "volumes.export"
            | "volumes.import"
            | "volumes.importHostPath"
            | "settings.reset"
            | "builds.cancel"
            | "builds.remove"
            | "builds.list"
            | "builds.get"
            | "builds.unsubscribe"
            | "machines.cancel"
            | "machines.distros"
            | "machines.ports.add"
            | "machines.ports.rm"
    )
}

/// Digest determinístico do catálogo (`sha256:<hex>`), usado em
/// `server/discover`, manifesto e skill.
pub fn catalog_digest() -> String {
    let mut hasher = Sha256::new();
    for cap in CAPABILITIES {
        hasher.update(cap.tool.as_bytes());
        hasher.update(b"|");
        hasher.update(cap.id.as_bytes());
        hasher.update(b"|");
        hasher.update(format!("{:?}", cap.risk).as_bytes());
        hasher.update(b"|");
        hasher.update(cap.level.to_string().as_bytes());
        hasher.update(b"|");
        hasher.update(cap.rpc.join(",").as_bytes());
        hasher.update(b"|");
        hasher.update(cap.conditional.to_string().as_bytes());
        hasher.update(b";");
    }
    let digest = hasher.finalize();
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(7 + digest.len() * 2);
    out.push_str("sha256:");
    for b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}
