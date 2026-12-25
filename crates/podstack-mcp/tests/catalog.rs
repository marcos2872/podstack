// SPDX-License-Identifier: GPL-3.0-or-later
//! Testes de contrato do catálogo MCP: 69 tools, schemas, anotações, ordem
//! determinística, validação de argumentos e mapeamento tool → argv.

use podstack_cli::{run_async, BufferIo};
use podstack_core::capabilities::CAPABILITIES;
use podstack_core::policy::RiskClass;
use podstack_mcp::catalog;
use podstack_protocol::{read_line_frame, write_frame};
use serde_json::{json, Value};
use tokio::net::UnixListener;

struct EnvGuard {
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl EnvGuard {
    fn capture(keys: &[&'static str]) -> Self {
        Self {
            saved: keys
                .iter()
                .map(|key| (*key, std::env::var_os(key)))
                .collect(),
        }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in self.saved.drain(..) {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

fn sample_args(id: &str) -> (serde_json::Value, Vec<&'static str>) {
    match id {
        "system.status" => (json!({}), vec!["podstack", "system", "status", "--json"]),
        "system.doctor" => (
            json!({"deep":true}),
            vec!["podstack", "system", "doctor", "--deep", "--json"],
        ),
        "system.df" => (
            json!({"detailed":true}),
            vec!["podstack", "system", "df", "--detailed", "--json"],
        ),
        "system.events" => (
            json!({"types":["container","image"],"durationSeconds":5,"limit":10}),
            vec![
                "podstack",
                "system",
                "events",
                "--types",
                "container,image",
                "--for",
                "5",
                "--limit",
                "10",
                "--json",
            ],
        ),
        "operations.get" => (
            json!({"operationId":"op_1"}),
            vec!["podstack", "operations", "get", "op_1", "--json"],
        ),
        "operations.cancel" => (
            json!({"operationId":"op_1"}),
            vec!["podstack", "operations", "cancel", "op_1", "--json"],
        ),
        "settings.get" => (
            json!({"key":"engine.mode"}),
            vec!["podstack", "config", "get", "engine.mode", "--json"],
        ),
        "settings.set" => (
            json!({"key":"general.language","value":"en-US"}),
            vec![
                "podstack",
                "config",
                "set",
                "general.language",
                "en-US",
                "--json",
            ],
        ),
        "contexts.list" => (json!({}), vec!["podstack", "context", "ls", "--json"]),
        "contexts.select" => (
            json!({"name":"linux"}),
            vec!["podstack", "context", "use", "linux", "--json"],
        ),
        "containers.list" => (
            json!({"all":true,"state":"running","filter":"web","labels":{"env":"dev"},"limit":10,"offset":0}),
            vec![
                "podstack",
                "container",
                "ls",
                "--all",
                "--state",
                "running",
                "--filter",
                "web",
                "--label",
                "env=dev",
                "--limit",
                "10",
                "--offset",
                "0",
                "--json",
            ],
        ),
        "containers.inspect" => (
            json!({"id":"web"}),
            vec!["podstack", "container", "inspect", "web", "--json"],
        ),
        "containers.logs" => (
            json!({"id":"web","tail":50,"since":"10m","timestamps":true,"followSeconds":3}),
            vec![
                "podstack",
                "container",
                "logs",
                "web",
                "--tail",
                "50",
                "--since",
                "10m",
                "--timestamps",
                "--follow",
                "--for",
                "3",
                "--json",
            ],
        ),
        "containers.stats" => (
            json!({"id":"web"}),
            vec!["podstack", "container", "stats", "web", "--once", "--json"],
        ),
        "containers.create" => (
            json!({"image":"nginx:alpine","name":"web","command":["nginx","-g","daemon off;"],"env":{"B":"2","A":"1"},"ports":[{"hostPort":8080,"containerPort":80},{"hostPort":5353,"containerPort":53,"protocol":"udp"}],"mounts":[{"source":"/tmp","target":"/data","readOnly":true}],"restartPolicy":"unless-stopped","cpus":0.5,"memoryMb":128,"network":"bridge","labels":{"env":"dev"},"start":true}),
            vec![
                "podstack",
                "container",
                "create",
                "--image",
                "nginx:alpine",
                "--name",
                "web",
                "--env",
                "A=1",
                "--env",
                "B=2",
                "--port",
                "8080:80",
                "--port",
                "5353:53/udp",
                "--mount",
                "/tmp:/data:ro",
                "--restart",
                "unless-stopped",
                "--cpus",
                "0.5",
                "--memory",
                "128",
                "--network",
                "bridge",
                "--label",
                "env=dev",
                "--start",
                "--json",
                "--",
                "nginx",
                "-g",
                "daemon off;",
            ],
        ),
        "containers.lifecycle" => (
            json!({"targets":["a","b"],"action":"restart","timeoutSeconds":10}),
            vec![
                "podstack",
                "container",
                "restart",
                "a",
                "b",
                "--timeout",
                "10",
                "--json",
            ],
        ),
        "containers.kill" => (
            json!({"id":"web","signal":"SIGTERM"}),
            vec![
                "podstack",
                "container",
                "kill",
                "web",
                "--signal",
                "SIGTERM",
                "--json",
            ],
        ),
        "containers.remove" => (
            json!({"targets":["a","b"],"force":true,"volumes":true}),
            vec![
                "podstack",
                "container",
                "rm",
                "a",
                "b",
                "--force",
                "--volumes",
                "--json",
            ],
        ),
        "containers.rename" => (
            json!({"id":"web","name":"api"}),
            vec!["podstack", "container", "rename", "web", "api", "--json"],
        ),
        "containers.duplicate" => (
            json!({"id":"web","name":"api"}),
            vec![
                "podstack",
                "container",
                "duplicate",
                "web",
                "--name",
                "api",
                "--json",
            ],
        ),
        "containers.files" => (
            json!({"id":"web","action":"download","path":"/etc/hosts","localPath":"/tmp/hosts"}),
            vec![
                "podstack",
                "container",
                "files",
                "download",
                "web",
                "/etc/hosts",
                "-o",
                "/tmp/hosts",
                "--json",
            ],
        ),
        "containers.publish_lan" => (
            json!({"id":"web","expose":true}),
            vec![
                "podstack",
                "container",
                "expose-lan",
                "web",
                "--on",
                "--json",
            ],
        ),
        "images.list" => (
            json!({"all":true}),
            vec!["podstack", "image", "ls", "--all", "--json"],
        ),
        "images.inspect" => (
            json!({"id":"nginx"}),
            vec!["podstack", "image", "inspect", "nginx", "--json"],
        ),
        "images.pull" => (
            json!({"reference":"nginx:alpine","platform":"linux/amd64"}),
            vec![
                "podstack",
                "image",
                "pull",
                "nginx:alpine",
                "--platform",
                "linux/amd64",
                "--json",
            ],
        ),
        "images.tag" => (
            json!({"id":"abc","repo":"local/nginx","tag":"dev"}),
            vec![
                "podstack",
                "image",
                "tag",
                "abc",
                "local/nginx:dev",
                "--json",
            ],
        ),
        "images.remove" => (
            json!({"ids":["a","b"],"force":true}),
            vec!["podstack", "image", "rm", "a", "b", "--force", "--json"],
        ),
        "images.prune" => (
            json!({"all":true,"confirm":true}),
            vec!["podstack", "image", "prune", "--all", "--json"],
        ),
        "images.push" => (
            json!({"id":"abc","destination":"registry.local/app:1"}),
            vec![
                "podstack",
                "image",
                "push",
                "abc",
                "--destination",
                "registry.local/app:1",
                "--json",
            ],
        ),
        "volumes.list" => (json!({}), vec!["podstack", "volume", "ls", "--json"]),
        "volumes.create" => (
            json!({"name":"data","driver":"local","labels":{"a":"b"}}),
            vec![
                "podstack", "volume", "create", "data", "--driver", "local", "--label", "a=b",
                "--json",
            ],
        ),
        "volumes.remove" => (
            json!({"names":["a","b"],"force":true}),
            vec!["podstack", "volume", "rm", "a", "b", "--force", "--json"],
        ),
        "volumes.prune" => (
            json!({"confirm":true}),
            vec!["podstack", "volume", "prune", "--json"],
        ),
        "networks.list" => (json!({}), vec!["podstack", "network", "ls", "--json"]),
        "networks.create" => (
            json!({"name":"net","driver":"bridge","subnet":"10.0.0.0/24","gateway":"10.0.0.1","ipv6":true,"labels":{"a":"b"}}),
            vec![
                "podstack",
                "network",
                "create",
                "net",
                "--driver",
                "bridge",
                "--subnet",
                "10.0.0.0/24",
                "--gateway",
                "10.0.0.1",
                "--ipv6",
                "--label",
                "a=b",
                "--json",
            ],
        ),
        "networks.remove" => (
            json!({"names":["a"],"force":true}),
            vec!["podstack", "network", "rm", "a", "--force", "--json"],
        ),
        "networks.connect" => (
            json!({"network":"net","containerId":"web","aliases":["api","api2"]}),
            vec![
                "podstack", "network", "connect", "net", "web", "--alias", "api", "--alias",
                "api2", "--json",
            ],
        ),
        "networks.disconnect" => (
            json!({"network":"net","containerId":"web"}),
            vec!["podstack", "network", "disconnect", "net", "web", "--json"],
        ),
        "machines.list" => (json!({}), vec!["podstack", "machine", "ls", "--json"]),
        "machines.inspect" => (
            json!({"id":"dev"}),
            vec!["podstack", "machine", "info", "dev", "--json"],
        ),
        "machines.create" => (
            json!({"name":"dev","distro":"ubuntu","version":"24.04","arch":"x86_64","cpus":2,"memoryBytes":4294967296u64,"diskBytes":21474836480u64,"user":"marcos","userDataPath":"/tmp/user.yaml","isolated":true,"forwardSshAgent":true,"mounts":[{"source":"/tmp","target":"/src"}]}),
            vec![
                "podstack",
                "machine",
                "create",
                "ubuntu",
                "dev",
                "--version",
                "24.04",
                "--arch",
                "x86_64",
                "--cpus",
                "2",
                "--memory",
                "4294967296",
                "--disk",
                "21474836480",
                "--user",
                "marcos",
                "--user-data",
                "/tmp/user.yaml",
                "--isolated",
                "--forward-ssh-agent",
                "--mount",
                "/tmp:/src",
                "--json",
            ],
        ),
        "machines.lifecycle" => (
            json!({"id":"dev","action":"stop","force":true}),
            vec!["podstack", "machine", "stop", "dev", "--force", "--json"],
        ),
        "machines.delete" => (
            json!({"id":"dev","force":true}),
            vec!["podstack", "machine", "delete", "dev", "--force", "--json"],
        ),
        "machines.update" => (
            json!({"id":"dev","cpus":4,"memoryBytes":8589934592u64,"diskBytes":10737418240u64,"forwardSshAgent":false}),
            vec![
                "podstack",
                "machine",
                "update",
                "dev",
                "--cpus",
                "4",
                "--memory",
                "8589934592",
                "--disk",
                "10737418240",
                "--no-forward-agent",
                "--json",
            ],
        ),
        "machines.exec" => (
            json!({"id":"dev","command":["uname","-a"],"user":"root","workDir":"/tmp","timeoutSeconds":30,"stdin":"hi"}),
            vec![
                "podstack",
                "machine",
                "exec",
                "dev",
                "--user",
                "root",
                "--workdir",
                "/tmp",
                "--timeout",
                "30",
                "--stdin-text",
                "hi",
                "--json",
                "--",
                "uname",
                "-a",
            ],
        ),
        "machines.files" => (
            json!({"id":"dev","action":"list","path":"/var/log"}),
            vec![
                "podstack", "machine", "files", "ls", "dev", "--path", "/var/log", "--json",
            ],
        ),
        "machines.logs" => (
            json!({"id":"dev","tail":100,"followSeconds":2}),
            vec![
                "podstack",
                "machine",
                "console",
                "dev",
                "--tail-bytes",
                "102400",
                "--follow",
                "--for",
                "2",
                "--json",
            ],
        ),
        "machines.stats" => (
            json!({"id":"dev"}),
            vec!["podstack", "machine", "stats", "dev", "--once", "--json"],
        ),
        "machines.ports.list" => (
            json!({"id":"dev"}),
            vec!["podstack", "machine", "port", "ls", "dev", "--json"],
        ),
        "machines.snapshots.list" => (
            json!({"id":"dev"}),
            vec!["podstack", "machine", "snapshot", "ls", "dev", "--json"],
        ),
        "machines.ports.set" => (
            json!({"id":"dev","ports":[{"hostPort":8080,"guestPort":80},{"hostPort":5353,"guestPort":53,"protocol":"udp","label":"dns","lan":true}]}),
            vec![
                "podstack",
                "machine",
                "port",
                "set",
                "dev",
                "--port",
                "8080:80",
                "--port",
                "5353:53/udp@lan",
                "--label",
                "",
                "--label",
                "dns",
                "--json",
            ],
        ),
        "machines.snapshots.create" => (
            json!({"id":"dev","name":"before"}),
            vec![
                "podstack", "machine", "snapshot", "create", "dev", "before", "--json",
            ],
        ),
        "machines.snapshots.restore" => (
            json!({"id":"dev","name":"before"}),
            vec![
                "podstack", "machine", "snapshot", "restore", "dev", "before", "--json",
            ],
        ),
        "machines.snapshots.remove" => (
            json!({"id":"dev","name":"before"}),
            vec![
                "podstack", "machine", "snapshot", "rm", "dev", "before", "--json",
            ],
        ),
        "machines.rename" => (
            json!({"id":"dev","name":"prod"}),
            vec!["podstack", "machine", "rename", "dev", "prod", "--json"],
        ),
        "machines.clone" => (
            json!({"id":"dev","name":"copy"}),
            vec!["podstack", "machine", "clone", "dev", "copy", "--json"],
        ),
        "machines.default" => (
            json!({"name":"dev"}),
            vec!["podstack", "machine", "default", "dev", "--json"],
        ),
        "machines.export" => (
            json!({"id":"dev","path":"/tmp/dev.tar.zst","force":true}),
            vec![
                "podstack",
                "machine",
                "export",
                "dev",
                "/tmp/dev.tar.zst",
                "--force",
                "--json",
            ],
        ),
        "machines.import" => (
            json!({"path":"/tmp/dev.tar.zst","name":"dev","force":true}),
            vec![
                "podstack",
                "machine",
                "import",
                "/tmp/dev.tar.zst",
                "--name",
                "dev",
                "--force",
                "--json",
            ],
        ),
        "compose.list" => (json!({}), vec!["podstack", "compose", "ls", "--json"]),
        "compose.up" => (
            json!({"projectDir":"/tmp/app","services":["web","db"],"detach":true}),
            vec![
                "podstack",
                "compose",
                "up",
                "/tmp/app",
                "--service",
                "web",
                "--service",
                "db",
                "--detach",
                "--json",
            ],
        ),
        "compose.lifecycle" => (
            json!({"project":"app","action":"restart"}),
            vec!["podstack", "compose", "restart", "app", "--json"],
        ),
        "compose.down" => (
            json!({"project":"app","volumes":true}),
            vec!["podstack", "compose", "down", "app", "--volumes", "--json"],
        ),
        "compose.logs" => (
            json!({"project":"app","service":"web","tail":20,"followSeconds":2}),
            vec![
                "podstack",
                "compose",
                "logs",
                "app",
                "--service",
                "web",
                "--tail",
                "20",
                "--follow",
                "--for",
                "2",
                "--json",
            ],
        ),
        "pods.list" => (json!({}), vec!["podstack", "pod", "ls", "--json"]),
        "pods.create" => (
            json!({"name":"mypod","labels":{"a":"b"}}),
            vec![
                "podstack", "pod", "create", "mypod", "--label", "a=b", "--json",
            ],
        ),
        "pods.lifecycle" => (
            json!({"id":"mypod","action":"stop"}),
            vec!["podstack", "pod", "stop", "mypod", "--json"],
        ),
        "pods.remove" => (
            json!({"id":"mypod","force":true}),
            vec!["podstack", "pod", "rm", "mypod", "--force", "--json"],
        ),
        "images.build" => (
            json!({"contextDir":"/tmp/app","dockerfile":"Dockerfile.dev","tag":"local/app:dev","buildArgs":{"A":"1","B":"2"},"platform":"linux/amd64"}),
            vec![
                "podstack",
                "build",
                "create",
                "/tmp/app",
                "-t",
                "local/app:dev",
                "-f",
                "Dockerfile.dev",
                "--build-arg",
                "A=1",
                "--build-arg",
                "B=2",
                "--platform",
                "linux/amd64",
                "--json",
            ],
        ),
        other => panic!("sem amostra de args/argv para {other}"),
    }
}

#[test]
fn catalog_has_exactly_69_unique_ordered_tools_with_valid_schemas() {
    assert_eq!(CAPABILITIES.len(), 69);
    assert_eq!(
        CAPABILITIES.iter().filter(|cap| !cap.conditional).count(),
        59
    );
    assert_eq!(
        CAPABILITIES.iter().filter(|cap| cap.conditional).count(),
        10
    );

    let tools = catalog::tools();
    assert_eq!(tools.len(), 69);
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    let expected: Vec<&str> = CAPABILITIES.iter().map(|cap| cap.tool).collect();
    assert_eq!(names, expected);
    let mut sorted = names.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), 69);
    assert_eq!(tools, catalog::tools());

    for (tool, cap) in tools.iter().zip(CAPABILITIES.iter()) {
        let name = tool["name"].as_str().unwrap();
        assert!(name.len() <= 64);
        assert!(name.starts_with("podstack_"));
        assert!(name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'));
        assert_eq!(cap.tool, name);
        assert!(!tool["description"].as_str().unwrap().is_empty());
        let schema = &tool["inputSchema"];
        assert_eq!(schema["type"], json!("object"));
        assert_eq!(schema["additionalProperties"], json!(false));
        assert!(schema["$schema"]
            .as_str()
            .unwrap()
            .contains("json-schema.org/draft/2020-12"));
        if let Some(required) = schema.get("required") {
            for key in required.as_array().unwrap() {
                assert!(schema["properties"].get(key.as_str().unwrap()).is_some());
            }
        }
        let annotations = &tool["annotations"];
        for key in [
            "readOnlyHint",
            "destructiveHint",
            "idempotentHint",
            "openWorldHint",
        ] {
            assert!(annotations
                .get(key)
                .map(|v| v.is_boolean())
                .unwrap_or(false));
        }
        if cap.risk == RiskClass::Read {
            assert_eq!(annotations["readOnlyHint"], json!(true));
            assert_eq!(annotations["destructiveHint"], json!(false));
        } else {
            assert_eq!(annotations["readOnlyHint"], json!(false));
        }
        if cap.risk >= RiskClass::Destructive {
            assert_eq!(annotations["destructiveHint"], json!(true));
        }
        assert_eq!(tool["_meta"]["podstack/risk"], json!(cap.risk as u8));
        assert_eq!(tool["_meta"]["podstack/capability"], json!(cap.id));
        assert_eq!(
            tool["_meta"]["podstack/level"],
            json!(cap.level.to_string())
        );
    }
    assert!(!catalog::manifest_json()["capabilitiesDigest"]
        .as_str()
        .unwrap()
        .is_empty());
}

#[test]
fn every_tool_maps_to_deterministic_argv_and_valid_sample() {
    let mut covered = 0;
    for cap in CAPABILITIES {
        let (args, expected) = sample_args(cap.id);
        let validation = catalog::validate_arguments(cap.tool, &args);
        assert!(
            validation.is_ok(),
            "amostra inválida para {}: {:?}",
            cap.tool,
            validation
        );
        let argv_full = catalog::build_argv(cap.tool, &args).expect("argv");
        let mut argv = argv_full.clone();
        if cap.risk >= RiskClass::Destructive {
            let pos = argv
                .iter()
                .position(|arg| arg == "--yes")
                .unwrap_or_else(|| panic!("risco alto/destrutivo sem --yes: {}", cap.tool));
            argv.remove(pos);
        }
        assert_eq!(argv, expected, "argv divergente para {}", cap.tool);
        assert_eq!(argv[0], "podstack");
        assert!(argv.iter().any(|arg| arg == "--json"));
        assert_eq!(catalog::build_argv(cap.tool, &args).unwrap(), argv_full);
        assert_eq!(catalog::build_argv(cap.id, &args).unwrap(), argv_full);
        covered += 1;
    }
    assert_eq!(covered, 69);
}

#[test]
fn containers_create_start_false_emits_no_start() {
    let argv = catalog::build_argv(
        "podstack_containers_create",
        &json!({"image": "nginx:alpine", "start": false}),
    )
    .expect("argv start false");
    assert!(argv.iter().any(|arg| arg == "--no-start"), "{argv:?}");
    assert!(!argv.iter().any(|arg| arg == "--start"), "{argv:?}");
    assert_eq!(
        argv,
        vec![
            "podstack",
            "container",
            "create",
            "--image",
            "nginx:alpine",
            "--no-start",
            "--json",
        ]
    );

    // Sem o campo, o default do CLI/daemon (iniciar) não exige flag.
    let default_argv = catalog::build_argv(
        "podstack_containers_create",
        &json!({"image": "nginx:alpine"}),
    )
    .expect("argv default");
    assert!(!default_argv.iter().any(|arg| arg == "--start"));
    assert!(!default_argv.iter().any(|arg| arg == "--no-start"));
}

#[test]
fn validator_rejects_extra_fields_wrong_types_ranges_enums_and_missing() {
    let err =
        catalog::validate_arguments("podstack_containers_list", &json!({"extra": 1})).unwrap_err();
    assert_eq!(err.path, "extra");
    let err = catalog::validate_arguments("podstack_containers_remove", &json!({"targets": "api"}))
        .unwrap_err();
    assert_eq!(err.path, "targets");
    let err = catalog::validate_arguments("podstack_machines_create", &json!({"name": "dev"}))
        .unwrap_err();
    assert_eq!(err.path, "distro");
    assert!(err.message.contains("obrigatório"));
    let err = catalog::validate_arguments(
        "podstack_containers_lifecycle",
        &json!({"targets": ["web"], "action": "explode"}),
    )
    .unwrap_err();
    assert_eq!(err.path, "action");
    let err = catalog::validate_arguments(
        "podstack_containers_create",
        &json!({"image": "nginx", "ports": [{"hostPort": 90000, "containerPort": 80}]}),
    )
    .unwrap_err();
    assert_eq!(err.path, "ports[0].hostPort");
    let err = catalog::validate_arguments(
        "podstack_containers_create",
        &json!({"image": "nginx", "ports": [{"hostPort": 8080, "containerPort": 80, "extra": 1}]}),
    )
    .unwrap_err();
    assert_eq!(err.path, "ports[0].extra");
    assert!(catalog::validate_arguments("podstack_images_prune", &json!({})).is_err());
    assert!(
        catalog::validate_arguments("podstack_images_prune", &json!({"confirm": false})).is_err()
    );
    assert!(
        catalog::validate_arguments("podstack_images_prune", &json!({"confirm": true})).is_ok()
    );
    assert!(
        catalog::validate_arguments("podstack_containers_remove", &json!({"targets": []})).is_err()
    );
    let too_many: Vec<String> = (0..21).map(|i| format!("c{i}")).collect();
    assert!(catalog::validate_arguments(
        "podstack_containers_remove",
        &json!({"targets": too_many})
    )
    .is_err());
    assert!(catalog::validate_arguments("podstack_compose_up", &json!({})).is_err());
    assert!(
        catalog::validate_arguments("podstack_compose_up", &json!({"projectDir": "/tmp/app"}))
            .is_ok()
    );
    assert!(catalog::validate_arguments(
        "podstack_compose_up",
        &json!({"file": "/tmp/app/compose.yml"})
    )
    .is_ok());
    assert!(catalog::validate_arguments(
        "podstack_containers_create",
        &json!({"image": "nginx", "name": "-invalido"})
    )
    .is_err());
    assert!(catalog::validate_arguments(
        "podstack_containers_logs",
        &json!({"id": "web", "followSeconds": 11})
    )
    .is_err());
    assert!(catalog::validate_arguments("podstack_status", &json!({"x": 1})).is_err());
    assert!(catalog::validate_arguments("podstack_status", &json!({})).is_ok());
    assert!(catalog::validate_arguments("podstack_nao_existe", &json!({})).is_err());
}

#[test]
fn build_argv_errors_on_missing_required_and_prune_confirm() {
    assert!(catalog::build_argv("podstack_containers_remove", &json!({})).is_err());
    assert!(catalog::build_argv("podstack_images_prune", &json!({"confirm": false})).is_err());
    assert!(catalog::build_argv("podstack_machines_exec", &json!({"id": "dev"})).is_err());
    assert!(catalog::build_argv(
        "podstack_containers_files",
        &json!({"id": "web", "action": "upload", "path": "/x"})
    )
    .is_err());
    assert!(catalog::build_argv("podstack_nao_existe", &json!({})).is_err());
    assert_eq!(
        catalog::build_argv("podstack_volumes_prune", &json!({"confirm": true})).unwrap(),
        vec!["podstack", "volume", "prune", "--yes", "--json"]
    );
}

#[test]
fn mcp_argv_matches_cli_forms_for_previously_broken_tools() {
    let file = catalog::build_argv(
        "podstack_compose_up",
        &json!({"file": "/tmp/app/compose.yaml", "services": ["web", "db"], "detach": false}),
    )
    .unwrap();
    assert_eq!(
        file,
        vec![
            "podstack",
            "compose",
            "up",
            "--file",
            "/tmp/app/compose.yaml",
            "--service",
            "web",
            "--service",
            "db",
            "--no-detach",
            "--yes",
            "--json"
        ]
    );
    let logs = catalog::build_argv(
        "podstack_machines_logs",
        &json!({"id": "dev", "tail": 100, "followSeconds": 2}),
    )
    .unwrap();
    assert_eq!(
        logs,
        vec![
            "podstack",
            "machine",
            "console",
            "dev",
            "--tail-bytes",
            "102400",
            "--follow",
            "--for",
            "2",
            "--json"
        ]
    );
    assert_eq!(
        catalog::build_argv(
            "podstack_machines_exec",
            &json!({"id": "dev", "command": ["cat"], "stdin": "olá"})
        )
        .unwrap(),
        vec![
            "podstack",
            "machine",
            "exec",
            "dev",
            "--stdin-text",
            "olá",
            "--yes",
            "--json",
            "--",
            "cat"
        ]
    );
}

#[tokio::test]
async fn every_tool_argv_reaches_real_cli_parser() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _context_env = EnvGuard::capture(&["PODSTACK_CONTEXT_FILE"]);
    let context_file = dir.path().join("contexts.json");
    std::env::set_var("PODSTACK_CONTEXT_FILE", &context_file);
    let socket = dir.path().join("control.sock");
    let compose_file = dir.path().join("compose.yaml");
    std::fs::write(&compose_file, "services: {}\n").expect("compose file");
    let listener = UnixListener::bind(&socket).expect("bind");
    let working_dir = dir.path().to_string_lossy().into_owned();
    let requests: std::sync::Arc<std::sync::Mutex<Vec<(String, Value)>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let requests_server = std::sync::Arc::clone(&requests);
    let server = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let working_dir = working_dir.clone();
            let requests_server = std::sync::Arc::clone(&requests_server);
            tokio::spawn(async move {
                let (read_half, mut write_half) = stream.into_split();
                let mut reader = tokio::io::BufReader::new(read_half);
                while let Ok(Some(line)) = read_line_frame(&mut reader).await {
                    let request: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                    let id = request.get("id").cloned().unwrap_or(Value::Null);
                    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
                    let params = request.get("params").cloned().unwrap_or(Value::Null);
                    requests_server
                        .lock()
                        .unwrap()
                        .push((method.to_string(), params));
                    let result = if method == "compose.projects.list" {
                        json!({
                            "items": [{
                                "name": "app",
                                "workingDir": working_dir,
                                "configFiles": [],
                                "services": [],
                                "status": "stopped"
                            }],
                            "total": 1
                        })
                    } else {
                        json!({"items": [], "total": 0, "ok": true, "id": "dev", "path": "/tmp"})
                    };
                    let response = json!({"jsonrpc": "2.0", "id": id, "result": result});
                    if write_frame(&mut write_half, &response).await.is_err() {
                        break;
                    }
                }
            });
        }
    });

    let mut failures = Vec::new();
    for cap in CAPABILITIES {
        let (args, _) = sample_args(cap.id);
        let argv = catalog::build_argv(cap.id, &args).expect("argv");
        let mut argv = argv;
        argv.insert(1, "--socket".into());
        argv.insert(2, socket.to_string_lossy().into_owned());
        requests.lock().unwrap().clear();
        let mut io = BufferIo::new();
        let _code = run_async(argv.clone(), &mut io).await;
        let output = format!("{}{}", io.stdout, io.stderr);
        let recorded = requests.lock().unwrap().clone();
        if cap.risk == RiskClass::Destructive {
            assert!(
                !recorded.is_empty(),
                "{} destrutiva não chegou ao RPC (confirm local?): {output}",
                cap.tool
            );
        }
        for needle in [
            "flag desconhecida",
            "exige um valor",
            "não aceita valor",
            "valor inválido para",
            "comando desconhecido",
            "PODSTACK_CONFIRMATION_REQUIRED",
        ] {
            if output.contains(needle) {
                failures.push(format!("{} => {argv:?}\n{output}", cap.tool));
                break;
            }
        }
        // Valida o RPC real (método + parâmetros), não apenas o parser.
        match cap.id {
            "containers.list" => {
                let (_, params) = recorded
                    .iter()
                    .find(|(method, _)| method == "containers.list")
                    .unwrap_or_else(|| panic!("containers.list não chamou RPC: {output}"));
                assert_eq!(params["all"], json!(true));
                assert_eq!(params["state"], json!("running"));
                assert_eq!(params["filter"], json!("web"));
                assert_eq!(params["labels"], json!({"env": "dev"}));
                assert_eq!(params["limit"], json!(10));
                assert_eq!(params["offset"], json!(0));
            }
            "machines.logs" => {
                let (_, params) = recorded
                    .iter()
                    .find(|(method, _)| method == "machines.console")
                    .unwrap_or_else(|| {
                        panic!("machines.logs não chamou machines.console: {output}")
                    });
                assert_eq!(params["id"], json!("dev"));
                assert_eq!(params["tailBytes"], json!(102400));
                assert_eq!(params["followSeconds"], json!(2));
            }
            "machines.ports.set" => {
                let (_, params) = recorded
                    .iter()
                    .find(|(method, _)| method == "machines.ports.set")
                    .unwrap_or_else(|| panic!("machines.ports.set não chamou RPC: {output}"));
                assert_eq!(params["id"], json!("dev"));
                let ports = params["ports"].as_array().expect("ports array");
                assert_eq!(ports.len(), 2);
                assert_eq!(ports[0]["hostPort"], json!(8080));
                assert_eq!(ports[0]["guestPort"], json!(80));
                assert_eq!(ports[0]["protocol"], json!("tcp"));
                assert_eq!(ports[0]["exposeLan"], json!(false));
                assert!(ports[0].get("label").is_none());
                assert_eq!(ports[1]["hostPort"], json!(5353));
                assert_eq!(ports[1]["guestPort"], json!(53));
                assert_eq!(ports[1]["protocol"], json!("udp"));
                assert_eq!(ports[1]["exposeLan"], json!(true));
                assert_eq!(ports[1]["label"], json!("dns"));
            }
            "compose.up" => {
                let (_, params) = recorded
                    .iter()
                    .find(|(method, _)| method == "compose.up")
                    .unwrap_or_else(|| panic!("compose.up não chamou RPC: {output}"));
                assert_eq!(params["projectPath"], json!("/tmp/app"));
                assert_eq!(params["services"], json!(["web", "db"]));
                assert_eq!(params["detach"], json!(true));
            }
            _ => {}
        }
    }

    // `contexts.select` deve gravar só no arquivo temporário isolado.
    let contexts: Value = serde_json::from_str(
        &std::fs::read_to_string(&context_file).expect("contexts.json temporário"),
    )
    .expect("contexts.json válido");
    assert_eq!(contexts["current"], json!("linux"));
    assert_eq!(
        contexts["contexts"]["linux"]["socket"],
        json!(socket.to_string_lossy())
    );

    // compose.up com --file: projectPath derivado do arquivo e file preservado.
    let argv = catalog::build_argv(
        "podstack_compose_up",
        &json!({
            "file": compose_file.to_string_lossy(),
            "services": ["web", "db"],
            "detach": false
        }),
    )
    .expect("argv compose.up file");
    let mut argv = argv;
    argv.insert(1, "--socket".into());
    argv.insert(2, socket.to_string_lossy().into_owned());
    requests.lock().unwrap().clear();
    let mut io = BufferIo::new();
    let _code = run_async(argv, &mut io).await;
    let recorded = requests.lock().unwrap().clone();
    let (_, params) = recorded
        .iter()
        .find(|(method, _)| method == "compose.up")
        .unwrap_or_else(|| panic!("compose.up --file não chamou RPC: {}", io.stderr));
    assert_eq!(
        params["file"],
        json!(compose_file.to_string_lossy().into_owned())
    );
    assert_eq!(
        params["projectPath"],
        json!(dir.path().to_string_lossy().into_owned())
    );
    assert_eq!(params["services"], json!(["web", "db"]));
    assert_eq!(params["detach"], json!(false));

    server.abort();
    assert!(
        failures.is_empty(),
        "mismatches:\n{}",
        failures.join("\n---\n")
    );
}

#[test]
fn compose_up_keeps_file_override_with_project_dir() {
    let argv = catalog::build_argv(
        "podstack_compose_up",
        &json!({
            "projectDir": "/tmp/app",
            "file": "compose.override.yaml",
            "services": ["web"],
            "detach": true
        }),
    )
    .expect("argv compose.up projectDir+file");
    assert_eq!(
        argv,
        vec![
            "podstack",
            "compose",
            "up",
            "/tmp/app",
            "--file",
            "compose.override.yaml",
            "--service",
            "web",
            "--detach",
            "--yes",
            "--json"
        ]
    );
}

#[test]
fn unknown_schema_pattern_is_rejected_conservatively() {
    // `containers.rs`/`containers.rename` usam padrão reconhecido; um nome com
    // caracteres fora do padrão precisa falhar.
    assert!(catalog::validate_arguments(
        "podstack_containers_rename",
        &json!({"id": "web", "name": "nome inválido!"})
    )
    .is_err());
    assert!(catalog::validate_arguments(
        "podstack_containers_rename",
        &json!({"id": "web", "name": "nome-valido_1"})
    )
    .is_ok());
}
