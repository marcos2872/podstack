// SPDX-License-Identifier: GPL-3.0-or-later
//! Timeouts por operação para RPCs longos síncronos (`pull`, `push`, `build`,
//! `compose.*`, exports/imports e transferências de arquivos).
//!
//! Leituras e mutações curtas continuam com o timeout padrão curto (20–30 s);
//! operações longas usam um limite compatível com o timeout interno do handler,
//! para que o cliente/agente não cancele o trabalho no meio.

use serde_json::Value;
use std::time::Duration;

fn requested_seconds(params: &Value, default: u64, max: u64) -> u64 {
    let raw = params
        .get("timeoutSeconds")
        .or_else(|| params.get("timeout_seconds"))
        .or_else(|| params.get("timeout"));
    let value = match raw {
        Some(Value::Number(number)) => number.as_u64().or_else(|| {
            number
                .as_f64()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(|v| v as u64)
        }),
        Some(Value::String(text)) => text.trim().parse::<u64>().ok(),
        _ => None,
    };
    value.unwrap_or(default).clamp(1, max)
}

fn secs(value: u64) -> Duration {
    Duration::from_secs(value)
}

/// Timeout recomendado para uma chamada RPC, ou `None` para operações curtas
/// (que devem usar o timeout padrão do cliente/agente).
pub fn operation_timeout(method: &str, params: &Value) -> Option<Duration> {
    match method {
        // Streams longos de pull/push: handler interno usa timeoutSeconds (600 s).
        "images.pull" | "images.push" => Some(secs(requested_seconds(params, 600, 600) + 60)),
        // Build síncrono: handler interno aceita até 3600 s.
        "builds.start" => Some(secs(requested_seconds(params, 600, 3600) + 120)),
        // Compose: provider com timeout interno de até 600 s.
        "compose.up" | "compose.down" | "compose.restart" | "compose.stop" | "compose.start" => {
            Some(secs(requested_seconds(params, 600, 600) + 60))
        }
        // Export/import/commit de containers, imagens e volumes.
        "containers.export"
        | "containers.commit"
        | "images.export"
        | "images.load"
        | "volumes.export"
        | "volumes.import"
        | "volumes.importHostPath"
        | "volumes.clone"
        | "volumes.prune"
        | "images.prune" => Some(secs(660)),
        // Exec one-shot (container/machine) com timeout próprio de 1..300/120 s.
        "containers.exec" | "machines.exec" => Some(secs(requested_seconds(params, 30, 300) + 15)),
        // Ciclo de vida/stop de containers pode aguardar o timeout de parada.
        "containers.start" | "containers.stop" | "containers.restart" => {
            Some(secs(requested_seconds(params, 30, 120) + 30))
        }
        // Máquinas: stop/start/restart/resize/snapshots/portas podem passar de 30 s.
        "machines.start"
        | "machines.stop"
        | "machines.restart"
        | "machines.update"
        | "machines.ports.set"
        | "machines.delete"
        | "machines.snapshots.create"
        | "machines.snapshots.restore"
        | "machines.snapshots.remove"
        | "machines.serial.attach"
        | "machines.serial.detach"
        | "machines.usb.attach"
        | "machines.usb.detach"
        | "machines.audio.set"
        | "machines.clone"
        | "machines.export"
        | "machines.import"
        | "machines.create" => Some(secs(180)),
        // Transferências SCP podem levar até 600 s.
        "machines.files.download" | "machines.files.upload" => Some(secs(660)),
        // Follows de logs/console têm janela própria (60 s / 30 s) + margem.
        "system.logs" | "machines.console" => {
            let window = params
                .get("followSeconds")
                .and_then(|value| value.as_f64().or_else(|| value.as_u64().map(|n| n as f64)))
                .filter(|value| value.is_finite() && *value >= 0.0);
            let follow = params
                .get("follow")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || window.unwrap_or(0.0) > 0.0;
            if !follow {
                None
            } else {
                let cap = if method == "system.logs" { 60.0 } else { 30.0 };
                let seconds = window.unwrap_or(10.0).min(cap);
                if seconds <= 0.0 {
                    None
                } else {
                    Some(secs(seconds.ceil() as u64 + 10))
                }
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn long_operations_get_bounded_but_generous_timeouts() {
        assert_eq!(
            operation_timeout("images.pull", &json!({})),
            Some(Duration::from_secs(660))
        );
        assert_eq!(
            operation_timeout("images.pull", &json!({"timeoutSeconds": 30})),
            Some(Duration::from_secs(90))
        );
        assert_eq!(
            operation_timeout("builds.start", &json!({"timeoutSeconds": 900})),
            Some(Duration::from_secs(1020))
        );
        assert_eq!(
            operation_timeout("compose.up", &json!({"timeoutSeconds": 600})),
            Some(Duration::from_secs(660))
        );
        assert_eq!(
            operation_timeout("machines.exec", &json!({"timeoutSeconds": 120})),
            Some(Duration::from_secs(135))
        );
        assert_eq!(
            operation_timeout("machines.files.download", &json!({})),
            Some(Duration::from_secs(660))
        );
        assert_eq!(operation_timeout("containers.list", &json!({})), None);
        assert_eq!(operation_timeout("system.status", &json!({})), None);
    }

    #[test]
    fn follow_reads_scale_timeout_with_window_and_cap() {
        assert_eq!(
            operation_timeout("system.logs", &json!({"follow": true, "followSeconds": 45})),
            Some(Duration::from_secs(55))
        );
        assert_eq!(
            operation_timeout("system.logs", &json!({"followSeconds": 90})),
            Some(Duration::from_secs(70))
        );
        assert_eq!(operation_timeout("system.logs", &json!({"tail": 10})), None);
        assert_eq!(
            operation_timeout("machines.console", &json!({"followSeconds": 30})),
            Some(Duration::from_secs(40))
        );
        assert_eq!(
            operation_timeout("machines.console", &json!({"followSeconds": 60})),
            Some(Duration::from_secs(40))
        );
        assert_eq!(
            operation_timeout("machines.console", &json!({"follow": true})),
            Some(Duration::from_secs(20))
        );
        assert_eq!(
            operation_timeout("machines.console", &json!({"followSeconds": 0})),
            None
        );
        assert_eq!(operation_timeout("machines.console.read", &json!({})), None);
    }
}
