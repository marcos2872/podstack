// SPDX-License-Identifier: GPL-3.0-or-later
//! i18n do app via `rust-i18n` (D13), catálogos isolados em `locales/`
//! (`pt-BR` fonte, `en-US` tradução completa).

use crate::backend::rpc::ErrorInfo;
use crate::backend::view_models::{AuditResult, MachineState, PolicyVm};
use crate::components::toast::ToastKind;
use crate::validation::FieldError;
use podstack_core::policy::RiskClass;
use rust_i18n::t;
use serde_json::Value;

pub const LOCALES: [&str; 2] = ["pt-BR", "en-US"];

/// Serializa testes que alteram o locale global (process-wide) para evitar
/// flakiness em execuções paralelas.
#[cfg(test)]
pub(crate) fn locale_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCALE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCALE_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn set_locale(locale: &str) {
    let locale = if locale == "en-US" { "en-US" } else { "pt-BR" };
    rust_i18n::set_locale(locale);
}

pub fn current_locale() -> String {
    rust_i18n::locale().to_string()
}

pub fn is_pt_br() -> bool {
    current_locale().starts_with("pt")
}

/// Resolve locale inicial: setting persistido tem prioridade, depois `LANG`/`LC_*`.
pub fn resolve_locale(config_locale: Option<&str>, env_lang: Option<&str>) -> String {
    let candidate = config_locale
        .filter(|v| {
            v.trim().eq_ignore_ascii_case("en-US") || v.trim().eq_ignore_ascii_case("pt-BR")
        })
        .or(env_lang)
        .unwrap_or("pt-BR");
    let lower = candidate.trim().to_ascii_lowercase();
    if lower.starts_with("en") {
        "en-US".to_string()
    } else {
        "pt-BR".to_string()
    }
}

/// Mensagem segura para UI: redige segredos e esconde códigos/erros crus do SO.
pub fn safe_message(message: &str) -> String {
    let redacted = crate::backend::view_models::redact_ui_text(message.trim());
    let lower = redacted.to_ascii_lowercase();
    if redacted.starts_with("PODSTACK_")
        || lower.contains("os error")
        || lower.contains("no such file")
        || lower.contains("connection refused")
        || lower.contains("connection reset")
    {
        return t!(
            "Não foi possível falar com o serviço local. Verifique se o daemon está em execução e tente novamente."
        )
        .to_string();
    }
    redacted
}

/// Rótulo localizado do resultado de auditoria.
pub fn audit_result_label(result: AuditResult) -> String {
    match result {
        AuditResult::AllowedAuto => t!("Permitida · automática").to_string(),
        AuditResult::AllowedUser => t!("Permitida por você").to_string(),
        AuditResult::DeniedUser => t!("Negada · você").to_string(),
        AuditResult::DeniedTimeout => t!("Negada · tempo esgotado").to_string(),
        AuditResult::DeniedPolicy => t!("Negada · política").to_string(),
        AuditResult::Error => t!("Erro").to_string(),
    }
}

/// Texto de erro de campo (validação inline).
pub fn field_error_text(err: &FieldError) -> String {
    match err {
        FieldError::Required => t!("Campo obrigatório").to_string(),
        FieldError::NameInvalid => {
            t!("Nome inválido: use minúsculas, números e hífen (RFC 1123)").to_string()
        }
        FieldError::ImageInvalid => t!("Referência de imagem inválida").to_string(),
        FieldError::PortInvalid => t!("Porta inválida: use host:container").to_string(),
        FieldError::PortOutOfRange => t!("Porta fora da faixa 1–65535").to_string(),
        FieldError::PortConflict(port) => {
            t!("Porta %{port} já está em uso", port = port).to_string()
        }
        FieldError::VolumeInvalid => {
            t!("Volume inválido: use /host/path:/container/path[:ro]").to_string()
        }
        FieldError::CidrInvalid => t!("CIDR inválido (ex.: 10.88.0.0/24)").to_string(),
        FieldError::GatewayInvalid => t!("Gateway inválido (IPv4)").to_string(),
        FieldError::CpuRange => t!("CPUs devem estar entre 1 e 256").to_string(),
        FieldError::MemoryMin => t!("Memória mínima de 1 GiB").to_string(),
        FieldError::DiskMin => t!("Disco mínimo de 1 GiB").to_string(),
        FieldError::UserInvalid => t!("Usuário inválido (minúsculas, números, _ e -)").to_string(),
        FieldError::CommandInvalid => {
            t!("Comando inválido: aspas ou escape sem fechamento").to_string()
        }
        FieldError::PhraseMismatch => t!("Frase de confirmação não confere").to_string(),
        FieldError::SnapshotNameInvalid => t!("Nome de snapshot inválido").to_string(),
    }
}

/// Título curto acionável para erros RPC.
pub fn error_title_for(info: &ErrorInfo) -> String {
    match info.code.as_str() {
        "PODSTACK_DAEMON_UNAVAILABLE" => t!("Daemon indisponível").to_string(),
        "PODSTACK_ENGINE_UNAVAILABLE" => t!("Engine indisponível").to_string(),
        "PODSTACK_NOT_FOUND" => t!("Recurso não encontrado").to_string(),
        "PODSTACK_CONFLICT" => t!("Conflito de nome ou porta").to_string(),
        "PODSTACK_PERMISSION_DENIED" | "PODSTACK_CONSENT_REQUIRED" => {
            t!("Permissão negada").to_string()
        }
        "PODSTACK_TIMEOUT" => t!("Tempo esgotado").to_string(),
        "PODSTACK_NOT_IMPLEMENTED" | "PODSTACK_METHOD_NOT_FOUND" => {
            t!("Recurso ainda não suportado pelo daemon").to_string()
        }
        "PODSTACK_INVALID_PARAMS" => t!("Parâmetros inválidos").to_string(),
        "PODSTACK_CANCELLED" => t!("Operação cancelada").to_string(),
        _ => t!("Falha na operação").to_string(),
    }
}

/// Consequência curta de uma ação de agente por classe de risco.
pub fn risk_consequence(risk: RiskClass, target: &str) -> String {
    match risk {
        RiskClass::Read => t!(
            "Leitura de %{target}: sem efeitos colaterais.",
            target = target
        )
        .to_string(),
        RiskClass::Mutate => t!(
            "A ação altera “%{target}”, mas pode ser revertida depois.",
            target = target
        )
        .to_string(),
        RiskClass::Destructive => t!(
            "A ação remove “%{target}” permanentemente. Esta ação não pode ser desfeita.",
            target = target
        )
        .to_string(),
        RiskClass::HighRisk => t!(
            "Ação de alto risco em “%{target}” (exec/arquivos/rede). Revise os argumentos.",
            target = target
        )
        .to_string(),
        RiskClass::Privileged => t!(
            "Ação administrativa nunca deve ser exposta a agentes.",
            target = target
        )
        .to_string(),
    }
}

pub fn risk_label(risk: RiskClass) -> String {
    match risk {
        RiskClass::Read => t!("Leitura").to_string(),
        RiskClass::Mutate => t!("Mutação").to_string(),
        RiskClass::Destructive => t!("Destrutiva").to_string(),
        RiskClass::HighRisk => t!("Alto risco").to_string(),
        RiskClass::Privileged => t!("Administração").to_string(),
    }
}

pub fn connection_scope_label(scope: crate::backend::view_models::ConnectionScope) -> String {
    use crate::backend::view_models::ConnectionScope;
    match scope {
        ConnectionScope::Read => t!("Leitura").to_string(),
        ConnectionScope::Confirm => t!("Confirmar").to_string(),
        ConnectionScope::Full => t!("Total").to_string(),
    }
}

pub fn policy_mode_label(policy: &PolicyVm) -> String {
    match policy.mode {
        podstack_core::PolicyMode::ReadOnly => t!("Somente leitura").to_string(),
        podstack_core::PolicyMode::Ask => t!("Confirmar mutações").to_string(),
        podstack_core::PolicyMode::Trusted => t!("Liberar tudo").to_string(),
    }
}

pub fn machine_state_label(state: MachineState) -> String {
    match state {
        MachineState::Running => t!("Em execução").to_string(),
        MachineState::Stopped => t!("Parada").to_string(),
        MachineState::Starting => t!("Iniciando").to_string(),
        MachineState::Stopping => t!("Parando…").to_string(),
        MachineState::Provisioning => t!("Provisionando").to_string(),
        MachineState::Error => t!("Erro").to_string(),
        MachineState::Unknown => t!("Desconhecido").to_string(),
    }
}

pub fn setting_label(key: &str) -> String {
    match key {
        "general.language" => t!("Idioma da interface").to_string(),
        "appearance.theme" => t!("Tema").to_string(),
        "engine.mode" => t!("Modo do engine").to_string(),
        "engine.socket" => t!("Socket do Podman").to_string(),
        "agent.mcp.enabled" => t!("Servidor MCP local").to_string(),
        "agent.policy" => t!("Política de permissões").to_string(),
        "agent.trustDestructive" => t!("Confiar em ações destrutivas").to_string(),
        "agent.exec.enabled" => t!("Permitir exec por agentes").to_string(),
        "agent.files.enabled" => t!("Permitir transferência de arquivos").to_string(),
        "agent.allowedLocalPaths" => t!("Diretórios permitidos").to_string(),
        "agent.allowTools" => t!("Ferramentas permitidas").to_string(),
        "agent.denyTools" => t!("Ferramentas bloqueadas").to_string(),
        "agent.output.maxBytes" => t!("Limite de saída por ferramenta (bytes)").to_string(),
        "agent.rateLimitPerMinute" => t!("Limite de chamadas por minuto").to_string(),
        "agent.callTimeoutSeconds" => t!("Timeout de chamada (s)").to_string(),
        "agent.approval.timeoutSeconds" => t!("Timeout de aprovação (s)").to_string(),
        "agent.audit.retentionDays" => t!("Retenção da auditoria (dias)").to_string(),
        "agent.allowRootful" => t!("Permitir mutações com engine rootful").to_string(),
        "agent.mcp.http.enabled" => t!("MCP via HTTP loopback (v2)").to_string(),
        "agent.mcp.httpPort" => t!("Porta do MCP HTTP").to_string(),
        other => humanize_setting_key(other),
    }
}

/// Fallback humano para chave de setting desconhecida: remove o prefixo de
/// namespace (`appearance.`), separa camelCase/`_` e capitaliza.
pub fn humanize_setting_key(key: &str) -> String {
    let short = key.rsplit('.').next().unwrap_or(key).trim();
    if short.is_empty() {
        return key.to_string();
    }
    let mut out = String::new();
    let mut prev_lower = false;
    for ch in short.chars() {
        if ch == '_' || ch == '-' {
            if !out.ends_with(' ') {
                out.push(' ');
            }
            prev_lower = false;
        } else if ch.is_uppercase() && prev_lower {
            out.push(' ');
            out.push(ch.to_ascii_lowercase());
            prev_lower = false;
        } else {
            out.push(ch.to_ascii_lowercase());
            prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
        }
    }
    let mut chars = out.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => out,
    }
}

fn bool_setting_label(value: bool) -> String {
    if value {
        t!("Ativado").to_string()
    } else {
        t!("Desativado").to_string()
    }
}

/// Rótulo localizado do valor de uma setting (ex.: `appearance.theme=dark` -> "Escuro").
pub fn setting_value_label(key: &str, value: &Value) -> String {
    match (key, value) {
        ("appearance.theme", Value::String(s)) => match s.as_str() {
            "light" => t!("Claro").to_string(),
            "dark" => t!("Escuro").to_string(),
            "system" => t!("Sistema").to_string(),
            other => other.to_string(),
        },
        ("appearance.density", Value::String(s)) => match s.as_str() {
            "compact" => t!("Compacta").to_string(),
            "comfortable" => t!("Padrão").to_string(),
            other => other.to_string(),
        },
        ("appearance.reducedMotion", Value::Bool(b)) => bool_setting_label(*b),
        ("general.language", Value::String(s)) => match s.as_str() {
            "pt-BR" => t!("Português (Brasil)").to_string(),
            "en-US" => t!("English (US)").to_string(),
            other => other.to_string(),
        },
        ("engine.mode", Value::String(s)) => match s.as_str() {
            "rootless" => "Rootless".to_string(),
            "rootful" => "Rootful".to_string(),
            other => other.to_string(),
        },
        ("agent.policy", Value::String(s)) => match s.as_str() {
            "read-only" => t!("Somente leitura").to_string(),
            "ask" => t!("Confirmar mutações").to_string(),
            "trusted" => t!("Liberar tudo").to_string(),
            other => other.to_string(),
        },
        (_, Value::Bool(b)) => bool_setting_label(*b),
        (_, Value::String(s)) => s.clone(),
        (_, Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        (_, Value::Null) => "—".to_string(),
        (_, other) => other.to_string(),
    }
}

/// Mensagem de confirmação de `settings.set` com rótulo e valor localizados.
pub fn setting_applied_text(key: &str, value: Option<&Value>) -> String {
    let label = setting_label(key);
    match value {
        Some(value) => t!(
            "Configuração aplicada: %{key} — %{value}",
            key = label,
            value = setting_value_label(key, value)
        )
        .to_string(),
        None => t!("Configuração aplicada: %{key}", key = label).to_string(),
    }
}

pub fn setting_description(key: &str, fallback: &str) -> String {
    match key {
        "agent.policy" => t!("Somente leitura, confirmar mutações ou liberar tudo.").to_string(),
        "agent.mcp.enabled" => {
            t!("Permite que clientes autorizados controlem containers e VMs via MCP.").to_string()
        }
        "appearance.theme" => t!("Segue o sistema, ou força o tema claro/escuro.").to_string(),
        "general.language" => t!("Idioma da interface (pt-BR ou en-US).").to_string(),
        _ if !fallback.is_empty() => fallback.to_string(),
        _ => String::new(),
    }
}

pub fn completion_text(action: &str, target: &str) -> (ToastKind, String) {
    match action {
        "container.start" => (
            ToastKind::Success,
            t!("Container “%{name}” iniciado", name = target).to_string(),
        ),
        "container.stop" => (
            ToastKind::Success,
            t!("Container “%{name}” parado", name = target).to_string(),
        ),
        "container.restart" => (
            ToastKind::Success,
            t!("Container “%{name}” reiniciado", name = target).to_string(),
        ),
        "container.pause" => (
            ToastKind::Info,
            t!("Container “%{name}” pausado", name = target).to_string(),
        ),
        "container.unpause" => (
            ToastKind::Success,
            t!("Container “%{name}” retomado", name = target).to_string(),
        ),
        "container.create" => (
            ToastKind::Success,
            t!("Container “%{name}” criado", name = target).to_string(),
        ),
        "container.remove" => {
            if let Ok(count) = target.parse::<usize>() {
                if count == 1 {
                    (ToastKind::Success, t!("Container removido").to_string())
                } else {
                    (
                        ToastKind::Success,
                        t!("%{count} containers removidos", count = count).to_string(),
                    )
                }
            } else {
                (ToastKind::Success, t!("Container removido").to_string())
            }
        }
        "image.pull" => (
            ToastKind::Success,
            t!("Imagem “%{name}” puxada", name = target).to_string(),
        ),
        "image.remove" => (
            ToastKind::Success,
            t!("Imagem “%{name}” removida", name = target).to_string(),
        ),
        "image.prune" => (
            ToastKind::Success,
            t!(
                "Limpeza de imagens concluída (%{count} removidas)",
                count = target
            )
            .to_string(),
        ),
        "volume.create" => (
            ToastKind::Success,
            t!("Volume “%{name}” criado", name = target).to_string(),
        ),
        "volume.remove" => (
            ToastKind::Success,
            t!("Volume “%{name}” removido", name = target).to_string(),
        ),
        "volume.prune" => (
            ToastKind::Success,
            t!(
                "Limpeza de volumes concluída (%{count} removidos)",
                count = target
            )
            .to_string(),
        ),
        "network.create" => (
            ToastKind::Success,
            t!("Rede “%{name}” criada", name = target).to_string(),
        ),
        "network.remove" => (
            ToastKind::Success,
            t!("Rede “%{name}” removida", name = target).to_string(),
        ),
        "machine.create" => (
            ToastKind::Success,
            t!("Máquina “%{name}” criada", name = target).to_string(),
        ),
        "machine.start" => (
            ToastKind::Success,
            t!("Máquina “%{name}” iniciada", name = target).to_string(),
        ),
        "machine.stop" => (
            ToastKind::Success,
            t!("Máquina “%{name}” parada", name = target).to_string(),
        ),
        "machine.restart" => (
            ToastKind::Success,
            t!("Máquina “%{name}” reiniciada", name = target).to_string(),
        ),
        "machine.delete" => (
            ToastKind::Success,
            t!("Máquina “%{name}” excluída", name = target).to_string(),
        ),
        "machine.clone" => (
            ToastKind::Success,
            t!("Máquina clonada: %{name}", name = target).to_string(),
        ),
        "machine.update" => (
            ToastKind::Success,
            t!("Recursos de “%{name}” atualizados", name = target).to_string(),
        ),
        "snapshot.create" => (
            ToastKind::Success,
            t!("Snapshot criado: %{name}", name = target).to_string(),
        ),
        "snapshot.restore" => (
            ToastKind::Success,
            t!("Snapshot restaurado: %{name}", name = target).to_string(),
        ),
        "snapshot.remove" => (
            ToastKind::Success,
            t!("Snapshot “%{name}” removido", name = target).to_string(),
        ),
        "ports.set" => (
            ToastKind::Success,
            t!("Portas de “%{name}” atualizadas", name = target).to_string(),
        ),
        "settings.set" => (ToastKind::Success, setting_applied_text(target, None)),
        "connection.revoke" => (ToastKind::Success, t!("Conexão revogada").to_string()),
        "connection.revokeAll" => (
            ToastKind::Success,
            t!("Todas as conexões foram revogadas").to_string(),
        ),
        "terminal.open" => (
            ToastKind::Info,
            t!("Terminal aberto para %{name}", name = target).to_string(),
        ),
        _ => (ToastKind::Success, format!("{action} · {target}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::rpc::ErrorInfo;
    use crate::components::toast::ToastKind;

    #[test]
    fn locales_switch_and_translate() {
        let _guard = locale_guard();
        set_locale("pt-BR");
        assert!(is_pt_br());
        let pt = field_error_text(&FieldError::Required);
        let pt_cmd = field_error_text(&FieldError::CommandInvalid);
        assert_eq!(pt_cmd, "Comando inválido: aspas ou escape sem fechamento");
        set_locale("en-US");
        assert!(!is_pt_br());
        let en = field_error_text(&FieldError::Required);
        let en_cmd = field_error_text(&FieldError::CommandInvalid);
        assert_ne!(pt, en);
        assert_ne!(pt_cmd, en_cmd);
        assert_eq!(en_cmd, "Invalid command: unclosed quote or escape");
        set_locale("pt-BR");
    }

    #[test]
    fn locale_resolution_prefers_config_then_env() {
        let _guard = crate::i18n::locale_guard();
        assert_eq!(resolve_locale(Some("en-US"), Some("pt_BR.UTF-8")), "en-US");
        assert_eq!(resolve_locale(Some("pt-BR"), Some("en_US.UTF-8")), "pt-BR");
        assert_eq!(resolve_locale(None, Some("en_US.UTF-8")), "en-US");
        assert_eq!(resolve_locale(None, Some("pt_BR.UTF-8")), "pt-BR");
        assert_eq!(resolve_locale(None, None), "pt-BR");
        assert_eq!(resolve_locale(Some("garbage"), Some("en_GB")), "en-US");
    }

    #[test]
    fn safe_message_hides_os_errors_and_secrets() {
        let _guard = locale_guard();
        set_locale("pt-BR");
        let raw = safe_message("No such file or directory (os error 2)");
        assert!(!raw.contains("os error"));
        let secret = safe_message("API_TOKEN=segredo123");
        assert!(!secret.contains("segredo123"));
        set_locale("pt-BR");
    }

    #[test]
    fn setting_label_and_value_are_localized() {
        let _guard = locale_guard();
        set_locale("pt-BR");
        assert_eq!(setting_label("appearance.theme"), "Tema");
        assert_eq!(
            setting_value_label("appearance.theme", &serde_json::json!("light")),
            "Claro"
        );
        assert_eq!(
            setting_value_label("appearance.theme", &serde_json::json!("dark")),
            "Escuro"
        );
        assert_eq!(
            setting_value_label("appearance.density", &serde_json::json!("compact")),
            "Compacta"
        );
        assert_eq!(
            setting_applied_text("appearance.theme", Some(&serde_json::json!("light"))),
            "Configuração aplicada: Tema — Claro"
        );
        assert_eq!(setting_label("appearance.customKey"), "Custom key");
        assert_eq!(
            humanize_setting_key("appearance.reducedMotion"),
            "Reduced motion"
        );
        assert_eq!(humanize_setting_key("unknown_key"), "Unknown key");
        set_locale("en-US");
        assert_eq!(setting_label("appearance.theme"), "Theme");
        assert_eq!(
            setting_value_label("appearance.theme", &serde_json::json!("dark")),
            "Dark"
        );
        assert_eq!(
            setting_applied_text("appearance.theme", Some(&serde_json::json!("light"))),
            "Setting applied: Theme — Light"
        );
        assert_eq!(setting_label("appearance.customKey"), "Custom key");
        set_locale("pt-BR");
    }

    #[test]
    fn action_titles_are_actionable() {
        let _guard = locale_guard();
        let info = ErrorInfo {
            method: "containers.remove".into(),
            code: "PODSTACK_NOT_FOUND".into(),
            rpc_code: -32002,
            message: "não encontrado".into(),
            remediation: None,
            retryable: false,
        };
        set_locale("pt-BR");
        assert_eq!(error_title_for(&info), "Recurso não encontrado");
        let (kind, title) = completion_text("container.start", "api");
        assert_eq!(kind, ToastKind::Success);
        assert!(title.contains("api"));
    }
}
