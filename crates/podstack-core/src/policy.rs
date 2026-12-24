// SPDX-License-Identifier: GPL-3.0-or-later
//! Política de autorização de agentes (autoridade no daemon).
//!
//! Classes de risco (`docs/port/08-agentic-mcp-skill.md` §4.3):
//! 0 leitura, 1 mutação comum, 2 destrutiva, 3 alto risco, 4 privilegiada
//! (nunca exposta). O modo default do V1 é **Trusted** (decisão D16), com
//! destrutivas/alto risco ainda exigindo aprovação.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Classe de risco de uma capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum RiskClass {
    /// 0 — leitura.
    Read = 0,
    /// 1 — mutação idempotente/segura.
    Mutate = 1,
    /// 2 — destrutiva.
    Destructive = 2,
    /// 3 — alto risco (exec, arquivos, export/import, LAN, push, Compose up/build).
    HighRisk = 3,
    /// 4 — privilegiada/helper/setup/updates (nunca exposta a agentes).
    Privileged = 4,
}

/// Modo de aprovação configurado em `agent.policy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PolicyMode {
    /// Só leitura.
    ReadOnly,
    /// Mutações comuns permitidas; destrutivas/alto risco sempre perguntam.
    Ask,
    /// Acesso total (default V1 por D16); destrutivas/alto risco perguntam
    /// salvo flags específicas.
    #[default]
    Trusted,
}

/// Resultado da avaliação de política.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PolicyOutcome {
    /// Executa direto.
    Allow,
    /// Exige aprovação explícita do usuário (modal no app).
    RequireApproval,
    /// Nega com `PODSTACK_PERMISSION_DENIED`/`PODSTACK_CONSENT_REQUIRED`.
    Deny,
}

/// Configuração efetiva de política (derivada de `agent.*` e estado do engine).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyConfig {
    pub mode: PolicyMode,
    pub trust_destructive: bool,
    pub exec_enabled: bool,
    pub files_enabled: bool,
    pub allow_rootful: bool,
    pub rootful: bool,
    pub allow_tools: Vec<String>,
    pub deny_tools: Vec<String>,
}

impl Default for PolicyConfig {
    fn default() -> Self {
        Self {
            mode: PolicyMode::Trusted,
            trust_destructive: false,
            exec_enabled: true,
            files_enabled: true,
            allow_rootful: false,
            rootful: false,
            allow_tools: Vec::new(),
            deny_tools: Vec::new(),
        }
    }
}

impl PolicyConfig {
    fn listed(tools: &[String], capability: &str) -> bool {
        tools
            .iter()
            .any(|item| item == capability || item.replace('_', ".").ends_with(capability))
    }

    fn capability_enabled(&self, capability: &str) -> bool {
        let lower = capability.to_ascii_lowercase();
        if lower.contains("exec") && !self.exec_enabled {
            return false;
        }
        let files_related = lower.contains("files")
            || lower.contains(".export")
            || lower.contains(".import")
            || lower.contains(".prune")
            || lower.contains(".push");
        if files_related && !self.files_enabled {
            return false;
        }
        true
    }
}

/// Avalia `capability` (ex.: `containers.remove`) na classe `risk`.
pub fn evaluate(config: &PolicyConfig, risk: RiskClass, capability: &str) -> PolicyOutcome {
    // classe 4 nunca é exposta
    if risk == RiskClass::Privileged {
        return PolicyOutcome::Deny;
    }
    // denylist vence; allowlist não vazia restringe
    if !config.deny_tools.is_empty() && PolicyConfig::listed(&config.deny_tools, capability) {
        return PolicyOutcome::Deny;
    }
    if !config.allow_tools.is_empty() && !PolicyConfig::listed(&config.allow_tools, capability) {
        return PolicyOutcome::Deny;
    }
    // rootful sem opt-in nega mutações
    if config.rootful && !config.allow_rootful && risk >= RiskClass::Mutate {
        return PolicyOutcome::Deny;
    }
    match config.mode {
        PolicyMode::ReadOnly => match risk {
            RiskClass::Read => PolicyOutcome::Allow,
            _ => PolicyOutcome::Deny,
        },
        PolicyMode::Ask => match risk {
            RiskClass::Read => PolicyOutcome::Allow,
            RiskClass::Mutate => PolicyOutcome::Allow,
            RiskClass::Destructive => PolicyOutcome::RequireApproval,
            RiskClass::HighRisk => {
                if config.capability_enabled(capability) {
                    PolicyOutcome::RequireApproval
                } else {
                    PolicyOutcome::Deny
                }
            }
            RiskClass::Privileged => PolicyOutcome::Deny,
        },
        PolicyMode::Trusted => match risk {
            RiskClass::Read | RiskClass::Mutate => PolicyOutcome::Allow,
            RiskClass::Destructive => {
                if config.trust_destructive {
                    PolicyOutcome::Allow
                } else {
                    PolicyOutcome::RequireApproval
                }
            }
            RiskClass::HighRisk => {
                if config.capability_enabled(capability) {
                    PolicyOutcome::RequireApproval
                } else {
                    PolicyOutcome::Deny
                }
            }
            RiskClass::Privileged => PolicyOutcome::Deny,
        },
    }
}

/// Pedido de aprovação vinculado a capability + hash dos argumentos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: String,
    pub client: String,
    pub capability: String,
    /// `sha256:<hex>` dos argumentos canônicos.
    pub args_hash: String,
    pub risk: RiskClass,
    /// Resumo legível/targets canônicos para a UI.
    pub summary: String,
    pub args: Value,
    /// Instante de expiração (RFC 3339 UTC); expirar nega.
    pub expires_at: String,
}

/// Decisão do usuário sobre um [`ApprovalRequest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApprovalDecision {
    /// Permitir apenas esta chamada.
    AllowOnce,
    /// Permitir nesta sessão (TTL; nunca para classe 3).
    AllowSession,
    /// Negar (também usado em timeout/sem GUI).
    Deny,
}

impl ApprovalDecision {
    pub fn is_allow(self) -> bool {
        matches!(self, Self::AllowOnce | Self::AllowSession)
    }
}

/// Decisão de auditoria correspondente (`decision` do registro de auditoria).
pub fn audit_decision_label(decision: ApprovalDecision, mode: PolicyMode) -> &'static str {
    match decision {
        ApprovalDecision::AllowOnce => "approved-once",
        ApprovalDecision::AllowSession => "approved-session",
        ApprovalDecision::Deny => "denied-user",
        // `mode` reservado para distinguir negações de política no futuro
        #[allow(unreachable_patterns)]
        _ => match mode {
            PolicyMode::ReadOnly | PolicyMode::Ask | PolicyMode::Trusted => "denied-policy",
        },
    }
}
