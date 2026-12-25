# 15 — Validação da integração Rust + GPUI

## Rodada 1 — baseline (HEAD `8cf72e0`)

Resumo histórico (detalhes no commit `72e8e0c`): non-GUI compilava, mas **77/82 testes**
passavam (5 falhas em fixtures de daemon/mcp que ainda esperavam `PODSTACK_NOT_IMPLEMENTED`);
`cargo fmt` falhava em 14 arquivos; clippy `-D warnings` falhava na fundação (4 lints); a CLI
humana panica em todos os comandos (`main.rs` `#[tokio::main]` + `podstack_cli::run` sync com
`block_on`); GUI não compilava (`palette!(Palette, ...)` em `theme/tokens.rs:84`); `agent install`
não aceitava cliente posicional; smoke MCP (69 tools) e agent install com `--client` passavam;
SPDX/hex/permissões/redaction OK.

## Rodada 2 — pós-correções (HEAD `3d44bad`)

> **Data:** 2026-12-25 · **Branch:** `feat/rust-gpui-port` · **Ambiente:** Fedora Linux,
> 4 cores, ~11 GiB RAM (zram 8,6 GiB), Rust/Cargo 1.100.1.
> Comandos sequenciais com `CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0
> CARGO_TARGET_DIR=/home/marcos/Projetos/podstack/target` e `timeout`.
> `git status --short`: apenas `?? target-mcp/` (untracked pré-existente); `Cargo.lock` sem diff.
> Correções cobertas: `92e6306` (B1/B2/B5), `0db8404` (B3 GUI), `3d44bad` (fmt/clippy +
> `process_machine_id` + Cargo.lock).

### Matriz PASS/FAIL

| Etapa | Resultado | Evidência |
|---|---|---|
| 1. Git + `cargo fmt --all -- --check` | **PASS** | exit 0, 0 diffs |
| 2. `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, sem warnings |
| 2b. `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | exit 0: **82 passed / 0 failed** |
| 3. `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` | **PASS** | exit 0, 0 warnings |
| 4. Smoke e2e (daemon + CLI + MCP + agent) | **PASS parcial** | CLI/MCP/agent OK; `agent.sock` autenticado via CLI/MCP falha (ver B6) |
| 5. GUI `cargo check -p podstack-gui` | **PASS** | exit 0 em 6,9 s, 0 erros/0 warnings |
| 5b. GUI `cargo test -p podstack-gui --lib` | **PASS** | exit 0: **37 passed / 0 failed** |
| 6. Consistência (SPDX/hex/perm/redaction/leaks) | **PASS** | ver abaixo |
| 7. `cargo fmt --all -- --check` final | **PASS** | exit 0, 0 diffs |

### Testes por crate (non-GUI + GUI)

| Crate / alvo | Passaram | Falharam | Total | Status |
|---|---:|---:|---:|---|
| `podstack-protocol` (`tests/contract.rs`) | 7 | 0 | 7 | PASS |
| `podstack-core` (`tests/core.rs`) | 7 | 0 | 7 | PASS |
| `podstack-podman` (`tests/engine.rs`) | 11 | 0 | 11 | PASS |
| `podstack-machines` (lib) | 21 | 0 | 21 | PASS |
| `podstack-cli` (`tests/cli.rs`) | 13 | 0 | 13 | PASS |
| `podstack-agent` (`tests/agent.rs`) | 7 | 0 | 7 | PASS |
| `podstack-mcp` (`catalog.rs` 4, `server.rs` 5) | 9 | 0 | 9 | PASS |
| `podstack-daemon` (`agent.rs` 5, `daemon.rs` 2) | 7 | 0 | 7 | PASS |
| `podstack` (bin) | 0 | 0 | 0 | — |
| `podstack-gui` (lib, `--lib`) | 37 | 0 | 37 | PASS |
| **Total** | **119** | **0** | **119** | **PASS** |

### Smoke e2e (resultados)

- **Daemon:** `podstackd --socket <tmp>/control.sock --agent-socket <tmp>/agent.sock` subiu;
  `control.sock`/`agent.sock` `0600` em `XDG_RUNTIME_DIR` `0700`. Derrubado por SIGTERM sem
  deixar processos nossos residuais (o `pgrep` mostrou um daemon `--no-agent` de outro
  experimental, não deste smoke, não tocado).
- **CLI (sem Podman, ponta a ponta):**
  - `podstack system status --json --socket <sock>` → exit 0, envelope `{api:1,ok:true,data}`,
    `state:"ok"`, `engine.reachable:false` com nota atualizada ("alcance do engine não é
    sondado por system.status"), `meta.{daemonApi,durationMs,traceId,truncated,warnings}`.
  - `podstack capabilities --json` → exit 0, **162 comandos** (`totals {R:65,M:76,D:18,P:3}`).
  - `podstack schema --command container.create --json` → exit 0, `id:"container.create"`,
    `rpc:["containers.create"]`.
  - `podstack container list --json` e `podstack --json container exec web -- sh -c id` →
    exit 7 com **erro estruturado** `ok:false`, `error.code:"PODSTACK_ENGINE_UNAVAILABLE"`,
    `exitCode:7`, `details.{rpcCode:-32001,detail,remediation,hint,retryable,traceId}` —
    **sem panic** (flags após `--` são argumentos do comando, por contrato).
- **MCP** (`podstack mcp serve --client claude-code`, NDJSON): exit 0.
  `server/discover` → `protocolVersions:["2026-07-28","2025-11-25","2025-06-18"]`,
  `serverInfo:{name:"podstack",version:"0.1.8"}`, `_meta` com digest `sha256:f879e380…`.
  `tools/list` → **69 tools**, 69 nomes únicos, `inputSchema` e `annotations` em todas, ordem
  determinística do catálogo (`podstack_status … podstack_images_build`). `tools/call`
  `podstack_containers_list` → `isError:true`, `structuredContent.code:"PODSTACK_ENGINE_UNAVAILABLE"`.
- **Agent (posicional):** `podstack agent install claude-code --print` → exit 0, dry-run sem
  arquivos; `install claude-code` → exit 0: token 64 hex `0600` em `tokens/` `0700`, config
  `~/.claude.json` `0600` apontando `PODSTACK_AGENT_TOKEN_FILE` (token não inline, grep=0),
  skill `SKILL.md`/`references/*` `0644` + `scripts/podstack-check.sh` `0755`, manifesto `0600`;
  `doctor --json` → `ok:true` com todos os checks verdes (inclusive `agent_socket`); `uninstall
  claude-code` → exit 0, removeu config/skill/token e manteve `.podstack.bak`.
- **Vazamento de segredos:** com `PODSTACK_AGENT_TOKEN=tok_super_secret_export_LEAK` no
  ambiente, varredura de todos os outputs/erros do smoke, `agent doctor --json`, config e
  audit não encontrou o valor. `kube env --json` (paridade) retorna erro estruturado
  `PODSTACK_METHOD_NOT_FOUND` sem vazar env. Não existem comandos top-level `export`/`profile`
  no catálogo; `container/image/volume/machine/audit export` estão catalogados e cobertos por
  testes unitários de redaction/CLI (13 testes PASS).

### B6 — `agent.sock` autenticado via CLI/MCP retorna PERMISSION_DENIED (dono: cli + daemon/mcp)

Não é regressão desta rodada (era o item "não verificado" da rodada 1), mas é um gap real de
integração documentado: o CLI injeta o token apenas em `_meta.agentToken`
(`crates/podstack-cli/src/rpc.rs:172`), enquanto `crates/podstack-daemon/src/server.rs:421-426`
exige uma conexão com handshake prévio `agent.hello` (sessão por conexão). Resultado ao chamar
`podstack_status`/`podstack_containers_list` via MCP com `PODSTACK_AGENT_TOKEN_FILE` e
`PODSTACK_AGENT_SOCKET`:

```
isError: true, structuredContent.code: "PODSTACK_PERMISSION_DENIED"
("conexão de agente exige agent.hello com token válido")
```

`podstack-mcp/src/exec.rs:240-287` só faz `agent.hello` no caminho de `operations.create`, não
no exec normal da CLI. Sugestão: no cliente RPC do CLI, ao conectar em `agent.sock` com token
disponível, enviar `agent.hello` antes da primeira chamada (reutilizando a conexão), ou aceitar
`_meta.agentToken` autenticado no daemon; manter o token fora de logs. Sem isso o fluxo MCP
com política/aprovação/auditoria não funciona ponta a ponta (audit ficou com 0 linhas).

### Consistência (etapa 6)

- **SPDX:** 100% dos `.rs` em `crates/` com `// SPDX-License-Identifier: GPL-3.0-or-later` na 1ª linha.
- **Design tokens:** nenhum hex literal fora de `crates/podstack-gui/src/theme/`. Os 4
  `Duration::from_*` fora do tema são funcionais (timeout de RPC em `backend/backend.rs:633`,
  relógio/expiração em `app.rs:772,899` e `views/settings.rs:510`), não tokens visuais.
- **Permissões:** sockets `0600` (dir `0700`); token/config/manifesto/audit `0600`; `token_dir`
  `0700`; skill `0644`; script `0755`.
- **Redaction:** nenhum log de daemon/mcp/cli/agent imprime token/senha/`Authorization` (únicas
  ocorrências são caminho do token e rótulo "instalado"); testes de redaction, policy, approval
  e audit verdes.

### Riscos, limitações e próximos passos

1. **Corrigir B6** (handshake `agent.hello` no cliente CLI/MCP ou auth por `_meta.agentToken`)
   e validar MCP autenticado → política → aprovação → auditoria/`audit verify` ponta a ponta.
2. **Validar GUI em runtime** (wayland/X11, render llvmpipe, IME, tema/contraste, tray): nesta
   rodada só `cargo check` (0 warnings) e 37 testes unitários `--lib`; nenhum teste de janela.
3. **Validar engine/machines contra Podman/QEMU reais**: smoke usou socket Podman ausente
   (erro estruturado) e os testes usam fakes; falta exercitar Libpod real, QMP/SSH, snapshots,
   port-forward e virtiofs em host com `/dev/kvm`.
4. **`audit verify` só existe como RPC** (`audit.verify`), não como verbo CLI apesar de D19b
   citar o comando; decidir se vira `podstack audit verify` (owner cli/foundation).
5. **Não verificado:** runtime GUI, Podman/QEMU reais, MCP autenticado e2e via `agent.sock`
   (bloqueado por B6), operações longas duráveis, instalação empacotada RPM/DEB.

## Veredito

Correções de B1–B5 verificadas: non-GUI **82/82 testes, fmt e clippy `-D warnings` limpos**;
GUI **check 0 erros/0 warnings e 37/37 testes**; smoke de daemon/CLI/MCP/agent e varredura de
segredos OK. Único bloqueador funcional remanescente à integração agêntica é **B6**
(`agent.sock` autenticado via CLI/MCP), já fora do escopo declarado desta rodada. Aprovado para
integração com B6 e a validação em runtime/Podman real como próximos passos.
