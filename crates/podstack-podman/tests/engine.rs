// SPDX-License-Identifier: GPL-3.0-or-later
mod common;

use common::{MockResponse, MockServer};
use podstack_podman::{EngineService, METHODS};
use podstack_protocol::{CallContext, RpcError, RpcService};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
}

async fn call(service: &EngineService, method: &str, params: Value) -> Result<Value, RpcError> {
    let ctx = CallContext::default();
    service
        .handle(method, params, &ctx)
        .await
        .expect("método do domínio")
}

async fn call_ok(service: &EngineService, method: &str, params: Value) -> Value {
    match call(service, method, params).await {
        Ok(value) => value,
        Err(err) => panic!("{method} falhou: {err} | {:?}", err.data),
    }
}

fn frame(stream: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![stream, 0, 0, 0];
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn make_tar(entries: &[(&str, Option<&[u8]>)]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (name, data) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_mtime(0);
        header.set_cksum();
        match data {
            Some(bytes) => {
                header.set_entry_type(tar::EntryType::Regular);
                header.set_size(bytes.len() as u64);
                header.set_mode(0o644);
                header.set_cksum();
                builder
                    .append_data(&mut header, name, std::io::Cursor::new(bytes.to_vec()))
                    .expect("append file");
            }
            None => {
                header.set_entry_type(tar::EntryType::Directory);
                header.set_size(0);
                header.set_mode(0o755);
                header.set_cksum();
                builder
                    .append_data(&mut header, name, std::io::empty())
                    .expect("append dir");
            }
        }
    }
    builder.into_inner().expect("tar")
}

#[test]
fn owns_methods_and_dispatches_only_engine_domain() {
    assert!(METHODS.contains(&"containers.list"));
    assert!(METHODS.contains(&"containers.exposeLan"));
    assert!(METHODS.contains(&"builds.start"));
    let service = EngineService::new("/tmp/nao-existe-podman.sock");
    assert_eq!(service.socket_path(), "/tmp/nao-existe-podman.sock");
    let runtime = rt();
    runtime.block_on(async {
        let ctx = CallContext::default();
        assert!(service
            .handle("machines.list", json!({}), &ctx)
            .await
            .is_none());
    });
}

#[test]
fn containers_list_inspect_lifecycle_top_changes() {
    let runtime = rt();
    runtime.block_on(async {
        let server = MockServer::start(|request| {
            let path = request.decoded_path();
            let method = request.method.as_str();
            if method == "GET" && path.ends_with("/containers/json") {
                return Some(MockResponse::json(
                    200,
                    json!([
                        {
                            "Id": "c111111111111",
                            "Names": ["/web"],
                            "Image": "nginx:latest",
                            "State": "running",
                            "Status": "Up 2 minutes (healthy)",
                            "Created": 1700000000,
                            "Ports": [
                                {"HostIp": "127.0.0.1", "HostPort": "8080", "ContainerPort": "80", "Protocol": "tcp"},
                                {"HostIp": "0.0.0.0", "HostPort": "443", "ContainerPort": "443", "Protocol": "tcp"}
                            ],
                            "Labels": {"com.docker.compose.project": "demo"}
                        },
                        {
                            "Id": "c222222222222",
                            "Names": ["/db"],
                            "Image": "postgres:16",
                            "State": "exited",
                            "Status": "Exited (0)",
                            "Created": "2026-01-01T00:00:00Z",
                            "Ports": [],
                            "Labels": {}
                        }
                    ]),
                ));
            }
            if method == "GET" && path.ends_with("/containers/c111111111111/json") {
                return Some(MockResponse::json(
                    200,
                    json!({"Id": "c111111111111", "Config": {"Image": "nginx:latest"}}),
                ));
            }
            if method == "GET" && path.ends_with("/containers/c111111111111/logs") {
                return Some(MockResponse::bytes(200, frame(1, b"linha\n")));
            }
            if method == "GET" && path.ends_with("/containers/c111111111111/top") {
                return Some(MockResponse::json(
                    200,
                    json!({"Titles": ["PID", "CMD"], "Processes": [["1", "nginx"]]}),
                ));
            }
            if method == "GET" && path.ends_with("/containers/c111111111111/changes") {
                return Some(MockResponse::json(
                    200,
                    json!([{"Path": "/etc/hosts", "Kind": 1}]),
                ));
            }
            if method == "GET" && path.ends_with("/containers/c111111111111/export") {
                return Some(MockResponse::bytes(200, b"container-tar".to_vec()));
            }
            if method == "POST" && path.ends_with("/containers/c111111111111/commit") {
                return Some(MockResponse::json(201, json!({"Id": "sha256:commitimg"})));
            }
            if method == "POST" && path.ends_with("/containers/c111111111111/rename") {
                return Some(MockResponse::empty(204));
            }
            if method == "POST"
                && (path.ends_with("/start")
                    || path.ends_with("/stop")
                    || path.ends_with("/restart")
                    || path.ends_with("/pause")
                    || path.ends_with("/unpause")
                    || path.ends_with("/kill")
                    || path.ends_with("/checkpoint")
                    || path.ends_with("/restore"))
            {
                return Some(MockResponse::empty(204));
            }
            if method == "DELETE" && path.ends_with("/containers/c111111111111") {
                return Some(MockResponse::empty(204));
            }
            None
        })
        .await;
        let service = EngineService::new(server.socket_path());

        let listed = call_ok(&service, "containers.list", json!({"all": true})).await;
        assert_eq!(listed["total"], 2);
        assert_eq!(listed["items"][0]["name"], "web");
        assert_eq!(listed["items"][0]["health"], "healthy");
        assert_eq!(
            listed["items"][0]["ports"],
            json!(["127.0.0.1:8080->80/tcp", "443->443/tcp"])
        );
        assert_eq!(listed["items"][0]["labels"]["com.docker.compose.project"], "demo");
        assert!(listed["items"][0]["created"].as_str().unwrap_or("").starts_with("2023-"));

        let stopped = call_ok(
            &service,
            "containers.list",
            json!({"all": true, "state": "stopped"}),
        )
        .await;
        assert_eq!(stopped["total"], 1);
        assert_eq!(stopped["items"][0]["id"], "c222222222222");

        let exited = call_ok(
            &service,
            "containers.list",
            json!({"all": true, "state": "exited"}),
        )
        .await;
        assert_eq!(exited["total"], 1);
        assert_eq!(exited["items"][0]["id"], "c222222222222");
        let running_only = call_ok(
            &service,
            "containers.list",
            json!({"all": true, "state": "running"}),
        )
        .await;
        assert_eq!(running_only["total"], 1);
        assert_eq!(running_only["items"][0]["id"], "c111111111111");

        let filtered = call_ok(
            &service,
            "containers.list",
            json!({"all": true, "filter": "NGINX"}),
        )
        .await;
        assert_eq!(filtered["total"], 1);
        assert_eq!(filtered["items"][0]["name"], "web");

        let page = call_ok(
            &service,
            "containers.list",
            json!({"all": true, "limit": 1, "offset": 1}),
        )
        .await;
        assert_eq!(page["total"], 2);
        assert_eq!(page["items"].as_array().unwrap().len(), 1);
        assert_eq!(page["items"][0]["name"], "db");

        let by_name = call_ok(&service, "containers.get", json!({"id": "web"})).await;
        assert_eq!(by_name["id"], "c111111111111");
        let missing = call(&service, "containers.get", json!({"id": "naoexiste"})).await;
        assert!(matches!(missing, Err(err) if err.error_code() == "PODSTACK_NOT_FOUND"));

        let inspected = call_ok(&service, "containers.inspect", json!({"id": "c111111111111"})).await;
        assert_eq!(inspected["id"], "c111111111111");
        assert_eq!(inspected["json"]["Config"]["Image"], "nginx:latest");

        for (method, params) in [
            ("containers.start", json!({"id": "c111111111111"})),
            ("containers.stop", json!({"id": "c111111111111", "timeoutSeconds": 5})),
            ("containers.restart", json!({"id": "c111111111111", "timeoutSeconds": 7})),
            ("containers.pause", json!({"id": "c111111111111"})),
            ("containers.unpause", json!({"id": "c111111111111"})),
            ("containers.kill", json!({"id": "c111111111111", "signal": "SIGTERM"})),
            ("containers.rename", json!({"id": "c111111111111", "name": "web2"})),
            ("containers.checkpoint", json!({"id": "c111111111111", "leaveRunning": true, "tcpEstablished": true})),
            ("containers.restore", json!({"id": "c111111111111", "tcpEstablished": true})),
            ("containers.remove", json!({"id": "c111111111111", "force": true, "volumes": true})),
        ] {
            let result = call_ok(&service, method, params).await;
            assert_eq!(result["ok"], true, "{method}");
        }
        let stop = server
            .recorded()
            .into_iter()
            .find(|r| r.method == "POST" && r.decoded_path().ends_with("/containers/c111111111111/stop"))
            .expect("stop request");
        assert_eq!(stop.query_param("t").as_deref(), Some("5"));
        let kill = server
            .recorded()
            .into_iter()
            .find(|r| r.method == "POST" && r.decoded_path().ends_with("/kill"))
            .expect("kill request");
        assert_eq!(kill.query_param("signal").as_deref(), Some("SIGTERM"));
        let rename = server
            .recorded()
            .into_iter()
            .find(|r| r.method == "POST" && r.decoded_path().ends_with("/rename"))
            .expect("rename request");
        assert_eq!(rename.query_param("name").as_deref(), Some("web2"));
        let remove = server
            .find("DELETE", "/containers/c111111111111")
            .expect("remove request");
        assert_eq!(remove.query_param("force").as_deref(), Some("true"));
        assert_eq!(remove.query_param("volumes").as_deref(), Some("true"));
        let checkpoint = server
            .recorded()
            .into_iter()
            .find(|r| r.method == "POST" && r.decoded_path().ends_with("/checkpoint"))
            .expect("checkpoint request");
        assert_eq!(checkpoint.query_param("leaveRunning").as_deref(), Some("true"));
        assert_eq!(checkpoint.query_param("tcpEstablished").as_deref(), Some("true"));

        let top = call_ok(&service, "containers.top", json!({"id": "c111111111111"})).await;
        assert_eq!(top["titles"], json!(["PID", "CMD"]));
        assert_eq!(top["processes"], json!([["1", "nginx"]]));

        let changes = call_ok(&service, "containers.changes", json!({"id": "c111111111111"})).await;
        assert_eq!(changes["changes"], json!([{"path": "/etc/hosts", "kind": 1}]));

        let export_dir = tempfile::tempdir().expect("export dir");
        let export_path = export_dir.path().join("container.tar");
        let exported = call_ok(
            &service,
            "containers.export",
            json!({"id": "c111111111111", "path": export_path.to_string_lossy()}),
        )
        .await;
        assert_eq!(exported["size"], 13);
        assert_eq!(std::fs::read(&export_path).unwrap(), b"container-tar");

        let committed = call_ok(
            &service,
            "containers.commit",
            json!({"id": "c111111111111", "repo": "local/web", "tag": "dev", "message": "snapshot"}),
        )
        .await;
        assert_eq!(committed["imageId"], "sha256:commitimg");
        let commit_request = server
            .find("POST", "/containers/c111111111111/commit")
            .expect("commit request");
        assert_eq!(commit_request.query_param("repo").as_deref(), Some("local/web"));
        assert_eq!(commit_request.query_param("tag").as_deref(), Some("dev"));
        assert_eq!(commit_request.query_param("comment").as_deref(), Some("snapshot"));

        let follow_logs = call_ok(
            &service,
            "containers.logs.subscribe",
            json!({"id": "c111111111111", "tail": 1, "follow": true, "followSeconds": 1}),
        )
        .await;
        assert_eq!(follow_logs["follow"], true);
    });
}

#[test]
fn container_create_payload_validation_and_lan_dry() {
    let runtime = rt();
    runtime.block_on(async {
        let mount_dir = tempfile::tempdir().expect("mount tempdir");
        let mount_path = mount_dir.path().to_string_lossy().into_owned();
        let server = MockServer::start(move |request| {
            let path = request.decoded_path();
            let method = request.method.as_str();
            if method == "GET" && path.ends_with("/images/nginx:alpine/json") {
                return Some(MockResponse::json(200, json!({"Id": "sha256:img"})));
            }
            if method == "GET" && path.ends_with("/containers/json") {
                return Some(MockResponse::json(200, json!([])));
            }
            if method == "POST" && path.ends_with("/containers/create") {
                return Some(MockResponse::json(201, json!({"Id": "newid", "Warnings": []})));
            }
            if method == "POST" && path.ends_with("/containers/newid/start") {
                return Some(MockResponse::empty(204));
            }
            None
        })
        .await;
        let service = EngineService::new(server.socket_path());

        let created = call_ok(
            &service,
            "containers.create",
            json!({
                "image": "nginx:alpine",
                "name": "web",
                "command": ["sh", "-c", "echo hi"],
                "env": {"A": "1"},
                "ports": [
                    {"hostPort": 8080, "containerPort": 80, "protocol": "tcp"},
                    {"hostIp": "192.168.1.10", "hostPort": 8443, "containerPort": 443, "protocol": "tcp"}
                ],
                "mounts": [{"source": mount_path, "target": "/data", "readOnly": true}],
                "workDir": "/app",
                "user": "1000",
                "restartPolicy": "on-failure",
                "restartTries": 3,
                "cpus": 1.5,
                "memoryMb": 256,
                "network": "custom-net",
                "labels": {"env": "test"},
                "remove": true,
                "init": true,
                "privileged": true,
                "readOnly": true,
                "start": true
            }),
        )
        .await;
        assert_eq!(created["id"], "newid");
        assert_eq!(created["started"], true);
        assert_eq!(created["exposeLan"], false);

        let create_request = server
            .find("POST", "/containers/create")
            .expect("create request");
        let body = create_request.json_body();
        assert_eq!(body["image"], "nginx:alpine");
        assert_eq!(body["name"], "web");
        assert_eq!(body["command"], json!(["sh", "-c", "echo hi"]));
        assert_eq!(body["env"], json!({"A": "1"}));
        assert_eq!(body["portmappings"][0]["host_ip"], "127.0.0.1");
        assert_eq!(body["portmappings"][0]["host_port"], 8080);
        assert_eq!(body["portmappings"][1]["host_ip"], "192.168.1.10");
        assert_eq!(body["mounts"][0]["type"], "bind");
        assert_eq!(body["mounts"][0]["destination"], "/data");
        assert_eq!(body["mounts"][0]["options"], json!(["rbind", "ro"]));
        assert_eq!(body["work_dir"], "/app");
        assert_eq!(body["user"], "1000");
        assert_eq!(body["restart_policy"], "on-failure");
        assert_eq!(body["restart_tries"], 3);
        assert_eq!(body["netns"]["nsmode"], "bridge");
        assert_eq!(body["networks"]["custom-net"], json!({}));
        assert_eq!(body["resource_limits"]["cpu"]["quota"], 150000);
        assert_eq!(body["resource_limits"]["cpu"]["period"], 100000);
        assert_eq!(body["resource_limits"]["memory"]["limit"], 256u64 * 1024 * 1024);
        assert_eq!(body["read_only_filesystem"], true);
        assert_eq!(body["remove"], true);
        assert_eq!(body["init"], true);
        assert_eq!(body["privileged"], true);
        assert_eq!(body["labels"], json!({"env": "test"}));
        assert!(server.find("POST", "/containers/newid/start").is_some());

        // exposeLan sem helper: força 0.0.0.0 e devolve instruções.
        let lan = call_ok(
            &service,
            "containers.create",
            json!({
                "image": "nginx:alpine",
                "name": "lan",
                "ports": [{"hostPort": 8081, "containerPort": 80}],
                "exposeLan": true,
                "start": false
            }),
        )
        .await;
        assert_eq!(lan["exposeLan"], true);
        assert_eq!(lan["started"], false);
        assert_eq!(
            server
                .recorded()
                .into_iter()
                .filter(|r| r.method == "POST"
                    && r.decoded_path().ends_with("/containers/newid/start"))
                .count(),
            1,
            "container com start:false não deve receber POST /start"
        );
        assert!(!lan["warnings"].as_array().unwrap().is_empty());
        let instructions = lan["firewallInstructions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(instructions.contains("firewall-cmd"));
        assert!(instructions.contains("8081/tcp"));
        let lan_request = server
            .recorded()
            .into_iter()
            .rfind(|r| r.method == "POST" && r.decoded_path().ends_with("/containers/create"))
            .expect("lan create");
        let lan_body = lan_request.json_body();
        assert_eq!(lan_body["portmappings"][0]["host_ip"], "0.0.0.0");
        assert!(lan_body.get("remove").is_none());

        // Imagem ausente -> PODSTACK_IMAGE_NOT_FOUND (code numérico NOT_FOUND + data.code).
        let missing_server = MockServer::start(|request| {
            if request.method == "GET" && request.decoded_path().ends_with("/images/ghost:1/json") {
                Some(MockResponse::new(404))
            } else {
                None
            }
        })
        .await;
        let missing_service = EngineService::new(missing_server.socket_path());
        let missing = call(
            &missing_service,
            "containers.create",
            json!({"image": "ghost:1"}),
        )
        .await
        .expect_err("imagem ausente");
        assert_eq!(missing.error_code(), "PODSTACK_NOT_FOUND");
        assert_eq!(missing.data.as_ref().unwrap()["code"], "PODSTACK_IMAGE_NOT_FOUND");
        assert_eq!(missing.data.as_ref().unwrap()["detail"], "ghost:1");

        // Conflito de nome com sugestão na remediação.
        let conflict_server = MockServer::start(|request| {
            let path = request.decoded_path();
            if request.method == "GET" && path.ends_with("/images/nginx:alpine/json") {
                return Some(MockResponse::json(200, json!({})));
            }
            if request.method == "GET" && path.ends_with("/containers/json") {
                return Some(MockResponse::json(
                    200,
                    json!([{"Id": "x", "Names": ["/web"], "Image": "nginx:alpine", "State": "running"}]),
                ));
            }
            None
        })
        .await;
        let conflict_service = EngineService::new(conflict_server.socket_path());
        let conflict = call(
            &conflict_service,
            "containers.create",
            json!({"image": "nginx:alpine", "name": "web"}),
        )
        .await
        .expect_err("conflito");
        assert_eq!(conflict.error_code(), "PODSTACK_CONFLICT");
        assert!(conflict.data.as_ref().unwrap()["remediation"]
            .as_str()
            .unwrap_or("")
            .contains("web-2"));
    });
}

#[test]
fn container_duplicate_and_expose_lan() {
    let runtime = rt();
    runtime.block_on(async {
        let server = MockServer::start(|request| {
            let path = request.decoded_path();
            let method = request.method.as_str();
            if method == "GET" && path.ends_with("/containers/src/json") {
                return Some(MockResponse::json(
                    200,
                    json!({
                        "Id": "src",
                        "Config": {
                            "Image": "nginx:alpine",
                            "Cmd": ["sh", "-c", "echo hi"],
                            "WorkingDir": "/app",
                            "User": "1000",
                            "Env": ["A=1", "B=2"],
                            "Labels": {"com.docker.compose.project": "demo"}
                        },
                        "HostConfig": {
                            "PortBindings": {
                                "80/tcp": [{"HostIp": "127.0.0.1", "HostPort": "8080"}]
                            }
                        },
                        "Mounts": [{"Source": "/tmp", "Destination": "/data", "RW": false}]
                    }),
                ));
            }
            if method == "GET" && path.ends_with("/containers/json") {
                return Some(MockResponse::json(200, json!([])));
            }
            if method == "POST" && path.ends_with("/containers/create") {
                return Some(MockResponse::json(201, json!({"Id": "copyid"})));
            }
            if method == "POST" && path.ends_with("/containers/copyid/start") {
                return Some(MockResponse::empty(204));
            }
            if method == "GET" && path.ends_with("/containers/lan123/json") {
                return Some(MockResponse::json(
                    200,
                    json!({
                        "HostConfig": {
                            "PortBindings": {
                                "80/tcp": [{"HostIp": "0.0.0.0", "HostPort": "8080"}]
                            }
                        }
                    }),
                ));
            }
            None
        })
        .await;
        let service = EngineService::new(server.socket_path());

        let duplicated = call_ok(
            &service,
            "containers.duplicate",
            json!({"id": "src", "name": "copy"}),
        )
        .await;
        assert_eq!(duplicated["id"], "copyid");
        assert_eq!(duplicated["source"], "src");
        assert_eq!(duplicated["started"], true);
        let create = server.find("POST", "/containers/create").expect("create");
        let body = create.json_body();
        assert_eq!(body["image"], "nginx:alpine");
        assert_eq!(body["name"], "copy");
        assert_eq!(body["command"], json!(["sh", "-c", "echo hi"]));
        assert_eq!(body["work_dir"], "/app");
        assert_eq!(body["user"], "1000");
        assert_eq!(body["env"], json!({"A": "1", "B": "2"}));
        assert_eq!(body["portmappings"][0]["host_ip"], "127.0.0.1");
        assert_eq!(body["portmappings"][0]["host_port"], 8080);
        assert_eq!(body["mounts"][0]["options"], json!(["rbind", "ro"]));

        let lan = call_ok(
            &service,
            "containers.exposeLan",
            json!({"id": "lan123", "expose": true}),
        )
        .await;
        assert_eq!(lan["expose"], true);
        assert_eq!(lan["applied"], false);
        assert_eq!(lan["ports"], json!(["8080/tcp"]));
        assert!(lan["warnings"].as_array().unwrap().len() == 1);
    });
}

#[test]
fn logs_demux_bounds_stats_and_unsubscribe() {
    let runtime = rt();
    runtime.block_on(async {
        let mut stream_body = frame(1, b"2026-01-01T00:00:00.000000000Z hello\nsecond\n");
        stream_body.extend(frame(2, b"2026-01-01T00:00:01.000000000Z oops\n"));
        let body = stream_body.clone();
        let server = MockServer::start(move |request| {
            let path = request.decoded_path();
            if request.method == "GET" && path.ends_with("/containers/c1/logs") {
                return Some(MockResponse::bytes(200, body.clone()));
            }
            if request.method == "GET" && path.ends_with("/containers/stats") {
                return Some(MockResponse::json(
                    200,
                    json!({"Stats": [{"ContainerID": "c1", "CPU": 1.5, "MemUsage": 1024}]}),
                ));
            }
            None
        })
        .await;
        let service = EngineService::new(server.socket_path());

        let logs = call_ok(
            &service,
            "containers.logs.subscribe",
            json!({"id": "c1", "tail": 10, "follow": false}),
        )
        .await;
        let lines = logs["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0]["stream"], "stdout");
        assert_eq!(lines[0]["ts"], "2026-01-01T00:00:00.000000000Z");
        assert_eq!(lines[0]["line"], "hello");
        assert_eq!(lines[1]["stream"], "stdout");
        assert_eq!(lines[1]["line"], "second");
        assert_eq!(lines[2]["stream"], "stderr");
        assert_eq!(lines[2]["line"], "oops");
        assert_eq!(logs["dropped"], 0);
        assert_eq!(logs["truncated"], false);
        let log_request = server
            .find("GET", "/containers/c1/logs")
            .expect("logs request");
        assert_eq!(log_request.query_param("tail").as_deref(), Some("10"));
        assert_eq!(log_request.query_param("follow").as_deref(), Some("false"));
        assert_eq!(
            log_request.query_param("timestamps").as_deref(),
            Some("true")
        );

        let bounded = call_ok(
            &service,
            "containers.logs.subscribe",
            json!({"id": "c1", "tail": 10, "follow": false, "maxLines": 2}),
        )
        .await;
        assert_eq!(bounded["lines"].as_array().unwrap().len(), 2);
        assert_eq!(bounded["dropped"], 1);
        assert_eq!(bounded["truncated"], true);

        let stats = call_ok(
            &service,
            "containers.stats.subscribe",
            json!({"id": "c1", "samples": 1}),
        )
        .await;
        assert_eq!(stats["samples"].as_array().unwrap().len(), 1);
        assert_eq!(stats["samples"][0]["Stats"][0]["CPU"], 1.5);
        let stats_request = server
            .find("GET", "/containers/stats")
            .expect("stats request");
        assert_eq!(
            stats_request.query_param("stream").as_deref(),
            Some("false")
        );
        assert_eq!(
            stats_request.query_param("containers").as_deref(),
            Some("c1")
        );

        let unsub = call_ok(
            &service,
            "containers.logs.unsubscribe",
            json!({"subscriptionId": logs["subscriptionId"]}),
        )
        .await;
        assert_eq!(unsub["cancelled"], false);
    });
}

#[test]
fn images_prune_dry_run_list_history_tags_pull_and_export_load() {
    let runtime = rt();
    runtime.block_on(async {
        let server = MockServer::start(|request| {
            let path = request.decoded_path();
            let method = request.method.as_str();
            if method == "GET" && path.ends_with("/images/json") {
                return Some(MockResponse::json(
                    200,
                    json!([
                        {"Id": "sha256:d1", "RepoTags": [], "Size": 100, "UniqueSize": 80, "Containers": 0},
                        {"Id": "sha256:u1", "RepoTags": [], "Size": 200, "UniqueSize": 200, "Containers": 1},
                        {"Id": "sha256:t1", "RepoTags": ["app:latest"], "Size": 300, "UniqueSize": 300, "Containers": 0}
                    ]),
                ));
            }
            if method == "POST" && path.ends_with("/images/prune") {
                return Some(MockResponse::json(200, json!({"SpaceReclaimed": 123})));
            }
            if method == "GET" && path.ends_with("/images/d1/json") {
                return Some(MockResponse::json(200, json!({"Id": "sha256:d1", "Config": {}})));
            }
            if method == "GET" && path.ends_with("/images/d1/history") {
                return Some(MockResponse::json(
                    200,
                    json!([{"Id": "layer1", "Created": 1700000000, "CreatedBy": "CMD", "Size": 10, "Comment": ""}]),
                ));
            }
            if method == "DELETE" && path.ends_with("/images/d1") {
                return Some(MockResponse::json(200, json!([{"Deleted": "sha256:d1"}])));
            }
            if method == "POST" && (path.ends_with("/tag") || path.ends_with("/untag")) {
                return Some(MockResponse::empty(204));
            }
            if method == "POST" && path.ends_with("/images/pull") {
                let body = request.query_param("reference").unwrap_or_default();
                if body == "bad:tag" {
                    return Some(MockResponse::bytes(
                        200,
                        b"{\"error\":\"manifest unknown\"}\n".to_vec(),
                    ));
                }
                return Some(MockResponse::bytes(
                    200,
                    b"{\"status\":\"Downloading\"}\n{\"status\":\"Done\"}\n".to_vec(),
                ));
            }
            if method == "POST" && path.ends_with("/push") && path.contains("/images/") {
                return Some(MockResponse::bytes(
                    200,
                    b"{\"status\":\"Pushing\"}\n".to_vec(),
                ));
            }
            if method == "GET" && path.ends_with("/images/d1/get") {
                return Some(MockResponse::bytes(200, b"image-tar-bytes".to_vec()));
            }
            if method == "POST" && path.ends_with("/images/load") {
                return Some(MockResponse::bytes(200, b"Loaded image\n".to_vec()));
            }
            None
        })
        .await;
        let service = EngineService::new(server.socket_path());

        let dry = call_ok(&service, "images.prune", json!({"dryRun": true})).await;
        assert_eq!(dry["dryRun"], true);
        assert_eq!(dry["reclaimedBytes"], 80);
        assert_eq!(dry["count"], 1);
        assert_eq!(dry["items"][0]["id"], "sha256:d1");
        assert_eq!(server.count("POST", "/images/prune"), 0);

        let dry_all = call_ok(
            &service,
            "images.prune",
            json!({"dry_run": true, "all": true}),
        )
        .await;
        assert_eq!(dry_all["reclaimedBytes"], 380);
        assert_eq!(dry_all["count"], 2);

        let pruned = call_ok(&service, "images.prune", json!({})).await;
        assert_eq!(pruned["reclaimedBytes"], 123);
        assert_eq!(pruned["dryRun"], false);
        assert_eq!(server.count("POST", "/images/prune"), 1);

        let listed = call_ok(&service, "images.list", json!({})).await;
        assert_eq!(listed["total"], 3);
        assert_eq!(listed["items"][0]["dangling"], true);
        assert_eq!(listed["items"][2]["repoTags"], json!(["app:latest"]));

        let inspected = call_ok(&service, "images.inspect", json!({"id": "d1"})).await;
        assert_eq!(inspected["json"]["Id"], "sha256:d1");
        let history = call_ok(&service, "images.history", json!({"id": "d1"})).await;
        assert_eq!(history["items"][0]["id"], "layer1");
        assert!(history["items"][0]["created"].as_str().unwrap_or("").starts_with("2023-"));

        let tagged = call_ok(
            &service,
            "images.tag",
            json!({"id": "d1", "repo": "local/app", "tag": "dev"}),
        )
        .await;
        assert_eq!(tagged["ok"], true);
        let untag = call_ok(
            &service,
            "images.untag",
            json!({"id": "d1", "repo": "local/app", "tag": "dev"}),
        )
        .await;
        assert_eq!(untag["ok"], true);
        let tag_request = server
            .find("POST", "/images/d1/tag")
            .expect("tag request");
        assert_eq!(tag_request.query_param("repo").as_deref(), Some("local/app"));
        assert_eq!(tag_request.query_param("tag").as_deref(), Some("dev"));

        let removed = call_ok(&service, "images.remove", json!({"id": "d1"})).await;
        assert_eq!(removed["removed"], true);

        let pulled = call_ok(
            &service,
            "images.pull",
            json!({"reference": "nginx:alpine", "platform": "linux/amd64"}),
        )
        .await;
        assert_eq!(pulled["status"], "done");
        assert_eq!(pulled["events"].as_array().unwrap().len(), 2);
        assert_eq!(pulled["dropped"], 0);
        let pull_request = server.find("POST", "/images/pull").expect("pull");
        assert_eq!(
            pull_request.query_param("reference").as_deref(),
            Some("nginx:alpine")
        );
        assert_eq!(
            pull_request.query_param("platform").as_deref(),
            Some("linux/amd64")
        );

        let pull_error = call_ok(&service, "images.pull", json!({"reference": "bad:tag"})).await;
        assert_eq!(pull_error["status"], "error");
        assert!(pull_error["error"].as_str().unwrap_or("").contains("manifest unknown"));

        let pushed = call_ok(
            &service,
            "images.push",
            json!({"id": "d1", "destination": "registry.local/app:dev"}),
        )
        .await;
        assert_eq!(pushed["status"], "done");
        assert_eq!(pushed["events"].as_array().unwrap().len(), 1);

        let export_dir = tempfile::tempdir().expect("export tempdir");
        let export_path = export_dir.path().join("img.tar");
        let exported = call_ok(
            &service,
            "images.export",
            json!({"id": "d1", "path": export_path.to_string_lossy()}),
        )
        .await;
        assert_eq!(exported["id"], "d1");
        assert_eq!(std::fs::read(&export_path).unwrap(), b"image-tar-bytes");

        let load_file = export_dir.path().join("load.tar");
        std::fs::write(&load_file, b"LOADDATA").unwrap();
        let loaded = call_ok(
            &service,
            "images.load",
            json!({"path": load_file.to_string_lossy()}),
        )
        .await;
        assert_eq!(loaded["ok"], true);
        let load_request = server.find("POST", "/images/load").expect("load request");
        assert!(String::from_utf8_lossy(&load_request.body).contains("LOADDATA"));
        assert!(load_request
            .headers
            .get("content-type")
            .map(|v| v.contains("multipart/form-data"))
            .unwrap_or(false));
    });
}

#[test]
fn error_mapping_and_socket_unavailable() {
    let runtime = rt();
    runtime.block_on(async {
        let missing_socket = "/tmp/podstack-podman-missing-socket-xyz.sock";
        let _ = std::fs::remove_file(missing_socket);
        let unavailable = EngineService::new(missing_socket);
        let error = call(&unavailable, "containers.list", json!({}))
            .await
            .expect_err("socket ausente");
        assert_eq!(error.error_code(), "PODSTACK_ENGINE_UNAVAILABLE");
        assert_eq!(error.code, -32001);

        let server = MockServer::start(|request| {
            let path = request.decoded_path();
            let method = request.method.as_str();
            if method == "GET" && path.ends_with("/containers/missing/json") {
                return Some(MockResponse::json(
                    404,
                    json!({"message": "no such container: missing", "cause": "container not found"}),
                ));
            }
            if method == "POST" && path.ends_with("/volumes/create") {
                return Some(MockResponse::json(
                    409,
                    json!({"message": "volume already exists", "cause": "password=hunter2 token=abc"}),
                ));
            }
            if method == "DELETE" && path.ends_with("/networks/forbidden") {
                return Some(MockResponse::json(
                    403,
                    json!({"message": "permission denied"}),
                ));
            }
            if method == "GET" && path.ends_with("/pods/json") {
                return Some(MockResponse::json(500, json!({"message": "engine boom"})));
            }
            None
        })
        .await;
        let service = EngineService::new(server.socket_path());

        let not_found = call(&service, "containers.inspect", json!({"id": "missing"}))
            .await
            .expect_err("404");
        assert_eq!(not_found.error_code(), "PODSTACK_NOT_FOUND");
        assert_eq!(not_found.code, -32002);

        let conflict = call(&service, "volumes.create", json!({"name": "foo"}))
            .await
            .expect_err("409");
        assert_eq!(conflict.error_code(), "PODSTACK_CONFLICT");
        let serialized = serde_json::to_string(&conflict).unwrap();
        assert!(!serialized.contains("hunter2"));
        assert!(!serialized.contains("token=abc"));
        assert!(serialized.contains("[REDACTED]"));

        let forbidden = call(&service, "networks.remove", json!({"name": "forbidden"}))
            .await
            .expect_err("403");
        assert_eq!(forbidden.error_code(), "PODSTACK_PERMISSION_DENIED");

        let internal = call(&service, "pods.list", json!({}))
            .await
            .expect_err("500");
        assert_eq!(internal.error_code(), "PODSTACK_INTERNAL");
    });
}

#[test]
fn volumes_export_import_roundtrip_clone_usage_and_prune() {
    let runtime = rt();
    runtime.block_on(async {
        let temp = tempfile::tempdir().expect("tempdir");
        let src_mount = temp.path().join("srcvol");
        let dst_mount = temp.path().join("dstvol");
        let clone_mount = temp.path().join("clonevol");
        let new_mount = temp.path().join("newvol");
        let host_mount = temp.path().join("hostvol");
        let host_src = temp.path().join("hostsrc");
        for dir in [&src_mount, &dst_mount, &clone_mount, &new_mount, &host_mount, &host_src] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(src_mount.join("a.txt"), b"hello").unwrap();
        std::fs::create_dir_all(src_mount.join("sub")).unwrap();
        std::fs::write(src_mount.join("sub/b.bin"), [1u8, 2, 3, 4]).unwrap();
        std::fs::write(host_src.join("host.txt"), b"from-host").unwrap();

        let mounts: Arc<Mutex<std::collections::HashMap<String, String>>> = Arc::new(Mutex::new(
            [
                ("src".to_string(), src_mount.to_string_lossy().into_owned()),
                ("dst".to_string(), dst_mount.to_string_lossy().into_owned()),
                ("clonevol".to_string(), clone_mount.to_string_lossy().into_owned()),
                ("newvol".to_string(), new_mount.to_string_lossy().into_owned()),
                ("hostvol".to_string(), host_mount.to_string_lossy().into_owned()),
            ]
            .into_iter()
            .collect(),
        ));
        let existing: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(
            ["src", "dst"].iter().map(|s| s.to_string()).collect(),
        ));
        let mounts_clone = Arc::clone(&mounts);
        let existing_clone = Arc::clone(&existing);
        let server = MockServer::start(move |request| {
            let path = request.decoded_path();
            let method = request.method.as_str();
            if method == "GET" && path.ends_with("/volumes/json") {
                return Some(MockResponse::json(
                    200,
                    json!([
                        {"Name": "src", "Driver": "local", "Mountpoint": mounts_clone.lock().unwrap()["src"], "CreatedAt": "2026-01-01T00:00:00Z", "Labels": {}},
                        {"Name": "dst", "Driver": "local", "Mountpoint": mounts_clone.lock().unwrap()["dst"], "CreatedAt": "2026-01-01T00:00:00Z", "Labels": {}}
                    ]),
                ));
            }
            if method == "GET" && path.ends_with("/system/df") {
                return Some(MockResponse::json(
                    200,
                    json!({"Volumes": [
                        {"VolumeName": "src", "Size": 100, "ReclaimableSize": 0, "Links": 1},
                        {"VolumeName": "dst", "Size": 50, "ReclaimableSize": 50, "Links": 0}
                    ]}),
                ));
            }
            if method == "POST" && path.ends_with("/volumes/prune") {
                return Some(MockResponse::json(
                    200,
                    json!([{"SpaceReclaimed": 50}]),
                ));
            }
            if method == "POST" && path.ends_with("/volumes/create") {
                let body = request.json_body();
                let name = body["Name"].as_str().unwrap_or("").to_string();
                existing_clone.lock().unwrap().insert(name.clone());
                return Some(MockResponse::json(
                    201,
                    json!({"Name": name, "Mountpoint": mounts_clone.lock().unwrap().get(&name).cloned().unwrap_or_default()}),
                ));
            }
            if method == "GET" && path.contains("/volumes/") && path.ends_with("/json") {
                let name = path
                    .trim_end_matches("/json")
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .to_string();
                if existing_clone.lock().unwrap().contains(&name) {
                    let mountpoint = mounts_clone.lock().unwrap().get(&name).cloned().unwrap_or_default();
                    return Some(MockResponse::json(
                        200,
                        json!({"Name": name, "Mountpoint": mountpoint}),
                    ));
                }
                return Some(MockResponse::json(
                    404,
                    json!({"message": "no such volume", "cause": "volume not found"}),
                ));
            }
            if method == "DELETE" && path.contains("/volumes/") {
                return Some(MockResponse::empty(204));
            }
            None
        })
        .await;
        let service = EngineService::new(server.socket_path());

        let listed = call_ok(&service, "volumes.list", json!({})).await;
        assert_eq!(listed["total"], 2);
        assert_eq!(listed["items"][0]["name"], "src");
        assert_eq!(listed["items"][0]["size"], 100);
        assert_eq!(listed["items"][0]["links"], 1);
        assert_eq!(listed["items"][1]["reclaimable"], 50);

        let dry = call_ok(&service, "volumes.prune", json!({"dryRun": true})).await;
        assert_eq!(dry["dryRun"], true);
        assert_eq!(dry["count"], 1);
        assert_eq!(dry["items"][0]["name"], "dst");
        assert_eq!(dry["reclaimedBytes"], 50);
        assert_eq!(server.count("POST", "/volumes/prune"), 0);

        let pruned = call_ok(&service, "volumes.prune", json!({})).await;
        assert_eq!(pruned["reclaimedBytes"], 50);
        assert_eq!(pruned["dryRun"], false);

        let created = call_ok(
            &service,
            "volumes.create",
            json!({"name": "extra", "driver": "local", "labels": {"a": "b"}}),
        )
        .await;
        assert_eq!(created["Name"], "extra");
        let create_request = server.find("POST", "/volumes/create").expect("create");
        let create_body = create_request.json_body();
        assert_eq!(create_body["Name"], "extra");
        assert_eq!(create_body["Driver"], "local");
        assert_eq!(create_body["Labels"]["a"], "b");

        let export_path = temp.path().join("src.tar.zst");
        let exported = call_ok(
            &service,
            "volumes.export",
            json!({"name": "src", "path": export_path.to_string_lossy()}),
        )
        .await;
        assert_eq!(exported["name"], "src");
        assert!(export_path.is_file());

        // import força em dst (overscreve aditivo)
        let imported = call_ok(
            &service,
            "volumes.import",
            json!({"name": "dst", "path": export_path.to_string_lossy(), "force": true}),
        )
        .await;
        assert_eq!(imported["ok"], true);
        assert_eq!(std::fs::read(dst_mount.join("a.txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(dst_mount.join("sub/b.bin")).unwrap(), [1, 2, 3, 4]);

        // import cria volume se não existir
        let imported_new = call_ok(
            &service,
            "volumes.import",
            json!({"name": "newvol", "path": export_path.to_string_lossy()}),
        )
        .await;
        assert_eq!(imported_new["ok"], true);
        assert_eq!(std::fs::read(new_mount.join("a.txt")).unwrap(), b"hello");

        // import sem force em volume existente -> conflito
        let conflict = call(
            &service,
            "volumes.import",
            json!({"name": "dst", "path": export_path.to_string_lossy()}),
        )
        .await
        .expect_err("conflito");
        assert_eq!(conflict.error_code(), "PODSTACK_CONFLICT");

        // clone
        let cloned = call_ok(
            &service,
            "volumes.clone",
            json!({"source": "src", "destination": "clonevol"}),
        )
        .await;
        assert_eq!(cloned["ok"], true);
        assert_eq!(std::fs::read(clone_mount.join("a.txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(clone_mount.join("sub/b.bin")).unwrap(), [1, 2, 3, 4]);

        // importHostPath
        let host_imported = call_ok(
            &service,
            "volumes.importHostPath",
            json!({"name": "hostvol", "sourcePath": host_src.to_string_lossy()}),
        )
        .await;
        assert_eq!(host_imported["ok"], true);
        assert_eq!(std::fs::read(host_mount.join("host.txt")).unwrap(), b"from-host");

        // Caminho traversal rejeitado
        let bad = call(
            &service,
            "volumes.export",
            json!({"name": "src", "path": "../fora.tar.zst"}),
        )
        .await
        .expect_err("traversal");
        assert_eq!(bad.error_code(), "PODSTACK_INVALID_PARAMS");

        // Tar malicioso rejeitado (montado manualmente com `..` no nome)
        let evil_path = temp.path().join("evil.tar.zst");
        {
            let data = b"evil";
            let mut header = vec![0u8; 512];
            let name = b"../evil.txt";
            header[..name.len()].copy_from_slice(name);
            header[100..108].copy_from_slice(b"0000644\0");
            header[108..116].copy_from_slice(b"0000000\0");
            header[116..124].copy_from_slice(b"0000000\0");
            header[124..136].copy_from_slice(b"00000000004\0");
            header[136..148].copy_from_slice(b"00000000000\0");
            header[148..156].copy_from_slice(b"        ");
            header[156] = b'0';
            let checksum: u32 = header.iter().map(|b| *b as u32).sum();
            let checksum_text = format!("{checksum:06o}\0 ");
            header[148..156].copy_from_slice(checksum_text.as_bytes());
            let mut tar_bytes = header;
            tar_bytes.extend_from_slice(data);
            tar_bytes.resize(1024, 0);
            tar_bytes.extend_from_slice(&[0u8; 1024]);
            let file = std::fs::File::create(&evil_path).unwrap();
            let mut encoder = zstd::stream::write::Encoder::new(file, 3).unwrap();
            use std::io::Write;
            encoder.write_all(&tar_bytes).unwrap();
            encoder.finish().unwrap();
        }
        let evil = call(
            &service,
            "volumes.import",
            json!({"name": "dst", "path": evil_path.to_string_lossy(), "force": true}),
        )
        .await
        .expect_err("tar malicioso");
        assert_eq!(evil.error_code(), "PODSTACK_INVALID_PARAMS");
        assert!(!temp.path().join("evil.txt").exists());

        let removed = call_ok(&service, "volumes.remove", json!({"name": "dst"})).await;
        assert_eq!(removed["removed"], true);
    });
}

#[test]
fn networks_pods_events_files_and_exec() {
    let runtime = rt();
    runtime.block_on(async {
        let tar_body = make_tar(&[
            ("dir/", None),
            ("dir/a.txt", Some(b"arquivo")),
        ]);
        let tar_clone = tar_body.clone();
        let server = MockServer::start(move |request| {
            let path = request.decoded_path();
            let method = request.method.as_str();
            if method == "GET" && path.ends_with("/networks/json") {
                return Some(MockResponse::json(
                    200,
                    json!([{
                        "name": "bridge",
                        "id": "net1",
                        "driver": "bridge",
                        "network_interface": "podman0",
                        "created": "2026-01-01T00:00:00Z",
                        "ipv6_enabled": false,
                        "dns_enabled": true,
                        "internal": false,
                        "labels": {"x": "1"},
                        "subnets": [{"subnet": "10.88.0.0/16", "gateway": "10.88.0.1"}]
                    }]),
                ));
            }
            if method == "GET" && path.ends_with("/networks/bridge/json") {
                return Some(MockResponse::json(
                    200,
                    json!({"containers": {"c1": {}, "c2": {}}}),
                ));
            }
            if method == "POST" && path.ends_with("/networks/create") {
                return Some(MockResponse::json(201, json!({"name": "custom"})));
            }
            if method == "POST" && path.ends_with("/networks/bridge/connect") {
                return Some(MockResponse::empty(204));
            }
            if method == "POST" && path.ends_with("/networks/bridge/disconnect") {
                return Some(MockResponse::empty(204));
            }
            if method == "DELETE" && path.ends_with("/networks/custom") {
                return Some(MockResponse::empty(204));
            }
            if method == "GET" && path.ends_with("/pods/json") {
                return Some(MockResponse::json(
                    200,
                    json!([{
                        "Id": "pod1",
                        "Name": "mypod",
                        "Status": "Running",
                        "Created": "2026-01-01T00:00:00Z",
                        "InfraId": "infra1",
                        "Containers": [{"Id": "c1"}],
                        "Labels": {"a": "b"}
                    }]),
                ));
            }
            if method == "POST" && path.ends_with("/pods/create") {
                return Some(MockResponse::json(201, json!({"Id": "pod2"})));
            }
            if method == "POST"
                && (path.ends_with("/pods/pod1/start")
                    || path.ends_with("/pods/pod1/stop")
                    || path.ends_with("/pods/pod1/restart"))
            {
                return Some(MockResponse::empty(204));
            }
            if method == "DELETE" && path.ends_with("/pods/pod1") {
                return Some(MockResponse::empty(204));
            }
            if method == "GET" && path.ends_with("/containers/c1/archive") {
                return Some(MockResponse::bytes(200, tar_clone.clone()));
            }
            if method == "PUT" && path.ends_with("/containers/c1/archive") {
                return Some(MockResponse::empty(200));
            }
            if method == "GET" && path.ends_with("/events") {
                return Some(MockResponse::bytes(
                    200,
                    concat!(
                        "{\"Type\":\"container\",\"Action\":\"start\",\"Actor\":{\"ID\":\"c1\"}}\n",
                        "{\"Type\":\"image\",\"Action\":\"pull\",\"Actor\":{\"ID\":\"i1\"}}\n",
                        "{\"type\":\"container\",\"action\":\"die\",\"id\":\"c2\"}\n"
                    )
                    .as_bytes()
                    .to_vec(),
                ));
            }
            if method == "POST" && path.ends_with("/containers/c1/exec") {
                return Some(MockResponse::json(201, json!({"Id": "exec1"})));
            }
            if method == "POST" && path.ends_with("/exec/exec1/start") {
                let mut body = frame(1, b"hi\n");
                body.extend(frame(2, b"err\n"));
                return Some(MockResponse::bytes(200, body));
            }
            if method == "GET" && path.ends_with("/exec/exec1/json") {
                return Some(MockResponse::json(200, json!({"ExitCode": 7})));
            }
            None
        })
        .await;
        let service = EngineService::new(server.socket_path());

        // networks
        let nets = call_ok(&service, "networks.list", json!({})).await;
        assert_eq!(nets["total"], 1);
        assert_eq!(nets["items"][0]["name"], "bridge");
        assert_eq!(nets["items"][0]["interface"], "podman0");
        assert_eq!(nets["items"][0]["subnet"], "10.88.0.0/16");
        assert_eq!(nets["items"][0]["containers"], 2);
        let created_net = call_ok(
            &service,
            "networks.create",
            json!({"name": "custom", "subnet": "10.89.0.0/24", "gateway": "10.89.0.1", "ipv6": true, "labels": {"k": "v"}}),
        )
        .await;
        assert_eq!(created_net["name"], "custom");
        let create_net = server.find("POST", "/networks/create").expect("net create");
        let body = create_net.json_body();
        assert_eq!(body["name"], "custom");
        assert_eq!(body["driver"], "bridge");
        assert_eq!(body["ipv6_enabled"], true);
        assert_eq!(body["subnets"][0]["subnet"], "10.89.0.0/24");
        assert_eq!(body["subnets"][0]["gateway"], "10.89.0.1");
        let connected = call_ok(
            &service,
            "networks.connect",
            json!({"name": "bridge", "containerId": "c1", "aliases": ["web"]}),
        )
        .await;
        assert_eq!(connected["ok"], true);
        let connect_req = server
            .find("POST", "/networks/bridge/connect")
            .expect("connect");
        assert_eq!(connect_req.json_body()["container"], "c1");
        assert_eq!(connect_req.json_body()["aliases"], json!(["web"]));
        let disconnected = call_ok(
            &service,
            "networks.disconnect",
            json!({"name": "bridge", "containerId": "c1"}),
        )
        .await;
        assert_eq!(disconnected["ok"], true);
        let removed_net = call_ok(&service, "networks.remove", json!({"name": "custom"})).await;
        assert_eq!(removed_net["removed"], true);

        // pods
        let pods = call_ok(&service, "pods.list", json!({})).await;
        assert_eq!(pods["total"], 1);
        assert_eq!(pods["items"][0]["name"], "mypod");
        assert_eq!(pods["items"][0]["containers"], 1);
        let pod_created = call_ok(
            &service,
            "pods.create",
            json!({"name": "pod2", "labels": {"x": "y"}}),
        )
        .await;
        assert_eq!(pod_created["Id"], "pod2");
        for action in ["start", "stop", "restart"] {
            let result = call_ok(
                &service,
                &format!("pods.{action}"),
                json!({"id": "pod1"}),
            )
            .await;
            assert_eq!(result["ok"], true);
            assert_eq!(result["action"], action);
        }
        let pod_removed = call_ok(&service, "pods.remove", json!({"id": "pod1", "force": true})).await;
        assert_eq!(pod_removed["removed"], true);

        // files
        let listed = call_ok(
            &service,
            "containers.files.list",
            json!({"id": "c1", "path": "/dir"}),
        )
        .await;
        let entries = listed["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["name"], "dir");
        assert_eq!(entries[0]["directory"], true);
        assert_eq!(entries[1]["name"], "dir/a.txt");
        assert_eq!(entries[1]["size"], 7);

        let download_dir = tempfile::tempdir().expect("download");
        let destination = download_dir.path().join("a.txt");
        let downloaded = call_ok(
            &service,
            "containers.files.download",
            json!({"id": "c1", "path": "/dir/a.txt", "destination": destination.to_string_lossy()}),
        )
        .await;
        assert_eq!(downloaded["path"], "/dir/a.txt");
        assert_eq!(std::fs::read(&destination).unwrap(), b"arquivo");

        let upload_src = download_dir.path().join("upload.txt");
        std::fs::write(&upload_src, b"novo").unwrap();
        let uploaded = call_ok(
            &service,
            "containers.files.upload",
            json!({"id": "c1", "path": "/dir", "sourcePath": upload_src.to_string_lossy()}),
        )
        .await;
        assert_eq!(uploaded["ok"], true);
        let upload_req = server.find("PUT", "/containers/c1/archive").expect("upload");
        assert_eq!(upload_req.query_param("path").as_deref(), Some("/dir"));
        let upload_tar = make_tar(&[]);
        let _ = upload_tar;
        // valida que o tar enviado contém o arquivo
        let mut archive = tar::Archive::new(std::io::Cursor::new(upload_req.body.clone()));
        let names: Vec<String> = archive
            .entries()
            .unwrap()
            .map(|entry| {
                entry
                    .unwrap()
                    .path()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, vec!["upload.txt".to_string()]);

        // events com filtro e maxLines
        let events = call_ok(
            &service,
            "events.subscribe",
            json!({"types": ["container"], "followSeconds": 1, "maxLines": 10}),
        )
        .await;
        let event_list = events["events"].as_array().unwrap();
        assert_eq!(event_list.len(), 2);
        assert_eq!(event_list[0]["Action"], "start");
        assert_eq!(event_list[1]["action"], "die");
        assert_eq!(events["truncated"], false);

        // exec one-shot demux stdout/stderr
        let exec = call_ok(
            &service,
            "containers.exec",
            json!({"id": "c1", "cmd": ["echo", "hi"], "timeoutSeconds": 5}),
        )
        .await;
        assert_eq!(exec["exitCode"], 7);
        assert_eq!(exec["stdout"], "hi\n");
        assert_eq!(exec["stderr"], "err\n");
        assert_eq!(exec["truncated"], false);
        assert!(exec["durationMs"].as_u64().is_some());

        // exec TTY -> unsupported
        let tty = call(
            &service,
            "containers.exec",
            json!({"id": "c1", "cmd": ["sh"], "tty": true}),
        )
        .await
        .expect_err("tty");
        assert_eq!(tty.error_code(), "PODSTACK_NOT_IMPLEMENTED");
    });
}

struct EnvGuard {
    saved: Vec<(String, Option<String>)>,
}

impl EnvGuard {
    fn capture(keys: &[&str]) -> Self {
        let saved = keys
            .iter()
            .map(|key| ((*key).to_string(), std::env::var(key).ok()))
            .collect();
        Self { saved }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in &self.saved {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

fn write_fake_compose(dir: &Path) -> String {
    let bin_dir = dir.join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let script = bin_dir.join("docker-compose");
    std::fs::write(
        &script,
        "#!/bin/sh\n{\n  echo \"DOCKER_HOST=$DOCKER_HOST\"\n  echo \"COMPOSE_ANSI=$COMPOSE_ANSI\"\n  for a in \"$@\"; do echo \"ARG=$a\"; done\n} > \"$PODSTACK_TEST_COMPOSE_OUT\"\nexit 0\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin_dir.to_string_lossy().into_owned()
}

#[test]
fn compose_provider_fake_in_path_actions_projects_and_logs() {
    let runtime = rt();
    runtime.block_on(async {
        let temp = tempfile::tempdir().expect("tempdir");
        let project_dir = temp.path().join("project");
        std::fs::create_dir_all(&project_dir).unwrap();
        std::fs::write(project_dir.join("compose.yaml"), "services: {}\n").unwrap();
        let project_path = project_dir.to_string_lossy().into_owned();
        let project_path_for_mock = project_path.clone();
        let bin_dir = write_fake_compose(temp.path());
        let out_file = temp.path().join("compose-out.txt");
        let _guard = EnvGuard::capture(&[
            "PATH",
            "PODSTACK_COMPOSE_PROVIDER",
            "PODSTACK_DOCKER_COMPOSE_PLUGIN",
            "PODSTACK_TEST_COMPOSE_OUT",
        ]);
        std::env::set_var("PATH", &bin_dir);
        std::env::remove_var("PODSTACK_COMPOSE_PROVIDER");
        std::env::set_var("PODSTACK_DOCKER_COMPOSE_PLUGIN", "");
        std::env::set_var("PODSTACK_TEST_COMPOSE_OUT", &out_file);

        let log_body = frame(1, b"2026-01-01T00:00:00.000000000Z hello\n");
        let server = MockServer::start(move |request| {
            let path = request.decoded_path();
            let method = request.method.as_str();
            if method == "GET" && path.ends_with("/containers/json") {
                return Some(MockResponse::json(
                    200,
                    json!([
                        {
                            "Id": "c1",
                            "Names": ["/demo-web-1"],
                            "Image": "nginx",
                            "State": "running",
                            "Created": 1700000000,
                            "Labels": {
                                "com.docker.compose.project": "demo",
                                "com.docker.compose.service": "web",
                                "com.docker.compose.project.working_dir": project_path_for_mock,
                                "com.docker.compose.project.config_files": ""
                            }
                        },
                        {
                            "Id": "c2",
                            "Names": ["/demo-db-1"],
                            "Image": "postgres",
                            "State": "exited",
                            "Created": 1700000000,
                            "Labels": {
                                "com.docker.compose.project": "demo",
                                "com.docker.compose.service": "db"
                            }
                        }
                    ]),
                ));
            }
            if method == "GET" && path.ends_with("/logs") {
                return Some(MockResponse::bytes(200, log_body.clone()));
            }
            None
        })
        .await;
        let service = EngineService::new(server.socket_path());

        let projects = call_ok(&service, "compose.projects.list", json!({})).await;
        assert_eq!(projects["total"], 1);
        let project = &projects["items"][0];
        assert_eq!(project["name"], "demo");
        assert_eq!(project["status"], "partial");
        assert_eq!(project["workingDir"], project_path);
        let config_files = project["configFiles"].as_array().unwrap();
        assert_eq!(config_files.len(), 1);
        assert!(config_files[0]
            .as_str()
            .unwrap_or("")
            .ends_with("compose.yaml"));
        assert_eq!(project["services"].as_array().unwrap().len(), 2);

        let up = call_ok(
            &service,
            "compose.up",
            json!({"projectPath": project_path, "detach": true}),
        )
        .await;
        assert_eq!(up["ok"], true);
        assert_eq!(up["action"], "up");
        let out = std::fs::read_to_string(&out_file).unwrap();
        assert!(out.contains(&format!("DOCKER_HOST=unix://{}", server.socket_path())));
        assert!(out.contains("COMPOSE_ANSI=never"));
        assert!(out.contains("ARG=--project-directory"));
        assert!(out.contains(&format!("ARG={project_path}")));
        assert!(out.contains("ARG=up"));
        assert!(out.contains("ARG=-d"));

        let down = call_ok(
            &service,
            "compose.down",
            json!({"projectPath": project_path, "volumes": true}),
        )
        .await;
        assert_eq!(down["ok"], true);
        let out = std::fs::read_to_string(&out_file).unwrap();
        assert!(out.contains("ARG=down"));
        assert!(out.contains("ARG=--volumes"));

        let restart = call_ok(
            &service,
            "compose.restart",
            json!({"projectPath": project_path, "service": "web"}),
        )
        .await;
        assert_eq!(restart["service"], "web");
        let out = std::fs::read_to_string(&out_file).unwrap();
        assert!(out.contains("ARG=restart"));
        assert!(out.contains("ARG=web"));

        let logs = call_ok(
            &service,
            "compose.logs.subscribe",
            json!({"project": "demo", "follow": false, "tail": 10, "maxLines": 10}),
        )
        .await;
        let lines = logs["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 2);
        let services: Vec<&str> = lines
            .iter()
            .map(|line| line["service"].as_str().unwrap_or(""))
            .collect();
        assert!(services.contains(&"web"));
        assert!(services.contains(&"db"));
        assert_eq!(lines[0]["line"], "hello");
        let logs_unsub = call_ok(
            &service,
            "compose.logs.unsubscribe",
            json!({"subscriptionId": logs["subscriptionId"]}),
        )
        .await;
        assert_eq!(logs_unsub["cancelled"], false);

        let missing_projects = call(
            &service,
            "compose.logs.subscribe",
            json!({"project": "naoexiste", "follow": false}),
        )
        .await
        .expect_err("projeto inexistente");
        assert_eq!(missing_projects.error_code(), "PODSTACK_NOT_FOUND");

        // Provider ausente em PATH vazio.
        std::env::set_var("PATH", "");
        let no_provider_service = EngineService::new(server.socket_path());
        let missing = call(
            &no_provider_service,
            "compose.start",
            json!({"projectPath": project_path}),
        )
        .await
        .expect_err("provider ausente");
        assert_eq!(missing.error_code(), "PODSTACK_NOT_IMPLEMENTED");
        assert_eq!(
            missing.data.as_ref().unwrap()["code"],
            "PODSTACK_COMPOSE_PROVIDER_MISSING"
        );
    });
}

#[test]
fn builds_single_platform_logs_history_remove_and_errors() {
    let runtime = rt();
    runtime.block_on(async {
        let temp = tempfile::tempdir().expect("tempdir");
        let _state_guard = EnvGuard::capture(&["XDG_STATE_HOME"]);
        std::env::set_var("XDG_STATE_HOME", temp.path().join("state"));
        let context_dir = temp.path().join("ctx");
        std::fs::create_dir_all(&context_dir).unwrap();
        std::fs::write(context_dir.join("Dockerfile"), "FROM scratch\n").unwrap();
        std::fs::write(context_dir.join("app.txt"), "hello").unwrap();
        let context_path = context_dir.to_string_lossy().into_owned();

        let server = MockServer::start(|request| {
            let path = request.decoded_path();
            let method = request.method.as_str();
            if method == "POST" && path.ends_with("/libpod/build") {
                if request.query_param("t").as_deref() == Some("fail:dev") {
                    return Some(MockResponse::bytes(
                        200,
                        b"{\"error\":\"boom no build\"}\n".to_vec(),
                    ));
                }
                let mut body = Vec::new();
                body.extend_from_slice(b"{\"stream\":\"STEP 1/2: FROM scratch\\n\"}\n");
                body.extend_from_slice(b"{\"stream\":\"STEP 2/2: COPY . /app\\n\"}\n");
                body.extend_from_slice(b"{\"aux\":{\"ID\":\"sha256:deadbeef\"}}\n");
                body.extend_from_slice(b"{\"stream\":\"Successfully tagged demo:dev\\n\"}\n");
                return Some(MockResponse::bytes(200, body));
            }
            if method == "GET" && path.ends_with("/images/json") {
                return Some(MockResponse::json(200, json!([])));
            }
            None
        })
        .await;
        let service = EngineService::new(server.socket_path());

        let started = call_ok(
            &service,
            "builds.start",
            json!({
                "contextPath": context_path,
                "tag": "demo:dev",
                "dockerfile": "Dockerfile",
                "buildArgs": {"A": "1"},
                "platform": "linux/amd64",
                "trigger": "cli"
            }),
        )
        .await;
        assert_eq!(started["status"], "success");
        assert_eq!(started["imageId"], "sha256:deadbeef");
        assert_eq!(started["steps"], 2);
        assert_eq!(started["dropped"], 0);
        assert_eq!(started["truncated"], false);
        assert!(started["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line.as_str().unwrap_or("").contains("STEP 1/2")));
        assert!(started["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line.as_str().unwrap_or("").contains("Successfully tagged")));
        let build_id = started["buildId"].as_str().unwrap().to_string();
        let log_path = started["logPath"].as_str().unwrap().to_string();
        assert!(Path::new(&log_path).is_file());

        let build_request = server.find("POST", "/libpod/build").expect("build post");
        assert_eq!(build_request.query_param("t").as_deref(), Some("demo:dev"));
        assert_eq!(
            build_request.query_param("dockerfile").as_deref(),
            Some("Dockerfile")
        );
        assert_eq!(build_request.query_param("cache").as_deref(), Some("true"));
        assert_eq!(
            build_request.query_param("platform").as_deref(),
            Some("linux/amd64")
        );
        let buildargs = build_request.query_param("buildargs").unwrap_or_default();
        assert!(buildargs.contains("\"A\":\"1\""));
        let mut archive = tar::Archive::new(std::io::Cursor::new(build_request.body.clone()));
        let names: Vec<String> = archive
            .entries()
            .unwrap()
            .map(|entry| {
                entry
                    .unwrap()
                    .path()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert!(names.iter().any(|name| name.contains("Dockerfile")));
        assert!(names.iter().any(|name| name.contains("app.txt")));

        let listed = call_ok(&service, "builds.list", json!({})).await;
        assert_eq!(listed["total"], 1);
        assert_eq!(listed["items"][0]["id"], build_id);
        assert_eq!(listed["items"][0]["status"], "success");
        assert_eq!(listed["items"][0]["steps"].as_array().unwrap().len(), 2);

        let got = call_ok(&service, "builds.get", json!({"id": build_id})).await;
        assert_eq!(got["imageRef"], "demo:dev");
        assert_eq!(got["trigger"], "cli");
        assert_eq!(got["steps"][0]["index"], 1);
        assert_eq!(got["steps"][1]["status"], "success");

        let cancel = call(&service, "builds.cancel", json!({"id": build_id}))
            .await
            .expect_err("não está em execução");
        assert_eq!(cancel.error_code(), "PODSTACK_NOT_FOUND");

        let unsub = call_ok(
            &service,
            "builds.unsubscribe",
            json!({"subscriptionId": build_id}),
        )
        .await;
        assert_eq!(unsub["cancelled"], false);

        let failed = call_ok(
            &service,
            "builds.start",
            json!({"contextPath": context_path, "tag": "fail:dev"}),
        )
        .await;
        assert_eq!(failed["status"], "failed");
        assert!(failed["error"]
            .as_str()
            .unwrap_or("")
            .contains("boom no build"));
        let failed_id = failed["buildId"].as_str().unwrap();
        let removed_failed = call_ok(&service, "builds.remove", json!({"id": failed_id})).await;
        assert_eq!(removed_failed["removed"], true);

        let multi = call(
            &service,
            "builds.start",
            json!({
                "contextPath": context_path,
                "tag": "demo:multi",
                "platforms": ["linux/amd64", "linux/arm64"]
            }),
        )
        .await
        .expect_err("multi-plataforma");
        assert_eq!(multi.error_code(), "PODSTACK_NOT_IMPLEMENTED");
        assert_eq!(
            multi.data.as_ref().unwrap()["code"],
            "PODSTACK_MULTI_PLATFORM_UNSUPPORTED"
        );

        let removed = call_ok(&service, "builds.remove", json!({"id": build_id})).await;
        assert_eq!(removed["removed"], true);
        assert!(!Path::new(&log_path).exists());
        let missing = call(&service, "builds.get", json!({"id": build_id}))
            .await
            .expect_err("removido");
        assert_eq!(missing.error_code(), "PODSTACK_NOT_FOUND");
    });
}

#[test]
fn volumes_prune_dry_run_does_not_mark_unused_when_df_fails() {
    let runtime = rt();
    runtime.block_on(async {
        let server = MockServer::start(|request| {
            let path = request.decoded_path();
            let method = request.method.as_str();
            if method == "GET" && path.ends_with("/volumes/json") {
                return Some(MockResponse::json(
                    200,
                    json!([
                        {"Name": "data", "Driver": "local", "Mountpoint": "/var/lib/data"},
                        {"Name": "cache", "Driver": "local", "Mountpoint": "/var/lib/cache"}
                    ]),
                ));
            }
            if method == "GET" && path.ends_with("/system/df") {
                return Some(MockResponse::json(500, json!({"cause": "indisponível"})));
            }
            None
        })
        .await;
        let service = EngineService::new(server.socket_path());

        let listed = call_ok(&service, "volumes.list", json!({})).await;
        assert_eq!(listed["total"], json!(2));
        for item in listed["items"].as_array().expect("items") {
            assert!(
                item["size"].is_null(),
                "size deveria ser desconhecido: {item}"
            );
            assert!(
                item["links"].is_null(),
                "links deveria ser desconhecido: {item}"
            );
            assert_eq!(item["usageKnown"], json!(false));
        }

        let dry = call(&service, "volumes.prune", json!({"dryRun": true}))
            .await
            .expect_err("dry-run deve falhar quando df falha");
        assert_eq!(dry.error_code(), "PODSTACK_INTERNAL");
        assert_eq!(server.count("POST", "/volumes/prune"), 0);
    });
}

#[test]
fn system_df_sections_and_stats_sample() {
    let runtime = rt();
    runtime.block_on(async {
        let server = MockServer::start(|request| {
            let path = request.decoded_path();
            if request.method == "GET" && path.ends_with("/system/df") {
                return Some(MockResponse::json(
                    200,
                    json!({
                        "Images": [
                            {"Id": "img1", "RepoTags": [], "Size": 100, "UniqueSize": 80, "Containers": 0},
                            {"Id": "img2", "RepoTags": ["local/app:1"], "Size": 200, "UniqueSize": 150, "Containers": 1}
                        ],
                        "Containers": [
                            {"Id": "c1", "Names": ["/web"], "Status": "running", "SizeRw": 30},
                            {"Id": "c2", "Names": ["/old"], "State": "exited", "SizeRw": 40}
                        ],
                        "Volumes": [
                            {"Name": "data", "Size": 60, "ReclaimableSize": 0, "Links": 1},
                            {"Name": "cache", "Size": 20, "ReclaimableSize": 20, "Links": 0}
                        ]
                    }),
                ));
            }
            if request.method == "GET" && path.ends_with("/containers/json") {
                return Some(MockResponse::json(
                    200,
                    json!([{"Id": "c1", "Names": ["/web"]}]),
                ));
            }
            if request.method == "GET" && path.ends_with("/containers/stats") {
                return Some(MockResponse::json(
                    200,
                    json!([{
                        "ContainerID": "c1",
                        "CPU": 1.5,
                        "MemUsage": 1024,
                        "MemLimit": 4096,
                        "MemPerc": 25.0,
                        "NetInput": 10,
                        "NetOutput": 20,
                        "PIDs": 3
                    }]),
                ));
            }
            None
        })
        .await;
        let service = EngineService::new(server.socket_path());

        let df = call_ok(&service, "system.df", json!({"detailed": true})).await;
        assert_eq!(df["detailed"], json!(true));
        assert_eq!(df["sections"]["images"]["count"], json!(2));
        assert_eq!(df["sections"]["images"]["reclaimableBytes"], json!(80));
        assert_eq!(df["sections"]["containers"]["count"], json!(2));
        assert_eq!(df["sections"]["containers"]["reclaimableBytes"], json!(40));
        assert_eq!(df["sections"]["volumes"]["count"], json!(2));
        assert_eq!(df["sections"]["volumes"]["reclaimableBytes"], json!(20));
        assert_eq!(df["sections"]["volumes"]["items"][0]["inUse"], json!(true));
        assert_eq!(df["totalReclaimableBytes"], json!(140));
        assert!(df["json"]["Images"].is_array());

        let brief = call_ok(&service, "system.df", json!({"detailed": false})).await;
        assert_eq!(brief["detailed"], json!(false));
        assert!(brief["sections"]["images"].get("items").is_none());

        let stats = call_ok(&service, "system.stats.subscribe", json!({"intervalSeconds": 2})).await;
        assert_eq!(stats["samplesCount"], json!(1));
        assert_eq!(stats["samples"].as_array().unwrap().len(), 1);
        assert!(stats["host"]["cpuPercent"].is_number());
        assert!(stats["host"]["memTotal"].is_number());
        assert_eq!(stats["containers"].as_array().unwrap().len(), 1);
        assert_eq!(stats["containers"][0]["name"], json!("web"));
        assert_eq!(stats["containers"][0]["cpuPercent"], json!(1.5));
        assert_eq!(stats["containers"][0]["memUsed"], json!(1024));
        let unsub = call_ok(
            &service,
            "system.stats.unsubscribe",
            json!({"subscriptionId": stats["subscriptionId"]}),
        )
        .await;
        assert_eq!(unsub["cancelled"], json!(false));
    });
}
