# 09 — Workspace Rust + GPUI (fundação)

> **Branch:** `feat/rust-gpui-port`. Este documento descreve a fundação criada para os
> agentes implementarem engine, machines, CLI, MCP, skill e GUI em paralelo sobre interfaces
> congeladas. O app C++/Qt existente **não** foi alterado.

## Crates

| Crate | Tipo | Conteúdo |
|---|---|---|
| `podstack-protocol` | lib | Contrato JSON-RPC NDJSON: tipos, erros `PODSTACK_*`, framing 8 MiB, `RpcService`, `RpcClient`, envelope CLI/agente |
| `podstack-core` | lib | `paths` XDG/`PODSTACK_*`, `redact`, `audit` (JSONL `0600` + hash-chain SHA-256), `policy`, `settings`, `operations` |
| `podstack-podman` | lib (stub) | `EngineService` + `METHODS` (`containers.*`, `images.*`, `volumes.*`, `networks.*`, `pods.*`, `compose.*`, `builds.*`, `events.*`) |
| `podstack-machines` | lib (stub) | `MachinesService` + `METHODS` (`machines.*`) |
| `podstack-daemon` | lib + bin `podstackd` | Servidor tokio NDJSON em `control.sock`/`agent.sock` (`0700`/`0600`, `SO_PEERCRED` mesmo uid), `BuiltinService` (`system.hello/status/capabilities`) |
| `podstack-cli` | lib | `CliIo` (`write_stdout`/`write_stderr`/`read_line`), `BufferIo`, `run(argv, io)`, `run_async(argv, io)`; `system status/capabilities` + stubs |
| `podstack-mcp` | lib | `run_stdio(client, exec_mode)` stub (stdin NDJSON; `server/discover`, `initialize`, `tools/list` vazio) |
| `podstack-agent` | lib | `install`, `uninstall`, `status`, `doctor`, `print_config` stubs |
| `podstack` | bin `podstack` | Roteia CLI, `mcp serve [--client] [--exec]`, `agent ...` |
| `podstack-gui` | bin `podstack-gui` | **Esqueleto GPUI** (`gpui = "=0.3.0"`, `gpui-component = "1.1.0"`, `gpui_platform = "=0.3.0"`); **compila separadamente** |

## Interfaces congeladas (não mudar sem avisar os agentes)

- `podstack_protocol`: `API_VERSION = 1`; `RpcRequest` (`meta` ↔ `_meta`), `RpcResponse`,
  `RpcError { code, message, data }`; numéricos em `codes::*`, nomes simbólicos em
  `PODSTACK_*`; `CallContext { client, capability, agent_token, trace_id }` (`Default`,
  `from_request`); `read_frame`/`read_line_frame`/`write_frame`; trait `RpcService` com
  `handle<'a>(...) -> Pin<Box<dyn Future<Output = Option<Result<Value, RpcError>>> + Send + 'a>>`
  (`None` = método não é do serviço) e `methods() -> &'static [&'static str]`; `RpcClient`
  (`connect`, `call`, `call_with_meta`, `send_request`, `read_message`,
  `request_and_read_frames`); `success_envelope(data, meta)`, `error_envelope(&err, exit_code)`,
  `exit_code_for(code)` / `exit_code_for_name(name)`.
- `podstack_core`: `Paths::from_env/from_lookup`; `redact_str`/`redact_json`/`is_sensitive_key`;
  `AuditLog::{open, append, verify, cleanup}` (campos `prev_hash`/`hash`, `verify` retorna
  `VerifyReport`); `PolicyConfig`/`RiskClass`/`PolicyMode` (+ `evaluate`), `ApprovalRequest`,
  `ApprovalDecision`; `Settings::{defaults, load, save, schema, get, set}`;
  `OperationStore::{open, memory, create, get, update, cancel, list}`.
- Stubs `EngineService`/`MachinesService`: métodos declarados em `METHODS` respondem
  `Some(Err(PODSTACK_NOT_IMPLEMENTED))`; métodos fora do domínio retornam `None` (o daemon
  responde `METHOD_NOT_FOUND`).
- `podstack_daemon`: `DaemonConfig`, `Daemon::{new, with_services, run_until}`, `ServiceSet`.
- `podstack_cli`: `CliIo` + `run`/`run_async` (MCP roda **in-process async** via `run_async`).
- `podstack_daemon`/`podstack` bins: `--socket`, `--agent-socket`, `--no-agent`.

## Decisões que os próximos agentes precisam saber

- Defaults seguem D16/D17: `agent.policy = "trusted"`, `agent.exec.enabled = true`,
  `agent.files.enabled = true`, `agent.audit.retentionDays = 30` (diferem da tabela do doc 08).
- `audit` usa `prev_hash`/`hash` e `sha256:<hex>` sobre o registro canônico sem `hash`;
  `cleanup` reancora a cadeia nos registros mantidos (ou apaga o arquivo se todos expirarem).
- O `agent.sock` ainda despacha os mesmos serviços do `control.sock`; política/aprovação/
  auditoria e `agent.hello` serão plugados no caminho do agente.
- O CLI move flags globais (`--json`, `--format`, `--socket`, `--timeout`, `--no-input`) para
  antes do subcomando para conviver com argumentos livres dos stubs.

## Build e testes (limites de hardware: 4 cores, ~11 GiB RAM)

**Nunca** rode `cargo build --workspace` nem compile a GUI sem necessidade. Use:

```bash
export CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0
export CARGO_TARGET_DIR=/home/marcos/Projetos/podstack/target
cargo check -p podstack-protocol -p podstack-core
cargo check -p podstack-podman -p podstack-machines -p podstack-daemon \
  -p podstack-cli -p podstack-mcp -p podstack-agent -p podstack
cargo test -p podstack-protocol -p podstack-core -p podstack-daemon
```

`podstack-gui` é membro do workspace mas fica fora de `default-members`; só compile quando
houver folga (ex.: `cargo check -p podstack-gui -j2`) — o agente de GUI cuida disso.
`Cargo.lock` é versionado. `target/` está no `.gitignore`.
