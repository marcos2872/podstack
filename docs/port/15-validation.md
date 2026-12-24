# 15 — Validação da integração Rust + GPUI

> **Data:** 2026-12-24 · **Branch:** `feat/rust-gpui-port` · **HEAD:** `8cf72e0`
> (merges de engine, machines, cli, mcp e gui sobre a fundação).
> **Ambiente:** Fedora Linux, 4 cores, ~11 GiB RAM (zram 8,6 GiB), Rust/Cargo 1.100.1.
> Todos os comandos rodaram com `CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0
> CARGO_TARGET_DIR=/home/marcos/Projetos/podstack/target`; builds sequenciais.
> `git status --short`: apenas `?? target-mcp/` (untracked pré-existente). `Cargo.lock` foi
> atualizado pelo cargo (+19 pacotes da GUI/engine; 260 inserções, 2 remoções).

## Resumo PASS/FAIL/SKIP

| Etapa | Resultado | Evidência |
|---|---|---|
| 1. Git + `cargo fmt --all -- --check` | **FAIL** (formatação) | exit 1; ~115 diffs em 14 arquivos (mcp/agent/daemon/core/main) |
| 2. `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0 em 22,4 s, sem warnings |
| 2b. `cargo test --workspace --exclude podstack-gui --no-fail-fast` | **FAIL** (5 testes) | 77 passed / 5 failed / 82 total |
| 3. `cargo clippy ... -- -D warnings` | **FAIL** (não bloqueante) | 4 erros em `podstack-protocol`/`podstack-core`; 20+ warnings em outras crates |
| 4. Smoke e2e (daemon + CLI + MCP + agent) | **FAIL parcial** | daemon/MCP/agent OK; CLI humana panica; `--print` posicional rejeitado |
| 5. GUI `cargo check -p podstack-gui` | **FAIL** (compilação) | 1 erro de macro em `theme/tokens.rs:84`; testes GUI SKIP |
| 6. Consistência (SPDX/hex/permissões/redaction) | **PASS** com ressalvas | SPDX 100% dos `.rs`; sem hex fora de `theme/`; 0600/0700 OK |

### Testes por crate (non-GUI)

| Crate / alvo | Passaram | Falharam | Total | Status |
|---|---:|---:|---:|---|
| `podstack-protocol` (`tests/contract.rs`) | 7 | 0 | 7 | PASS |
| `podstack-core` (`tests/core.rs`) | 7 | 0 | 7 | PASS |
| `podstack-podman` (`tests/engine.rs`) | 11 | 0 | 11 | PASS |
| `podstack-machines` (lib) | 21 | 0 | 21 | PASS |
| `podstack-cli` (`tests/cli.rs`) | 13 | 0 | 13 | PASS |
| `podstack-agent` (`tests/agent.rs`) | 7 | 0 | 7 | PASS |
| `podstack-mcp` (`catalog.rs` 4, `server.rs` 4/1) | 8 | 1 | 9 | FAIL |
| `podstack-daemon` (`agent.rs` 2/3, `daemon.rs` 1/1) | 3 | 4 | 7 | FAIL |
| `podstack` (bin) | 0 | 0 | 0 | — |
| **Total** | **77** | **5** | **82** | **FAIL** |

## Falhas detalhadas (com dono sugerido)

### B1 — CLI humana panica em TODOS os comandos (bloqueador; dono: cli/foundation)
`crates/podstack/src/main.rs:159-166` usa `#[tokio::main]` e chama `podstack_cli::run` (síncrono);
`crates/podstack-cli/src/lib.rs:135-146` cria runtime próprio e chama `runtime.block_on(...)`:

```
thread 'main' panicked at crates/podstack-cli/src/lib.rs:146:13:
Cannot start a runtime from within a runtime.
```

Reprodução: `podstack system status --json --socket <sock>`, `podstack capabilities --json`,
`podstack schema --command container.create --json` → todos exit 101 e stdout vazio.
Sugestão: chamar `podstack_cli::run_async(args, &mut StdIo).await` no ramo CLI do `main`
(ou tornar `main` síncrono). O MCP não é afetado (usa `run_async` direto).

### B2 — Testes da fundação ainda esperam stubs `NOT_IMPLEMENTED` (dono: foundation + engine/daemon/mcp)
- `crates/podstack-daemon/tests/agent.rs:189` (`agent_hello_token_and_socket_isolation`),
  `:281` (`policy_matrix_readonly_trusted_class4_and_gates`),
  `:303`/`:308` (`destructive_approval_flow_session_deny_and_redaction`):
  `containers.list` hoje responde `PODSTACK_ENGINE_UNAVAILABLE` (socket Podman ausente),
  não `PODSTACK_NOT_IMPLEMENTED` (asserção em `:128`).
- `crates/podstack-daemon/tests/daemon.rs:146` (`control_socket_serves_system_and_stub_errors`):
  `containers.list` devolve `PODSTACK_ENGINE_UNAVAILABLE`; `machines.list` (linha 152) também
  deixou de ser stub (não chegou a rodar por causa do primeiro panic).
- `crates/podstack-mcp/tests/server.rs:167` (`tools_call_validation_unknown_tool_and_stub_error`):
  espera `PODSTACK_NOT_IMPLEMENTED`, recebe `PODSTACK_DAEMON_UNAVAILABLE` (CLI real tenta o
  socket default inexistente neste teste hermético).
Sugestão: atualizar fixtures para apontar `PODSTACK_PODMAN_SOCKET` a um mock (ou aceitar
`ENGINE_UNAVAILABLE`/`DAEMON_UNAVAILABLE` como erro de domínio), mantendo as asserções de
política/aprovação/auditoria. Sem isso, a cobertura de política/auditoria do daemon está cega.

### B3 — GUI não compila: invocação da macro `palette!` (bloqueador; dono: gui)
`crates/podstack-gui/src/theme/tokens.rs:84`:

```rust
palette!(Palette,
    bg_canvas: 0x0E1116 => 0xF2F4F8, ...
```

A macro em `:72-82` espera `$($name:ident: ...)`, então `Palette,` não casa (`no rules expected ','`
em `tokens.rs:84:17`; esperado `:` em `tokens.rs:73:19`). Corrigir removing o argumento `Palette,`
da chamada (ou ajustando o padrão da macro). Erros subsequentes de compilação podem estar
mascarados; `cargo test -p podstack-gui --lib` não pôde ser executado (SKIP). Há 37 `#[test]`/
`#[gpui::test]` no fonte da GUI.

### B4 — Formatação (`cargo fmt`) e clippy (não bloqueante funcional; dono: foundation + crates)
`cargo fmt --check` falha em 14 arquivos; maiores: `podstack-mcp/src/catalog.rs` (34 diffs),
`podstack-agent/tests/agent.rs` (16), `podstack-agent/src/lib.rs` (15), `podstack-mcp/tests/catalog.rs`
(9), `podstack-daemon/tests/agent.rs` (9), `podstack-daemon/src/agent.rs` (9).
`clippy -D warnings` para na fundação:
`podstack-protocol/src/service.rs:23` (type_complexity),
`podstack-core/src/capabilities.rs:132` (`contains`), `src/policy.rs:100` (`if_same_then_else`),
`src/redact.rs:82` (`let_and_return`). Sem `-D`, o workspace gera ~30 warnings
(`podstack-agent/src/lib.rs` 7, `machines` 6, `podman` 6, `core` 3, `daemon` 2, testes).

### B5 — `podstack agent install claude-code` (invocação posicional; dono: cli/foundation)
O checklist pede `agent install claude-code --print`; o parser (`crates/podstack/src/main.rs:66-108`)
só aceita `--client claude-code` e retorna exit 2 `argumento desconhecido 'claude-code'`.
Com `--client claude-code`, `--print`, `install`, `doctor --json` e `uninstall` funcionaram.

## Smoke e2e (resultados)

- **Daemon:** `podstackd --socket <tmp>/control.sock --agent-socket <tmp>/agent.sock` subiu,
  criou `control.sock` e `agent.sock` `0600` em dir `0700`. RPC direto via socket Python
  (contornando B1): `system.hello` OK (`apiVersion:1`, `mode:rootless`), `system.status` OK
  (`state:"ok"`, `engine.reachable:false`), `system.capabilities` OK (lista de métodos inclui
  `containers.list`/`machines.list`), `containers.list` → erro `-32001` estruturado
  (`PODSTACK_ENGINE_UNAVAILABLE`, com `detail`/`remediation`/`retryable`).
  Observação: `system.status` ainda descreve o engine como "stub: backend Libpod a implementar".
- **CLI:** `system status --json`, `capabilities --json` e `schema --command container.create
  --json` falharam por B1 (panic, exit 101). O catálogo local e o schema só puderam ser
  verificados pelos testes da crate (13 testes PASS) e pelo MCP.
- **MCP** (`podstack mcp serve --client claude-code`, NDJSON): exit 0, 4 respostas.
  `server/discover` → `protocolVersions:["2026-07-28","2025-11-25","2025-06-18"]`,
  `serverInfo:{name:"podstack",version:"0.1.8"}`, `_meta` com `podstack/capabilitiesDigest`
  `sha256:f879e380…`, `execMode:"in-process"`. `tools/list` → **69 tools**, 69 nomes únicos,
  `inputSchema` e `annotations` presentes em todas; ordem determinística do catálogo
  (`podstack_status … podstack_images_build`), não alfabética (esperado pelo doc 13).
  `tools/call` `podstack_containers_list` → `isError:true`,
  `structuredContent:{code:"PODSTACK_ENGINE_UNAVAILABLE",message,detail,remediation,retryable}`;
  `podstack_containers_remove` com `targets` string → `isError:true`, `PODSTACK_INVALID_PARAMS`.
  Estrutura de erro coerente e sem segredos no stderr.
- **Agent (`--client claude-code`):** `--print` não criou arquivos; `install` criou token
  de 64 hex (`0600`) em `tokens/` (`0700`), `~/.claude.json` (`0600`) apontando
  `PODSTACK_AGENT_TOKEN_FILE` (token nunca inline), skill em
  `~/.claude/skills/podstack/{SKILL.md,references/*.md,scripts/podstack-check.sh}` (script `0755`),
  manifesto `installed.json` (`0600`); `doctor --json` ok (só `agent_socket` warn sem daemon);
  `uninstall` removeu config/skill/token e deixou `.podstack.bak`. `status --json` coerente.
- Derrubada do daemon por SIGTERM e limpeza de temporários: sem processos `podstack` residuais.

## Consistência (etapa 6)

- **SPDX:** 100% dos `.rs` em `crates/` começam com `// SPDX-License-Identifier: GPL-3.0-or-later`.
- **Design tokens:** nenhum hex literal fora de `crates/podstack-gui/src/theme/`. Ocorrências de
  `Duration::from_*` fora do tema são funcionais (timeouts de RPC, timer de relógio e
  `elapsed() < 1500ms` em settings), não tokens visuais — aceitável, documentar se virar regra.
- **Permissões:** token/manifesto/config/audit `0600`, `token_dir` e `agent` `0700`, skill `0644`,
  script `0755`; sockets `0600`. Audit JSONL criado `0600`.
- **Redaction:** nenhum `tracing!`/`println!`/`eprintln!` em daemon/mcp imprime token/senha/
  `Authorization`; testes `redact_keys_and_strings` e `redaction_inspect_errors...` passaram;
  auditoria do fluxo de agente não pôde ser validada ponta a ponta por B2.

## Riscos, limitações e próximos passos priorizados

1. **Corrigir B1 (CLI panic)** — bloqueia toda a CLI humana e o uso real do porte; dono cli/foundation.
2. **Corrigir B3 (macro da GUI)** e rodar `cargo check -p podstack-gui` + `cargo test -p podstack-gui --lib`.
3. **Corrigir B2 (fixtures de daemon/mcp)** para restaurar a cobertura de política, aprovação,
   auditoria e redaction; revisar se `system.status` deve parar de dizer "engine stub".
4. **Rodar `cargo fmt --all`** e limpar os 4 lints bloqueantes de clippy na fundação.
5. **Aceitar `--client` posicional ou ajustar o doc/checklist** (B5); decidir se o helper
   `agent install claude-code` deve funcionar sem `--client`.
6. **Não verificado:** GUI em runtime (render/wayland/x11/IME/tema), integração real com Podman/
   QEMU (sem sockets/daemons no host de validação), fluxo MCP autenticado ponta a ponta via
   `agent.sock` (token + aprovação + auditoria) e persistência de operações longas.
