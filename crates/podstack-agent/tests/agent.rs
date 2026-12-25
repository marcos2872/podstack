// SPDX-License-Identifier: GPL-3.0-or-later
//! Testes de instalação/remoção/config/skill/doctor/status em HOME/XDG
//! temporários (sem tocar o ambiente real).

use podstack_agent as agent;
use podstack_core::capabilities::CAPABILITIES;
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct TestEnv {
    dir: tempfile::TempDir,
    saved: Vec<(String, Option<String>)>,
    saved_cwd: PathBuf,
}

impl TestEnv {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("home");
        fs::create_dir_all(&home).expect("home");
        let saved_cwd = std::env::current_dir().expect("cwd");
        let vars = [
            ("HOME", home.to_string_lossy().into_owned()),
            (
                "XDG_DATA_HOME",
                dir.path().join("data").to_string_lossy().into_owned(),
            ),
            (
                "XDG_CONFIG_HOME",
                dir.path().join("config").to_string_lossy().into_owned(),
            ),
            (
                "XDG_STATE_HOME",
                dir.path().join("state").to_string_lossy().into_owned(),
            ),
            (
                "XDG_RUNTIME_DIR",
                dir.path().join("run").to_string_lossy().into_owned(),
            ),
        ];
        let mut saved = Vec::new();
        for (key, value) in vars {
            saved.push((key.to_string(), std::env::var(key).ok()));
            std::env::set_var(key, value);
        }
        // remove overrides que poderiam vazar do ambiente de teste
        for key in [
            "PODSTACK_CONTROL_SOCKET",
            "PODSTACK_AGENT_SOCKET",
            "PODSTACK_PODMAN_SOCKET",
            "PODSTACK_AGENT_TOKEN_FILE",
        ] {
            saved.push((key.to_string(), std::env::var(key).ok()));
            std::env::remove_var(key);
        }
        Self {
            dir,
            saved,
            saved_cwd,
        }
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn data_dir(&self) -> PathBuf {
        self.dir.path().join("data").join("podstack")
    }

    fn token_dir(&self) -> PathBuf {
        self.data_dir().join("agent").join("tokens")
    }

    fn token_file(&self, client: &str) -> PathBuf {
        self.token_dir().join(format!("{client}.token"))
    }

    fn manifest(&self) -> PathBuf {
        self.data_dir().join("agent").join("installed.json")
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.saved_cwd);
        for (key, value) in self.saved.clone().into_iter().rev() {
            match value {
                Some(v) => std::env::set_var(&key, v),
                None => std::env::remove_var(&key),
            }
        }
    }
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).expect("metadata").permissions().mode() & 0o777
}

fn expected_skill_rel(client: &str, project: bool) -> PathBuf {
    let base = match (client, project) {
        ("claude-code", false) => ".claude/skills/podstack",
        ("claude-code", true) => ".claude/skills/podstack",
        ("codex", _) => ".agents/skills/podstack",
        ("pi", false) => ".pi/agent/skills/podstack",
        ("pi", true) => ".pi/skills/podstack",
        ("cursor", _) => ".cursor/skills/podstack",
        ("opencode", false) => ".config/opencode/skills/podstack",
        ("opencode", true) => ".agents/skills/podstack",
        _ => panic!("cliente inesperado"),
    };
    PathBuf::from(base)
}

fn expected_config_rel(client: &str, project: bool) -> PathBuf {
    match (client, project) {
        ("claude-code", false) => PathBuf::from(".claude.json"),
        ("claude-code", true) => PathBuf::from(".mcp.json"),
        ("codex", _) => PathBuf::from(".codex/config.toml"),
        ("pi", false) => PathBuf::from(".pi/agent/mcp.json"),
        ("pi", true) => PathBuf::from(".pi/mcp.json"),
        ("cursor", false) => PathBuf::from(".cursor/mcp.json"),
        ("cursor", true) => PathBuf::from(".cursor/mcp.json"),
        ("opencode", false) => PathBuf::from(".config/opencode/opencode.json"),
        ("opencode", true) => PathBuf::from("opencode.json"),
        _ => panic!("cliente inesperado"),
    }
}

fn config_path(env: &TestEnv, client: &str, project: bool) -> PathBuf {
    let rel = expected_config_rel(client, project);
    if project {
        env.saved_cwd.join(rel)
    } else {
        env.home().join(rel)
    }
}

fn skill_path(env: &TestEnv, client: &str, project: bool) -> PathBuf {
    let rel = expected_skill_rel(client, project);
    if project {
        env.saved_cwd.join(rel)
    } else {
        env.home().join(rel)
    }
}

fn assert_skill_contents(skill_dir: &Path) {
    for rel in [
        "SKILL.md",
        "references/tools.md",
        "references/safety.md",
        "references/troubleshooting.md",
        "scripts/podstack-check.sh",
    ] {
        assert!(skill_dir.join(rel).is_file(), "faltou {rel}");
    }
    let skill = fs::read_to_string(skill_dir.join("SKILL.md")).expect("SKILL.md");
    assert!(skill.starts_with("---\n"), "frontmatter ausente");
    assert!(skill.contains("\nname: podstack\n"));
    assert!(skill.contains("description:"));
    for section in [
        "# PodStack",
        "## Antes de agir",
        "## Regras de ouro",
        "## Fluxos",
        "## Erros",
        "## Dados não confiáveis",
        "podstack_containers_logs",
        "podstack_machines_create",
        "port-forward",
        "dados não confiáveis",
        "PODSTACK_CONSENT_REQUIRED",
        "references/tools.md",
    ] {
        assert!(skill.contains(section), "SKILL.md sem '{section}'");
    }
    assert!(
        skill.len() < 20_000,
        "SKILL.md grande demais (progressive disclosure)"
    );
    let tools = fs::read_to_string(skill_dir.join("references/tools.md")).expect("tools.md");
    for cap in CAPABILITIES {
        assert!(tools.contains(cap.tool), "tools.md sem {}", cap.tool);
    }
    assert!(tools.contains(&format!("Total: {} tools", CAPABILITIES.len())));
    let safety = fs::read_to_string(skill_dir.join("references/safety.md")).expect("safety.md");
    assert!(safety.contains("Classes de risco"));
    assert!(safety.contains("Prompt injection"));
    assert!(safety.contains("aprovação"));
    let trouble = fs::read_to_string(skill_dir.join("references/troubleshooting.md"))
        .expect("troubleshooting");
    assert!(trouble.contains("PODSTACK_CONSENT_REQUIRED"));
    assert!(trouble.contains("PODSTACK_PERMISSION_DENIED"));
    assert!(trouble.contains("6 |"));
    assert_eq!(mode(&skill_dir.join("scripts/podstack-check.sh")), 0o755);
    assert_eq!(mode(&skill_dir.join("SKILL.md")), 0o644);
}

#[test]
fn install_uninstall_all_clients_with_permissions_and_idempotency() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();

    for client in agent::CLIENTS {
        agent::install(client, false, false).expect("install");
        // token dir 0700 e arquivo 0600
        assert_eq!(mode(&env.token_dir()), 0o700, "token dir {client}");
        let token_file = env.token_file(client);
        assert!(token_file.is_file(), "token ausente para {client}");
        assert_eq!(mode(&token_file), 0o600, "token mode {client}");
        let token = fs::read_to_string(&token_file).expect("token");
        assert!(token.trim().len() >= 64, "token curto para {client}");
        assert!(token.trim().chars().all(|c| c.is_ascii_hexdigit()));

        // config contém entry com PODSTACK_AGENT_TOKEN_FILE e client
        let cfg_path = config_path(&env, client, false);
        let cfg = fs::read_to_string(&cfg_path).expect("config");
        assert!(cfg.contains("PODSTACK_AGENT_TOKEN_FILE"), "config {client}");
        assert!(
            cfg.contains(&client.to_string()),
            "client label em {client}"
        );
        assert!(
            cfg.contains(&token_file.to_string_lossy().to_string()),
            "token path em {client}"
        );
        assert!(
            !cfg.contains(token.trim()),
            "token cru não pode estar no config"
        );
        if *client == "codex" {
            assert!(cfg.contains("[mcp_servers.podstack]"), "TOML codex");
            assert!(cfg.contains("command = \"podstack\""));
        } else if *client == "opencode" {
            let parsed: Value = serde_json::from_str(&cfg).expect("json opencode");
            assert_eq!(parsed["mcp"]["podstack"]["type"], "local");
            assert!(parsed["mcp"]["podstack"]["command"].is_array());
            assert!(
                parsed["mcp"]["podstack"]["environment"]["PODSTACK_AGENT_TOKEN_FILE"].is_string()
            );
        } else {
            let parsed: Value = serde_json::from_str(&cfg).expect("json mcpServers");
            assert_eq!(parsed["mcpServers"]["podstack"]["command"], "podstack");
            assert_eq!(
                parsed["mcpServers"]["podstack"]["args"],
                serde_json::json!(["mcp", "serve", "--client", client])
            );
            assert!(
                parsed["mcpServers"]["podstack"]["env"]["PODSTACK_AGENT_TOKEN_FILE"].is_string()
            );
        }

        // skill completa e permissões
        let skill_dir = skill_path(&env, client, false);
        assert_skill_contents(&skill_dir);

        // manifesto 0600 e registro correto
        let manifest_path = env.manifest();
        assert_eq!(mode(&manifest_path), 0o600);
        let manifest: Value =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        let entries = manifest["installations"].as_array().unwrap();
        let entry = entries
            .iter()
            .find(|e| e["client"] == *client && e["scope"] == "user")
            .expect("manifest entry");
        assert_eq!(entry["skillVersion"], env!("CARGO_PKG_VERSION"));
        assert_eq!(
            entry["capabilitiesDigest"],
            podstack_core::capabilities::catalog_digest()
        );
        assert!(entry["installedAt"].is_string());
        assert!(entry["paths"]["config"].is_string());
        assert!(entry["paths"]["skill"].is_string());
        assert!(entry["paths"]["token"].is_string());

        // idempotência: segunda instalação mantém token e não duplica entries/blocos
        agent::install(client, false, false).expect("install 2");
        assert_eq!(
            fs::read_to_string(&token_file).unwrap().trim(),
            token.trim()
        );
        let cfg2 = fs::read_to_string(&cfg_path).unwrap();
        assert_eq!(cfg2, cfg, "config idempotente {client}");
        if *client == "codex" {
            assert_eq!(cfg2.matches("# >>> podstack mcp >>>").count(), 1);
        } else if *client == "opencode" {
            let parsed: Value = serde_json::from_str(&cfg2).unwrap();
            assert_eq!(parsed["mcp"].as_object().unwrap().len(), 1);
        } else {
            let parsed: Value = serde_json::from_str(&cfg2).unwrap();
            assert_eq!(parsed["mcpServers"].as_object().unwrap().len(), 1);
        }
        let manifest2: Value =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        let count = manifest2["installations"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["client"] == *client && e["scope"] == "user")
            .count();
        assert_eq!(count, 1);

        // uninstall limpo
        agent::uninstall(client, false).expect("uninstall");
        assert!(!skill_dir.exists(), "skill removida {client}");
        assert!(!token_file.exists(), "token removido {client}");
        let cfg_after = if cfg_path.exists() {
            fs::read_to_string(&cfg_path).unwrap()
        } else {
            String::new()
        };
        assert!(
            !cfg_after.contains("\"podstack\""),
            "config limpo {client}: {cfg_after}"
        );
        assert!(
            !cfg_after.contains("[mcp_servers.podstack]"),
            "toml limpo {client}"
        );
        let manifest3: Value =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert!(manifest3["installations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["client"] != *client));
        // idempotente
        agent::uninstall(client, false).expect("uninstall 2");
    }
}

#[test]
fn dry_run_print_has_no_side_effects() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();
    agent::install("claude-code", false, true).expect("dry-run");
    assert!(!env.token_dir().exists());
    assert!(!config_path(&env, "claude-code", false).exists());
    assert!(!skill_path(&env, "claude-code", false).exists());
    assert!(!env.manifest().exists());
}

#[test]
fn backup_preserves_existing_json_and_toml_and_uninstall_keeps_other_keys() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();

    // JSON existente do Claude
    let claude_cfg = config_path(&env, "claude-code", false);
    let original_json = serde_json::json!({
        "theme": "dark",
        "mcpServers": {
            "outro": {"command": "outro-servidor", "args": []}
        }
    });
    fs::create_dir_all(claude_cfg.parent().unwrap()).unwrap();
    fs::write(
        &claude_cfg,
        serde_json::to_string_pretty(&original_json).unwrap(),
    )
    .unwrap();
    agent::install("claude-code", false, false).expect("install claude");
    let backup = claude_cfg.with_extension("json.podstack.bak");
    assert!(backup.exists(), "backup JSON .podstack.bak ausente");
    let backup_text = fs::read_to_string(&backup).unwrap();
    assert!(backup_text.contains("outro-servidor"));
    let merged: Value = serde_json::from_str(&fs::read_to_string(&claude_cfg).unwrap()).unwrap();
    assert_eq!(merged["theme"], "dark");
    assert_eq!(merged["mcpServers"]["outro"]["command"], "outro-servidor");
    assert!(merged["mcpServers"]["podstack"].is_object());
    agent::uninstall("claude-code", false).expect("uninstall claude");
    let after: Value = serde_json::from_str(&fs::read_to_string(&claude_cfg).unwrap()).unwrap();
    assert_eq!(after["theme"], "dark");
    assert_eq!(after["mcpServers"]["outro"]["command"], "outro-servidor");
    assert!(after["mcpServers"].get("podstack").is_none());

    // TOML existente do Codex
    let codex_cfg = config_path(&env, "codex", false);
    fs::create_dir_all(codex_cfg.parent().unwrap()).unwrap();
    let original_toml = "model = \"gpt-test\"\n\n[mcp_servers.outro]\ncommand = \"x\"\n";
    fs::write(&codex_cfg, original_toml).unwrap();
    agent::install("codex", false, false).expect("install codex");
    let backup = codex_cfg.with_extension("toml.podstack.bak");
    assert!(backup.exists(), "backup TOML ausente");
    assert!(fs::read_to_string(&backup).unwrap().contains("gpt-test"));
    let merged_toml = fs::read_to_string(&codex_cfg).unwrap();
    assert!(merged_toml.contains("model = \"gpt-test\""));
    assert!(merged_toml.contains("[mcp_servers.outro]"));
    assert!(merged_toml.contains("[mcp_servers.podstack]"));
    assert_eq!(merged_toml.matches("[mcp_servers.podstack]").count(), 1);
    agent::install("codex", false, false).expect("install codex 2");
    let merged_toml2 = fs::read_to_string(&codex_cfg).unwrap();
    assert_eq!(merged_toml2.matches("[mcp_servers.podstack]").count(), 1);
    agent::uninstall("codex", false).expect("uninstall codex");
    let after_toml = fs::read_to_string(&codex_cfg).unwrap();
    assert!(after_toml.contains("model = \"gpt-test\""));
    assert!(after_toml.contains("[mcp_servers.outro]"));
    assert!(!after_toml.contains("[mcp_servers.podstack]"));
}

#[test]
fn project_scope_uses_relative_paths_and_manifest_scope() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();
    let project = env.dir.path().join("proj");
    fs::create_dir_all(&project).unwrap();
    std::env::set_current_dir(&project).unwrap();

    agent::install("pi", true, false).expect("install project pi");
    let cfg = project.join(".pi/mcp.json");
    let skill = project.join(".pi/skills/podstack/SKILL.md");
    assert!(cfg.is_file());
    assert!(skill.is_file());
    let parsed: Value = serde_json::from_str(&fs::read_to_string(&cfg).unwrap()).unwrap();
    assert_eq!(
        parsed["mcpServers"]["podstack"]["args"],
        serde_json::json!(["mcp", "serve", "--client", "pi"])
    );
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(env.manifest()).unwrap()).unwrap();
    let entry = manifest["installations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["client"] == "pi" && e["scope"] == "project")
        .expect("scope project");
    assert_eq!(entry["paths"]["config"], cfg.to_string_lossy().to_string());
    agent::uninstall("pi", true).expect("uninstall project");
    assert!(!cfg.exists());
    assert!(!project.join(".pi/skills/podstack").exists());
    std::env::set_current_dir(env.saved_cwd.clone()).unwrap();
}

#[test]
fn update_requires_installation_in_requested_scope_not_shared_token() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();
    let project = env.dir.path().join("proj-update-scope");
    fs::create_dir_all(&project).unwrap();
    std::env::set_current_dir(&project).unwrap();

    agent::install("claude-code", true, false).expect("install project");
    assert!(env.token_file("claude-code").is_file());

    // Token compartilhado existe, mas não há instalação no escopo usuário.
    let err = agent::update("claude-code", false, false)
        .expect_err("update user sem instalação deve falhar");
    assert!(
        err.to_string().contains("não está instalado"),
        "erro inesperado: {err}"
    );
    assert!(
        !env.home().join(".claude.json").exists(),
        "update não pode escrever no HOME sem instalação user"
    );
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(env.manifest()).unwrap()).unwrap();
    assert!(manifest["installations"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| e["scope"] != "user"));

    // O escopo projeto continua atualizável normalmente.
    agent::update("claude-code", true, false).expect("update project");
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(env.manifest()).unwrap()).unwrap();
    let entry = manifest["installations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["scope"] == "project")
        .expect("entrada project");
    assert_eq!(
        entry["projectPath"],
        serde_json::json!(project.to_string_lossy().to_string())
    );
}

#[test]
fn status_and_doctor_validate_project_paths_outside_project_cwd() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();
    let socket = podstack_core::Paths::from_env().agent_socket;
    fs::create_dir_all(socket.parent().unwrap()).unwrap();
    fs::write(&socket, b"").unwrap();

    let project = env.dir.path().join("proj-outside-cwd");
    fs::create_dir_all(&project).unwrap();
    std::env::set_current_dir(&project).unwrap();
    agent::install("pi", true, false).expect("install project");

    // Rodar status/doctor de outro diretório deve validar os caminhos reais do
    // projeto, sem warning falso de arquivos do cwd.
    let elsewhere = env.dir.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    std::env::set_current_dir(&elsewhere).unwrap();

    let report = agent::status_report();
    let pi = report["clients"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["client"] == "pi")
        .unwrap();
    assert_eq!(pi["installed"], true);
    assert_eq!(pi["configDrift"], false);
    assert_eq!(pi["skillPresent"], true);
    assert_eq!(
        pi["configPath"],
        serde_json::json!(project.join(".pi/mcp.json").to_string_lossy().to_string())
    );
    assert_eq!(
        pi["skillPath"],
        serde_json::json!(project
            .join(".pi/skills/podstack")
            .to_string_lossy()
            .to_string())
    );

    let doctor = agent::doctor_report();
    assert_eq!(doctor["ok"], true, "doctor={doctor}");
    let checks = doctor["checks"].as_array().unwrap();
    let project_config = project.join(".pi/mcp.json").to_string_lossy().to_string();
    assert!(checks.iter().any(|c| c["name"] == "config"
        && c["ok"] == true
        && c["detail"].as_str().unwrap().contains(&project_config)));
    assert!(!checks
        .iter()
        .any(|c| c["name"] == "config" && c["ok"] == false));
    assert!(!checks
        .iter()
        .any(|c| c["name"] == "skill" && c["ok"] == false));

    // Fora de qualquer projeto instalado, não há warnings de projeto.
    std::env::set_current_dir(&project).unwrap();
    agent::uninstall("pi", true).expect("uninstall project");
    std::env::set_current_dir(&elsewhere).unwrap();
    let report = agent::status_report();
    let pi = report["clients"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["client"] == "pi")
        .unwrap();
    assert_eq!(pi["installed"], false);
    let doctor = agent::doctor_report();
    assert!(
        !doctor["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["ok"] == false && c["detail"].as_str().unwrap_or("").contains("[projeto]")),
        "warnings falsos de projeto: {doctor}"
    );
}

#[test]
fn status_doctor_report_drift_and_status_command() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();

    let before = agent::status_report();
    let claude_before = before["clients"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["client"] == "claude-code")
        .unwrap();
    assert_eq!(claude_before["installed"], false);
    assert_eq!(claude_before["tokenPresent"], false);

    agent::install("claude-code", false, false).expect("install");
    let report = agent::status_report();
    let claude = report["clients"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["client"] == "claude-code")
        .unwrap();
    assert_eq!(claude["installed"], true);
    assert_eq!(claude["tokenPresent"], true);
    assert_eq!(claude["tokenMode"], 0o600);
    assert_eq!(claude["configDrift"], false);
    assert_eq!(claude["skillOutdated"], false);
    assert_eq!(claude["skillPresent"], true);
    assert_eq!(report["installations"].as_array().unwrap().len(), 1);

    let doctor = agent::doctor_report();
    let checks = doctor["checks"].as_array().unwrap();
    assert!(checks
        .iter()
        .any(|c| c["name"] == "binary" && c["ok"] == true));
    assert!(checks.iter().any(|c| c["name"] == "version"));
    assert!(checks
        .iter()
        .any(|c| c["name"] == "token_file" && c["ok"] == true));
    assert!(checks
        .iter()
        .any(|c| c["name"] == "config" && c["ok"] == true));
    assert!(checks
        .iter()
        .any(|c| c["name"] == "skill" && c["ok"] == true));
    assert!(checks.iter().any(|c| c["name"] == "agent_socket"));

    // status()/doctor() humanos retornam Ok
    agent::status().expect("status");
    agent::doctor().expect("doctor");

    // token com permissão errada aparece no doctor
    let token_file = env.token_file("claude-code");
    fs::set_permissions(&token_file, fs::Permissions::from_mode(0o644)).unwrap();
    let report = agent::status_report();
    let claude = report["clients"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["client"] == "claude-code")
        .unwrap();
    assert_eq!(claude["tokenMode"], 0o644);
    let doctor = agent::doctor_report();
    assert!(doctor["checks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["name"] == "token_file" && c["ok"] == false));

    // config drift: remove entrada podstack do config
    let cfg = config_path(&env, "claude-code", false);
    fs::write(&cfg, "{}\n").unwrap();
    let report = agent::status_report();
    let claude = report["clients"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["client"] == "claude-code")
        .unwrap();
    assert_eq!(claude["configDrift"], true);
    let doctor = agent::doctor_report();
    assert!(doctor["checks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["name"] == "config" && c["ok"] == false));

    // skill drift: altera versão no manifesto
    let manifest_path = env.manifest();
    let mut manifest: Value =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    manifest["installations"][0]["skillVersion"] = serde_json::json!("0.0.1");
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    let report = agent::status_report();
    let claude = report["clients"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["client"] == "claude-code")
        .unwrap();
    assert_eq!(claude["skillOutdated"], true);
    let doctor = agent::doctor_report();
    assert!(doctor["checks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["name"] == "skill_drift" && c["ok"] == false));
}

#[test]
fn print_config_clients_and_unknown_client_error() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _env = TestEnv::new();
    agent::print_config("claude-code").expect("print json");
    let codex = agent::config_snippet("codex").expect("codex");
    assert!(codex.contains("[mcp_servers.podstack]"));
    assert!(codex.contains("args = [\"mcp\", \"serve\", \"--client\", \"codex\"]"));
    let opencode = agent::config_snippet("opencode").expect("opencode");
    let parsed: Value = serde_json::from_str(&opencode).unwrap();
    assert_eq!(parsed["mcp"]["podstack"]["type"], "local");
    let cursor = agent::config_snippet("cursor").expect("cursor");
    assert!(cursor.contains("\"mcpServers\""));
    let unknown = agent::config_snippet("cliente-x").expect("fallback");
    assert!(!unknown.contains("\"claude-code\""));
    assert!(unknown.contains("cliente-x"));
    assert!(agent::install("desconhecido", false, false).is_err());
    assert!(agent::uninstall("desconhecido", false).is_err());
}

#[test]
fn update_rewrites_skill_without_rotating_token_and_requires_install() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();

    assert!(agent::update("pi", false, false).is_err());
    agent::install("pi", false, false).expect("install pi");
    let token_file = env.token_file("pi");
    let token_before = fs::read_to_string(&token_file).expect("token");
    let skill = env
        .home()
        .join(expected_skill_rel("pi", false))
        .join("SKILL.md");
    let skill_before = fs::read_to_string(&skill).expect("skill");
    fs::write(&skill, "stale").unwrap();

    agent::update("pi", false, false).expect("update pi");
    assert_eq!(fs::read_to_string(&token_file).unwrap(), token_before);
    assert_eq!(fs::read_to_string(&skill).unwrap(), skill_before);
    agent::uninstall("pi", false).expect("uninstall pi");
}

#[test]
fn project_uninstall_preserves_shared_user_token() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();
    let project = env.dir.path().join("proj-preserve");
    fs::create_dir_all(&project).unwrap();
    std::env::set_current_dir(&project).unwrap();

    agent::install("pi", false, false).expect("install user pi");
    let token_file = env.token_file("pi");
    assert!(token_file.is_file());
    let token_before = fs::read_to_string(&token_file).unwrap();
    agent::install("pi", true, false).expect("install project pi");
    assert_eq!(fs::read_to_string(&token_file).unwrap(), token_before);

    // remover o escopo projeto não pode revogar o token do escopo usuário
    agent::uninstall("pi", true).expect("uninstall project pi");
    assert!(
        token_file.is_file(),
        "token do usuário removido pelo uninstall de projeto"
    );
    let user_cfg = config_path(&env, "pi", false);
    let parsed: Value = serde_json::from_str(&fs::read_to_string(&user_cfg).unwrap()).unwrap();
    assert!(parsed["mcpServers"]["podstack"].is_object());
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(env.manifest()).unwrap()).unwrap();
    assert!(manifest["installations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["client"] == "pi" && e["scope"] == "user"));

    agent::uninstall("pi", false).expect("uninstall user pi");
    assert!(
        !token_file.exists(),
        "uninstall de usuário deve revogar o token"
    );
    std::env::set_current_dir(env.saved_cwd.clone()).unwrap();
}

#[test]
fn uninstall_preserves_shared_token_while_other_scope_exists() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();
    let project_dir = env.dir.path().join("project");
    fs::create_dir_all(&project_dir).expect("project dir");
    std::env::set_current_dir(&project_dir).expect("cwd project");

    agent::install("claude-code", false, false).expect("install user");
    agent::install("claude-code", true, false).expect("install project");
    let token_file = env.token_file("claude-code");
    assert!(token_file.is_file());

    // Remover a instalação de usuário não apaga o token compartilhado do projeto.
    agent::uninstall("claude-code", false).expect("uninstall user");
    assert!(
        token_file.is_file(),
        "token compartilhado deveria permanecer com a instalação de projeto"
    );

    // Remover o projeto (última instalação) apaga o token.
    agent::uninstall("claude-code", true).expect("uninstall project");
    assert!(
        !token_file.exists(),
        "token deveria ser removido ao remover o projeto"
    );
}

#[test]
fn project_scope_status_and_doctor_do_not_report_false_user_warnings() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();
    // Socket presente para que o doctor fique saudável (ok:true) sem daemon.
    let socket = podstack_core::Paths::from_env().agent_socket;
    fs::create_dir_all(socket.parent().unwrap()).unwrap();
    fs::write(&socket, b"").unwrap();

    let project = env.dir.path().join("projeto-scope");
    fs::create_dir_all(&project).unwrap();
    std::env::set_current_dir(&project).unwrap();

    agent::install("claude-code", true, false).expect("install project");
    let cfg = project.join(".mcp.json");
    let skill = project.join(".claude/skills/podstack");
    assert!(cfg.is_file() && skill.join("SKILL.md").is_file());

    let report = agent::status_report();
    let claude = report["clients"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["client"] == "claude-code")
        .unwrap();
    assert_eq!(claude["installed"], true);
    assert_eq!(claude["scope"], "project");
    assert_eq!(claude["configDrift"], false);
    assert_eq!(claude["skillPresent"], true);
    assert_eq!(claude["configPath"], cfg.to_string_lossy().to_string());
    assert_eq!(claude["skillPath"], skill.to_string_lossy().to_string());
    assert_eq!(claude["scopes"]["project"]["installed"], true);
    assert_eq!(claude["scopes"]["project"]["configDrift"], false);
    assert_eq!(claude["scopes"]["user"]["installed"], false);

    let doctor = agent::doctor_report();
    assert_eq!(doctor["ok"], true, "doctor={doctor}");
    let checks = doctor["checks"].as_array().unwrap();
    assert!(checks.iter().any(|c| c["name"] == "config"
        && c["ok"] == true
        && c["detail"]
            .as_str()
            .unwrap()
            .contains(&cfg.to_string_lossy().to_string())));
    assert!(checks.iter().any(|c| c["name"] == "skill"
        && c["ok"] == true
        && c["detail"]
            .as_str()
            .unwrap()
            .contains(&skill.to_string_lossy().to_string())));
    // Nenhum warning falso para os caminhos de usuário.
    let home_cfg = env.home().join(".claude.json");
    assert!(
        !checks.iter().any(|c| c["ok"] == false
            && c["detail"]
                .as_str()
                .unwrap_or("")
                .contains(&home_cfg.to_string_lossy().to_string())),
        "doctor apontou config de usuário: {checks:?}"
    );

    // Drift no escopo projeto é detectado no config do projeto, não no de usuário.
    fs::write(&cfg, "{}\n").unwrap();
    let report = agent::status_report();
    let claude = report["clients"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["client"] == "claude-code")
        .unwrap();
    assert_eq!(claude["configDrift"], true);
    assert_eq!(claude["scopes"]["project"]["configDrift"], true);
    assert_eq!(claude["scopes"]["user"]["configDrift"], false);
    let doctor = agent::doctor_report();
    assert!(doctor["checks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["name"] == "config" && c["ok"] == false));

    // Usuário + projeto instalados saudáveis: doctor valida os dois escopos.
    agent::install("claude-code", true, false).expect("reinstall project");
    agent::install("claude-code", false, false).expect("install user");
    let doctor = agent::doctor_report();
    let checks = doctor["checks"].as_array().unwrap();
    let project_checks = checks
        .iter()
        .filter(|c| c["detail"].as_str().unwrap_or("").contains("[projeto]"))
        .count();
    assert!(project_checks >= 2, "checks projeto: {checks:?}");
    assert_eq!(doctor["ok"], true, "doctor={doctor}");

    std::env::set_current_dir(env.saved_cwd.clone()).unwrap();
}

#[test]
fn project_update_and_uninstall_require_matching_cwd_and_use_manifest_paths() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();
    let project = env.dir.path().join("proj-manifest");
    fs::create_dir_all(&project).unwrap();
    std::env::set_current_dir(&project).unwrap();
    agent::install("pi", true, false).expect("install project pi");
    let cfg = project.join(".pi/mcp.json");
    let skill = project.join(".pi/skills/podstack/SKILL.md");
    assert!(cfg.is_file() && skill.is_file());

    let elsewhere = env.dir.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    std::env::set_current_dir(&elsewhere).unwrap();

    // De outro cwd, update/uninstall não tocam o projeto errado nem criam
    // arquivos no cwd atual/HOME: recusam com erro claro e sem efeitos.
    fs::write(&cfg, "{}\n").unwrap();
    fs::write(&skill, "stale").unwrap();
    let manifest_before = fs::read_to_string(env.manifest()).unwrap();
    let err = agent::update("pi", true, false).expect_err("update fora do projeto");
    assert!(
        err.to_string().contains("pertence a"),
        "erro inesperado: {err}"
    );
    let err = agent::uninstall("pi", true).expect_err("uninstall fora do projeto");
    assert!(
        err.to_string().contains("pertence a"),
        "erro inesperado: {err}"
    );
    assert_eq!(fs::read_to_string(&cfg).unwrap(), "{}\n");
    assert_eq!(fs::read_to_string(&skill).unwrap(), "stale");
    assert_eq!(fs::read_to_string(env.manifest()).unwrap(), manifest_before);
    assert!(!elsewhere.join(".pi/mcp.json").exists());
    assert!(!elsewhere.join(".pi/skills/podstack").exists());
    assert!(!env.home().join(".pi/agent/mcp.json").exists());

    // Dentro do projeto correto, usa os caminhos do manifesto e repara o drift.
    std::env::set_current_dir(&project).unwrap();
    agent::update("pi", true, false).expect("update project no cwd");
    let parsed: Value = serde_json::from_str(&fs::read_to_string(&cfg).unwrap()).unwrap();
    assert_eq!(
        parsed["mcpServers"]["podstack"]["args"],
        serde_json::json!(["mcp", "serve", "--client", "pi"])
    );
    assert!(fs::read_to_string(&skill).unwrap().contains("# PodStack"));
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(env.manifest()).unwrap()).unwrap();
    let entry = manifest["installations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["client"] == "pi" && e["scope"] == "project")
        .expect("entrada project");
    assert_eq!(
        entry["projectPath"],
        serde_json::json!(project.to_string_lossy().to_string())
    );

    agent::uninstall("pi", true).expect("uninstall project no cwd");
    assert!(!cfg.exists());
    assert!(!project.join(".pi/skills/podstack").exists());
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(env.manifest()).unwrap()).unwrap();
    assert!(manifest["installations"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| !(e["client"] == "pi" && e["scope"] == "project")));
    std::env::set_current_dir(env.saved_cwd.clone()).unwrap();
}

#[test]
fn two_project_installs_only_update_and_remove_matching_project() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();
    let project_a = env.dir.path().join("proj-a");
    let project_b = env.dir.path().join("proj-b");
    let elsewhere = env.dir.path().join("elsewhere");
    for dir in [&project_a, &project_b, &elsewhere] {
        fs::create_dir_all(dir).unwrap();
    }

    std::env::set_current_dir(&project_a).unwrap();
    agent::install("claude-code", true, false).expect("install project A");
    std::env::set_current_dir(&project_b).unwrap();
    agent::install("claude-code", true, false).expect("install project B");

    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(env.manifest()).unwrap()).unwrap();
    let project_entries: Vec<&Value> = manifest["installations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["client"] == "claude-code" && e["scope"] == "project")
        .collect();
    assert_eq!(project_entries.len(), 2, "manifesto: {manifest}");
    assert!(project_entries.iter().any(|e| {
        e["projectPath"] == serde_json::json!(project_a.to_string_lossy().to_string())
    }));
    assert!(project_entries.iter().any(|e| {
        e["projectPath"] == serde_json::json!(project_b.to_string_lossy().to_string())
    }));

    let cfg_a = project_a.join(".mcp.json");
    let skill_a = project_a.join(".claude/skills/podstack/SKILL.md");
    let cfg_b = project_b.join(".mcp.json");
    let skill_b = project_b.join(".claude/skills/podstack/SKILL.md");
    fs::write(&cfg_a, "{}\n").unwrap();
    fs::write(&skill_a, "stale-a").unwrap();
    fs::write(&cfg_b, "{}\n").unwrap();
    fs::write(&skill_b, "stale-b").unwrap();
    let manifest_before = fs::read_to_string(env.manifest()).unwrap();

    // Fora de qualquer um dos projetos: recusa sem alterar nada.
    std::env::set_current_dir(&elsewhere).unwrap();
    assert!(agent::update("claude-code", true, false).is_err());
    assert!(agent::uninstall("claude-code", true).is_err());
    assert_eq!(fs::read_to_string(&cfg_a).unwrap(), "{}\n");
    assert_eq!(fs::read_to_string(&skill_a).unwrap(), "stale-a");
    assert_eq!(fs::read_to_string(&cfg_b).unwrap(), "{}\n");
    assert_eq!(fs::read_to_string(&skill_b).unwrap(), "stale-b");
    assert_eq!(fs::read_to_string(env.manifest()).unwrap(), manifest_before);
    assert!(!elsewhere.join(".mcp.json").exists());
    assert!(!elsewhere.join(".claude/skills/podstack").exists());

    // Update em A só repara A; B permanece intacto.
    std::env::set_current_dir(&project_a).unwrap();
    agent::update("claude-code", true, false).expect("update project A");
    let parsed_a: Value = serde_json::from_str(&fs::read_to_string(&cfg_a).unwrap()).unwrap();
    assert!(parsed_a["mcpServers"]["podstack"].is_object());
    assert!(fs::read_to_string(&skill_a).unwrap().contains("# PodStack"));
    assert_eq!(fs::read_to_string(&cfg_b).unwrap(), "{}\n");
    assert_eq!(fs::read_to_string(&skill_b).unwrap(), "stale-b");

    // Uninstall em A remove só A e preserva B (arquivos, manifesto e token).
    agent::uninstall("claude-code", true).expect("uninstall project A");
    assert!(!cfg_a.exists());
    assert!(!project_a.join(".claude/skills/podstack").exists());
    assert!(cfg_b.is_file());
    assert!(skill_b.is_file());
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(env.manifest()).unwrap()).unwrap();
    let project_entries: Vec<&Value> = manifest["installations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["client"] == "claude-code" && e["scope"] == "project")
        .collect();
    assert_eq!(project_entries.len(), 1, "manifesto: {manifest}");
    assert_eq!(
        project_entries[0]["projectPath"],
        serde_json::json!(project_b.to_string_lossy().to_string())
    );
    assert!(
        env.token_file("claude-code").is_file(),
        "token compartilhado sumiu enquanto B ainda está instalado"
    );

    // Uninstall em B remove B e, sendo a última instalação, o token.
    std::env::set_current_dir(&project_b).unwrap();
    agent::uninstall("claude-code", true).expect("uninstall project B");
    let parsed_b: Value =
        serde_json::from_str(&fs::read_to_string(&cfg_b).unwrap_or_else(|_| "{}".into())).unwrap();
    assert!(parsed_b
        .get("mcpServers")
        .and_then(|m| m.get("podstack"))
        .is_none());
    assert!(!project_b.join(".claude/skills/podstack").exists());
    assert!(!env.token_file("claude-code").exists());
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(env.manifest()).unwrap()).unwrap();
    assert!(manifest["installations"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| !(e["client"] == "claude-code" && e["scope"] == "project")));
    std::env::set_current_dir(env.saved_cwd.clone()).unwrap();
}

#[test]
fn project_scope_rejects_ambiguous_or_unsafe_manifest_paths() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = TestEnv::new();
    let project = env.dir.path().join("proj-amb");
    fs::create_dir_all(&project).unwrap();
    std::env::set_current_dir(&project).unwrap();
    agent::install("pi", true, false).expect("install project pi");

    let manifest_path = env.manifest();
    let original: Value =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();

    // Caminho do manifesto apontando para fora do projeto: recusa.
    let mut unsafe_manifest = original.clone();
    let entry = unsafe_manifest["installations"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e["client"] == "pi" && e["scope"] == "project")
        .expect("entrada project");
    entry["paths"]["config"] = serde_json::json!(env
        .dir
        .path()
        .join("fora/mcp.json")
        .to_string_lossy()
        .to_string());
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&unsafe_manifest).unwrap(),
    )
    .unwrap();
    let err = agent::update("pi", true, false).expect_err("paths fora do projeto");
    assert!(
        err.to_string().contains("não correspondem"),
        "erro inesperado: {err}"
    );
    let err = agent::uninstall("pi", true).expect_err("uninstall paths fora do projeto");
    assert!(
        err.to_string().contains("não correspondem"),
        "erro inesperado: {err}"
    );

    // Múltiplas entradas de projeto no mesmo cliente: erro claro.
    let mut duplicate_manifest = original.clone();
    let dup = duplicate_manifest["installations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["client"] == "pi" && e["scope"] == "project")
        .cloned()
        .unwrap();
    duplicate_manifest["installations"]
        .as_array_mut()
        .unwrap()
        .push(dup);
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&duplicate_manifest).unwrap(),
    )
    .unwrap();
    let err = agent::update("pi", true, false).expect_err("manifesto ambíguo");
    assert!(
        err.to_string().contains("múltiplas"),
        "erro inesperado: {err}"
    );
    let err = agent::uninstall("pi", true).expect_err("manifesto ambíguo");
    assert!(
        err.to_string().contains("múltiplas"),
        "erro inesperado: {err}"
    );
    std::env::set_current_dir(env.saved_cwd.clone()).unwrap();
}
