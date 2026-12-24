// SPDX-License-Identifier: GPL-3.0-or-later
//! Modelo de dados das machines, compatível com o schema do app C++.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

fn default_cpus() -> u32 {
    2
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MachinePort {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub host_port: u16,
    #[serde(default)]
    pub guest_port: u16,
    #[serde(default = "default_protocol")]
    pub protocol: String,
    #[serde(default)]
    pub expose_lan: bool,
    #[serde(default)]
    pub label: String,
}

fn default_protocol() -> String {
    "tcp".into()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MachineMount {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub tag: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MachineUsbDevice {
    #[serde(default)]
    pub bus: i32,
    #[serde(default)]
    pub address: i32,
    #[serde(default)]
    pub vendor_id: String,
    #[serde(default)]
    pub product_id: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MachineSnapshot {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size_bytes: i64,
    #[serde(default)]
    pub date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MachineMeta {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub distro: String,
    #[serde(default)]
    pub distro_version: String,
    #[serde(default)]
    pub arch: String,
    #[serde(default = "default_cpus")]
    pub cpus: u32,
    #[serde(default)]
    pub memory_bytes: i64,
    #[serde(default)]
    pub disk_bytes: i64,
    #[serde(default)]
    pub disk_path: String,
    #[serde(default)]
    pub seed_path: String,
    #[serde(default)]
    pub ssh_key_path: String,
    #[serde(default)]
    pub ssh_port: u16,
    #[serde(default)]
    pub ssh_user: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub isolated: bool,
    #[serde(default)]
    pub isolate_network: bool,
    #[serde(default)]
    pub forward_ssh_agent: bool,
    #[serde(default)]
    pub last_boot_at: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub ports: Vec<MachinePort>,
    #[serde(default)]
    pub mounts: Vec<MachineMount>,
    #[serde(default)]
    pub serial_ports: Vec<String>,
    #[serde(default)]
    pub usb_devices: Vec<MachineUsbDevice>,
    #[serde(default)]
    pub audio_enabled: bool,
}

impl Default for MachineMeta {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            distro: String::new(),
            distro_version: String::new(),
            arch: String::new(),
            cpus: 2,
            memory_bytes: 0,
            disk_bytes: 0,
            disk_path: String::new(),
            seed_path: String::new(),
            ssh_key_path: String::new(),
            ssh_port: 0,
            ssh_user: String::new(),
            state: String::new(),
            isolated: false,
            isolate_network: false,
            forward_ssh_agent: false,
            last_boot_at: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
            error: String::new(),
            ports: Vec::new(),
            mounts: Vec::new(),
            serial_ports: Vec::new(),
            usb_devices: Vec::new(),
            audio_enabled: false,
        }
    }
}

impl MachineMeta {
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| json!({}))
    }

    pub fn is_transition(&self) -> bool {
        matches!(self.state.as_str(), "provisioning" | "deleting" | "deleted")
    }

    pub fn is_active_state(&self) -> bool {
        matches!(self.state.as_str(), "running" | "starting" | "stopping")
    }

    pub fn ssh_port_entry(&self) -> Option<&MachinePort> {
        self.ports.iter().find(|p| is_ssh_port(p))
    }

    /// Garante a porta SSH sintetizada em metadados legados sem `ports`.
    pub fn normalize_ports(&mut self) {
        for p in &mut self.ports {
            if p.protocol.is_empty() {
                p.protocol = "tcp".into();
            } else {
                p.protocol = p.protocol.trim().to_ascii_lowercase();
            }
        }
        if self.ssh_port > 0 && !self.ports.iter().any(is_ssh_port) {
            let mut id = crate::util::new_uuid_v7();
            if id.is_empty() {
                id = "ssh".into();
            }
            self.ports.insert(
                0,
                MachinePort {
                    id,
                    host_port: self.ssh_port,
                    guest_port: 22,
                    protocol: "tcp".into(),
                    expose_lan: false,
                    label: "ssh".into(),
                },
            );
        }
        if let Some(p) = self.ssh_port_entry() {
            self.ssh_port = p.host_port;
        }
    }

    pub fn dir_name(&self) -> &str {
        &self.id
    }
}

pub fn is_ssh_port(port: &MachinePort) -> bool {
    port.guest_port == 22 && norm_proto(&port.protocol) == "tcp"
}

pub fn norm_proto(protocol: &str) -> String {
    let p = protocol.trim().to_ascii_lowercase();
    if p.is_empty() {
        "tcp".into()
    } else {
        p
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DistroImage {
    pub distro: String,
    pub version: String,
    pub arch: String,
    #[serde(rename = "default")]
    pub is_default: bool,
    pub url: String,
    pub checksum: String,
    pub algorithm: String,
    pub size: i64,
    pub cached: bool,
}
