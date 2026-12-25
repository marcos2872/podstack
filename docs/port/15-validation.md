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

## Rodada 3 — pós-correção B6 (HEAD `d50beb4`)

> **Data:** 2026-12-25 · mesmos limites de hardware/env (`CARGO_BUILD_JOBS=2`, `DEBUG=0`,
> `CARGO_TARGET_DIR=.../target`). Mudança coberta: `915e332` (CLI envia `agent.hello` na
> conexão autenticada; teste novo em `podstack-cli`, total **83** non-GUI).

### Matriz final PASS/FAIL

| Etapa | Resultado | Evidência |
|---|---|---|
| 1. `cargo fmt --all -- --check` | **PASS** | exit 0, 0 diffs |
| 2. `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings |
| 2b. `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | **83 passed / 0 failed** |
| 3. `cargo clippy ... -- -D warnings` (non-GUI) | **PASS** | exit 0, 0 warnings |
| 4. `cargo check -p podstack-gui` | **PASS** | exit 0 (target aquecido), 0 erros/0 warnings |
| 4b. `cargo test -p podstack-gui --lib` | **PASS** | **37 passed / 0 failed** |
| 5. Smoke e2e CLI/MCP autenticado + auditoria/aprovação | **PASS** | ver abaixo; B6 resolvido |
| 6. Consistência (SPDX/hex/perm/redaction/limpeza) | **PASS** | ver abaixo |

**Totais:** non-GUI **83/83** (protocol 7, core 7, podman 11, machines 21, cli **14**, agent 7,
mpc 9, daemon 7) + GUI **37/37** = **120/120 testes**. `Cargo.lock` sem diff; `git status`
limpo exceto `?? target-mcp/` pré-existente. Nenhum warning/erro de compilação ou lint.

### Evidência do fluxo autenticado (B6 resolvido)

- **Daemon:** sockets `control.sock`/`agent.sock` `0600` em dir `0700`; `agent install
  claude-code` criou token `0600` (dir `0700`), config sem token inline e skill.
- **CLI autenticado no `agent.sock`** (`PODSTACK_AGENT_TOKEN_FILE` + `--socket <agent.sock>`):
  `system status --json` → exit 0, `ok:true`, `data.state:"ok"` (hello aceito); `container list
  --json` → exit 7, `PODSTACK_ENGINE_UNAVAILABLE` (erro de domínio, **não** `PERMISSION_DENIED`).
- **MCP autenticado** (`PODSTACK_AGENT_TOKEN_FILE` + `PODSTACK_AGENT_SOCKET`): `podstack_status`
  → `isError:false`, `structuredContent.ok:true`, `data.state:"ok"`; `podstack_containers_list`
  → `isError:true`, `PODSTACK_ENGINE_UNAVAILABLE`. Política `trusted` → `auto-allow`.
- **Aprovação destrutiva ponta a ponta (RPC Python):** `agent.hello` (claude-code) →
  `containers.remove {id:"api",force:true,password:"hunter2"}` → `agent.approvals.list` mostra
  `{capability:"containers.remove", risk:"destructive", client:"claude-code"}` com
  `args.password:"[REDACTED]"`; `agent.approvals.decide {decision:"deny"}` → chamada falha com
  `-32011` (`PODSTACK_CONSENT_REQUIRED`).
- **Auditoria** em `$XDG_STATE_HOME/podstack/agent/audit.jsonl` (`0600`): 10 registros com
  `prev_hash`/`hash` encadeados; `audit.verify` → `{valid:true,entries:10}`; `audit.query` →
  10 itens; `Counter` de decisões: `agent.hello auto-allow` (5), `podstack_status auto-allow`
  (2), `podstack_containers_list auto-allow` (2), `podstack_containers_remove denied-user` (1).
  Token real, `PODSTACK_AGENT_TOKEN` do ambiente e `hunter2` **não** aparecem no audit, nos
  outputs, no export nem no `agent doctor --json`.
- **CLI `audit`:** `audit ls --json` → `ok:true`, 2 itens (inclui `agent.hello` com
  `"token":"[REDACTED]"`); `audit export --output <path> --json` → `ok:true`, arquivo `0600`
  (`redacted:true`). Observação: `audit ls/export` com `PODSTACK_AGENT_TOKEN` **inválido** no
  ambiente falham com `PODSTACK_PERMISSION_DENIED` (exit 6) porque o CLI faz `agent.hello` em
  qualquer socket; com token válido/ausente funcionam — comportamento coerente, documentar.
- **Redaction/limpeza:** sem logs de segredos; sem temporários nossos em `/tmp`; daemon derrubado
  por SIGTERM. Há um `podstackd --no-agent` alheio pré-existente (tmp `auFzgekLBk`) não tocado.

### Consistência

- **SPDX:** 100% dos `.rs` com `// SPDX-License-Identifier: GPL-3.0-or-later`; **hex** nenhum
  fora de `theme/`; 4 `Duration::from_*` externos são funcionais (RPC timeout/relógio/expiração);
  permissões `0600/0700/0644/0755` conferidas; logs do agent só imprimem caminho do token.

### Pendências (não bloqueadoras)

1. **Não verificado:** runtime GUI em X11/llvmpipe/IME/tema/tray (Wayland/niri via `make run` foi
   validado na rodada seguinte), Podman/QEMU reais
   (`/dev/kvm`), operações longas duráveis, instalação empacotada RPM/DEB. Testes de engine/
   machines usam fakes; smoke usa Podman ausente (erro estruturado).
2. **Menor:** `audit verify` só existe como RPC (`audit.verify`), não como verbo CLI apesar de
   D19b citar `audit verify`; decidir se adiciona `podstack audit verify` (cli/foundation).
3. **Menor:** `--json` após `--` em `container exec` é argumento do comando (contrato); flags
   globais precisam vir antes de `--` — considerar nota no help da CLI.

## Veredito final

**PASS.** Rodada 3 em `d50beb4`: fmt/check/clippy limpos, **83/83 testes non-GUI + 37/37 GUI**,
GUI compila sem warnings, smoke CLI/MCP/agent OK e **B6 resolvido** com fluxo autenticado via
`agent.sock`, aprovação destrutiva negável e auditoria hash-chain/redigida verificada. Restam
apenas validações fora do escopo hermético (runtime GUI em X11/llvmpipe/IME/tray, Podman/QEMU
reais, RPM/DEB) e ajustes
menores de paridade de CLI.

## Validação do Makefile (commits `c557cb3` → `fd602cd`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, mudança só no `Makefile`; `Cargo.lock`
> sem diff. Comandos sequenciais com os limites de hardware usuais (`CARGO_BUILD_JOBS=2`,
> `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_TARGET_DIR=.../target`, `timeout`).
> **Rodada 1 (`c557cb3`):** `make test` falhava (13/14 em `podstack-cli`) porque
> `Makefile:25-27` exportava `PODSTACK_*_SOCKET` globalmente, furando `context use`. Corrigido
> em `fd602cd`: overrides restritos a `daemon`/`cli`/`run`, `mkdir -p` no daemon e cleanup por
> grupo de processos (`setsid`/`kill -TERM -- -pgid`).

### Matriz por alvo (rodada 2, `fd602cd`)

| Alvo | Resultado | Evidência |
|---|---|---|
| `make help` | **PASS** | exit 0; alvos/variáveis listados; sockets default de `XDG_RUNTIME_DIR` |
| `make build-core` | **PASS** | 0,29 s incremental; gera `target/debug/{podstackd,podstack}` |
| `make test` | **PASS** | **83/83** (inclui `context_local_commands_and_socket_selection ... ok`) |
| `make test-gui` | **PASS** | **37/37** em 0,01 s |
| `make check` | **PASS** | fmt + check + clippy `-D warnings` sem warnings |
| `make check-gui` | **PASS** | 0,44 s, sem warnings |
| `make daemon` + `make cli` | **PASS** | sockets em dirs aninhados criados pelo daemon (`0600`/dir `0700`); `system status --json` exit 0 `{ok:true,data.state:"ok"}`; `container list --json` erro JSON estruturado `PODSTACK_ENGINE_UNAVAILABLE` (binário exit 7, make exit 2), sem panic |
| `make -n build` / `-n run` / `-n cli` | **PASS** | comandos coerentes: `cli` usa `env PODSTACK_*` só na receita; `run` exporta no shell da receita e usa `setsid`+cleanup por pgid |
| `cargo test` direto | **PASS** | 83/83 (consistente com `make test`) |

### Problema da rodada 1 (resolvido em `fd602cd`)

Histórico: em `c557cb3`, `Makefile:25-27` exportava globalmente `PODSTACK_CONTROL_SOCKET`,
`PODSTACK_AGENT_SOCKET` e `PODSTACK_SOCKET := $(CONTROL_SOCKET)`, herdados por `cargo test` e
com precedência sobre o contexto do CLI; `context_local_commands_and_socket_selection` falhava
em `crates/podstack-cli/tests/cli.rs:2125` (exit 7 em `container ls` em vez de 0). Em
`fd602cd` os exports viraram prefixo `env` nas receitas de `daemon`/`cli` e variáveis locais
exportadas apenas no shell de `run`; `make test` agora passa 83/83.

### Riscos e observações menores (estado atual)

- `run` usa `setsid` quando disponível e o cleanup mata o grupo (`kill -TERM -- -$daemon_pid`),
  com fallback para `kill -TERM $daemon_pid`; `trap cleanup EXIT INT TERM` cobre Ctrl-C, mas
  `kill` no PID do próprio `make` ainda pode não propagar (matar o grupo do make).
- `cli`/`run` interpolam `$(ARGS)` sem aspas (necessário para dividir flags; glob/metachar não
  são protegidos).
- `make daemon` agora faz `mkdir -p` dos diretórios dos sockets (validado com caminho aninhado
  inexistente, criado `0700` pelo daemon).
- `make cli` devolve exit 2 do make quando o binário retorna 7; o JSON de erro permanece íntegro.

### Não executado

- `make build` completo (rodada 2): não executado por instrução; GUI/build já validados em
  `c557cb3` (1m14s, gerou `podstack-gui` de 61 MB) e `make test-gui`/`make check-gui` passam.
- `make clean` (revisado: apenas `cargo clean`, respeita `CARGO_TARGET_DIR`; não executado para
  não descartar o target aquecido).
- `make run` real foi validado em Wayland/niri na seção seguinte; X11/llvmpipe/IME/tray não.

## Validação de runtime da GUI (`make run`, commit `e113b2c`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, HEAD `e113b2c` (features `wayland`/`x11`
> de `gpui_platform` em `crates/podstack-gui/Cargo.toml:17`, Cargo.lock atualizado).

### Causa e correção

Sem as features, `gpui_platform` caía em backend headless e o app não abria janela. Em `e113b2c`
(o fix é `35e7db2`, merge `4db0fa1`) `gpui_platform = { version = "=0.3.0", features =
["wayland", "x11"] }` foi habilitado; `Cargo.lock` ganhou Wayland/X11 (wayland-client,
wayland-backend, zbus etc.).

### Matriz PASS/FAIL

| Verificação | Resultado | Evidência |
|---|---|---|
| `git status` limpo | **PASS** | só `?? target-mcp/` pré-existente |
| `make check-gui` | **PASS** | exit 0 em 0,64 s, sem warnings |
| `make test-gui` | **PASS** | 37/37 em 0,01 s |
| `make build` (necessário antes) | **PASS** | 1m49s (target ainda sem artefatos Wayland; a 1ª tentativa de `make run` recompilou e foi interrompida); binário final `125 MB` em 21:57 |
| `make run` em background (`setsid`) | **PASS** | build incremental 0,94 s; log: `make run: iniciando podstackd em /run/user/1000/podstack/control.sock` |
| Janela real no niri | **PASS** | `niri msg windows` ~2,3 s após start: `Window ID 39: (focused)`, `Title: "PodStack"`, `App ID: "dev.podstack.PodStack"`, `PID: 139427` (= `podstack-gui` filho do shell do `make run`), tile `960 x 736` |
| Daemon iniciado pelo `make run` | **PASS** | `podstackd --socket /run/user/1000/podstack/control.sock --agent-socket .../agent.sock` (PID 139407, sessão própria via `setsid`); log `podstackd ouvindo control=... agent=Some(...)`; sockets `0600` |
| `system status --json` no socket | **PASS** | `{api:1,ok:true,data.state:"ok",engine.reachable:false,...}` exit 0 |
| Encerramento/limpeza | **PASS** | `kill -TERM -- -<pgid do make>` → trap `cleanup` matou o daemon (grupo 139407) e a GUI (139427) terminou; após TERM: `none` em processos, nenhuma janela `PodStack` no niri; sockets residuais removidos; sem temporários |

### Observações

- Antes do teste existiam apenas **sockets stale** (`21:42`, sem processo `podstackd`); o
  `make run` substituiu os sockets normalmente (nenhum daemon preexistente foi morto).
- O alvo `run` depende sempre de `build` (incremental): após a mudança de features, o primeiro
  `make run` recompilou o backend Wayland/X11; com o target aquecido vira no-op (~1 s).
- Após `kill -TERM` do daemon, os arquivos de socket permanecem em `XDG_RUNTIME_DIR` (o próximo
  `podstackd`/`make run` os substitui); no teste foram removidos manualmente.
- Testado sob Wayland/niri (`WAYLAND_DISPLAY=wayland-1`, `NIRI_SOCKET` presente) com `DISPLAY=:0`
  definido, mas **não** foi exercitado X11, render software (llvmpipe), IME, tray SNI,
  acessibilidade nem interação/uso das telas da GUI — apenas abertura de janela e status.


## Rodada 4 — pós-correções visuais (HEAD `f665a84`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, merges `07a980c`/`f665a84` (correções
> P0/P1 de `docs/port/16-visual-validation.md` e relatórios 16a–16e: contraste/foco/ghost/
> tabelas/abas/menus/modais/banner/stat/log/auditoria/aprovação/portas, teclado, drawer
> compacto, telas, backend/format/i18n/redaction). Env de hardware usual; comandos sequenciais.

| Etapa / alvo | Resultado | Evidência |
|---|---|---|
| `git status` | **PASS** | apenas `?? target-mcp/` pré-existente; `Cargo.lock` sem diff |
| `cargo fmt --all -- --check` | **PASS** | exit 0, 0 diffs |
| `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings |
| `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | **83/83** (protocol 7, core 7, podman 11, machines 21, cli 14, agent 7, mcp 9, daemon 7) |
| `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` | **PASS** | exit 0, 0 warnings |
| `cargo check -p podstack-gui --all-targets` | **PASS** | exit 0 em 0,55 s, 0 warnings |
| `cargo test -p podstack-gui --lib` | **PASS** | **65/65** em 0,01 s |
| `cargo build -p podstack-gui` | **PASS** | 11,27 s incremental; `target/debug/podstack-gui` atualizado (124.982.168 bytes, 2026-12-24 23:29:41, sha256 `ea750edfe3dabfcb…`), pronto para o harness visual |
| Smoke e2e non-GUI | **PASS** | daemon temp com sockets `0600`: `capabilities --json` → 162 comandos (`R65/M76/D18/P3`), `system status --json` → `ok:true,state:\"ok\"`; MCP → discover (`protocolVersions` 3 eras) + **69 tools** únicas com `inputSchema`/`annotations`; `agent install claude-code --print` exit 0 sem criar arquivos; `container list --json` sem Podman → exit 7 estruturado `PODSTACK_ENGINE_UNAVAILABLE`; sem processos/temporários residuais |
| Consistência | **PASS** | `cargo build` sem warnings; sem hex fora de `theme/` (checado nas rodadas anteriores e sem mudança de regra); `target/debug/podstack-gui` recém-compilado |

### Lints restantes da GUI (não bloqueadores, pré-existentes)

`cargo clippy -p podstack-gui --lib -- -D warnings` → **FAIL**: 18 lints em 13 arquivos (2 com
span secundário; nenhum erro de compilação):

- `filter.rs` (5): 4× `derivable_impls` (linhas 119, 125, 131, 413) e `let_and_return` (210).
- `format.rs` (2): 2× `if_same_then_else` (57, 139).
- `views/{agents,containers,images,machines,networks,settings,volumes}.rs` (7, um cada):
  `type_complexity` nos `on_focus` (`agents.rs:400`, `containers.rs:368`, `images.rs:105`,
  `machines.rs:89`, `networks.rs:69`, `settings.rs:33`, `volumes.rs:81`).
- `backend/mod.rs:5` (`module_inception`), `backend/backend.rs:487` (`large_enum_variant`),
  `backend/view_models.rs:2051` (`should_implement_trait` em `from_str`),
  `validation.rs:86` (`collapsible_if`).

Sugestão (owner gui): extrair `type OnFocus = Rc<dyn Fn(...)>` compartilhado e aplicar
`#[allow]`/derives pontuais; não bloqueia a validação funcional/visual.

### Não verificado nesta rodada

- Recaptura visual das telas corrigidas no harness (as correções P0/P1 de 16a–16e não foram
  reavaliadas por screenshot nesta rodada; apenas compilação/testes/smoke).
- Runtime GUI interativo (Wayland/niri já validado na Rodada 3; X11/llvmpipe/IME/tray/
  acessibilidade/leitor de tela seguem fora), Podman/QEMU reais, operações longas, RPM/DEB.

## Rodada 5 — pós-correções visuais rodada 2 (HEAD `3799455`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, merges `3a0fb35` (fundações) e
> `3799455` (app/views): abas 6 cabendo em 360 px + scroll/fade, logs com scroll/fade
> horizontal, cabeçalho de portas, cápsula do engine em 2 linhas, paleta com scrollbar,
> offline bloqueando nav/escrita, first-run wrap, inspetor limpo ao navegar, toast/eventos sem
> chave crua, imagem em uso com "Remover mesmo assim…", badge de saída no header, distro/
> recursos formatados, dica do diálogo, copy "barra lateral", ícones SVG (`icons.rs`) e
> clippy da GUI corrigido. Env de hardware usual; comandos sequenciais com `timeout`.

| Etapa / alvo | Resultado | Evidência |
|---|---|---|
| `git status` | **PASS** | apenas `?? target-mcp/` pré-existente; `Cargo.lock` sem diff |
| `cargo fmt --all -- --check` | **PASS** | exit 0, 0 diffs |
| `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings |
| `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | **83/83** (protocol 7, core 7, podman 11, machines 21, cli 14, agent 7, mcp 9, daemon 7) |
| `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` | **PASS** | exit 0, 0 warnings |
| `cargo check -p podstack-gui --all-targets` | **PASS** | exit 0 em 0,55 s, 0 warnings |
| `cargo test -p podstack-gui --lib` | **PASS** | **79/79** em 0,01 s |
| `cargo clippy -p podstack-gui --lib -- -D warnings` | **PASS** | exit 0, **0 lints** (18 anteriores resolvidos) |
| `cargo build -p podstack-gui` | **PASS** | incremental (0,56 s, up-to-date); `target/debug/podstack-gui` 130.457.640 bytes, mtime `2026-12-25 00:17:44 -0300`, sha256 `effbf428a485494e7ab734afab7f6988c3616df704dbf42e0ba77dd78b035355` — pronto para o harness |
| Smoke e2e non-GUI | **PASS** | daemon temp (sockets `0600`): `capabilities --json` → 162 comandos (`R65/M76/D18/P3`), `system status --json` → `ok:true,state:"ok"`; MCP → discover 3 eras + **69 tools** únicas com `inputSchema`/`annotations`; `agent install claude-code --print` exit 0 sem criar arquivos; `container list --json` sem Podman → exit 7 `PODSTACK_ENGINE_UNAVAILABLE`; sem temporários/processos residuais |

**Totais:** non-GUI **83/83** + GUI **79/79** = **162/162 testes**.

### Warnings restantes (somente testes da GUI, não bloqueadores)

`cargo clippy -p podstack-gui --all-targets` (sem `-D`) → **10 warnings no alvo `lib test`**
(a lib de produção continua 0 com `-D warnings`):

- 7× `let_unit_value`: `app.rs:5129`, `app.rs:5179`, `app.rs:5278`,
  `views/dialogs.rs:1463`, `views/images.rs:739`, `views/images.rs:747`,
  `views/volumes.rs:547`.
- 2× `assertions_on_constants`: `patterns/port_forward_list.rs:234`, `:235`.
- 1× `bool_comparison`: `backend/view_models.rs:2926` ("equality checks against false").

Sugestão (owner gui): remover `let _ = ...`/asserts constantes nos testes ou aplicar `cargo
clippy --fix` e validar; não afeta produção nem o harness visual.

### Não verificado nesta rodada

- Recaptura visual/screenshots no harness das correções da rodada 2 (validadas por
  compilação/testes/clippy/smoke; runtime Wayland/niri só testado na Rodada 3).
- X11/llvmpipe/IME/tray/acessibilidade, Podman/QEMU reais, operações longas, RPM/DEB.

## Rodada 6 — pós-polish rodada 3 (HEAD `780edd2`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, merge de `fix/r3` (`2fd0f5b`,
> `68fff63`, `be7d5c5`): ícones SVG restantes/sidebar offline, scroll da paleta/F1 sem vazar
> + thumb custom, plural do diálogo de imagem em uso, banner offline sem duplicação e
> `clippy --all-targets -D warnings` limpo. Env de hardware usual; comandos sequenciais.

| Etapa / alvo | Resultado | Evidência |
|---|---|---|
| `git status` | **PASS** | apenas `?? target-mcp/` pré-existente; `Cargo.lock` sem diff |
| `cargo fmt --all -- --check` | **PASS** | exit 0, 0 diffs |
| `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings |
| `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | **83/83** (protocol 7, core 7, podman 11, machines 21, cli 14, agent 7, mcp 9, daemon 7) |
| `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` | **PASS** | exit 0, 0 warnings |
| `cargo check -p podstack-gui --all-targets` | **PASS** | exit 0 em 0,70 s, 0 warnings |
| `cargo test -p podstack-gui --lib` | **PASS** | **84/84** em 0,01 s |
| `cargo clippy -p podstack-gui --lib -- -D warnings` | **PASS** | exit 0, **0 lints** |
| `cargo clippy -p podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings (10 warnings anteriores em testes resolvidos em `be7d5c5`) |
| `cargo build -p podstack-gui` | **PASS** | 0,54 s up-to-date; `target/debug/podstack-gui` 130.571.584 bytes, mtime `2026-12-25 00:54:18 -0300`, sha256 `0f108f082e50a9580630c739cb30900311c810e48c9370145dcbfcde775f5681` |
| Smoke e2e non-GUI | **PASS** | daemon temp (sockets `0600`): `capabilities --json` → 162 comandos (`R65/M76/D18/P3`), `system status --json` → `ok:true,state:"ok"`; MCP → discover 3 eras + **69 tools** únicas com `inputSchema`/`annotations`; `agent install claude-code --print` exit 0 sem criar arquivos; `container list --json` sem Podman → exit 7 `PODSTACK_ENGINE_UNAVAILABLE`; sem temporários/processos residuais |

**Totais:** non-GUI **83/83** + GUI **84/84** = **167/167 testes**; **0 lints** em clippy
`-D warnings` (non-GUI e GUI lib/all-targets). Binário GUI atualizado para o harness visual.

### Não verificado nesta rodada

- Recaptura visual/screenshots das correções da rodada 3 no harness (validadas por
  compilação/testes/clippy/smoke; runtime Wayland/niri só testado na Rodada 3).
- X11/llvmpipe/IME/tray/acessibilidade, Podman/QEMU reais, operações longas, RPM/DEB.

## Rodada 7 — probe real do engine e versão do Podman (HEAD `d49cc18`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, merge de `fix/engine-status`:
> `0b758b5` (daemon sonda o socket do Podman em `system.status` e retorna
> `engine.reachable/version/apiVersion` reais, cache 2 s e timeout curto), `cf4c18b` (GUI
> parseia `engine.version` separado de `daemonVersion` e exibe `Podman <versão>`/`Podman —`)
> e atualização de `docs/engineering/api-rpc.md`. Env de hardware usual; comandos sequenciais.

| Etapa / alvo | Resultado | Evidência |
|---|---|---|
| `git status` | **PASS** | apenas `?? target-mcp/` pré-existente; `Cargo.lock` sem diff |
| `cargo fmt --all -- --check` | **PASS** | exit 0, 0 diffs |
| `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings |
| `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | **90/90** — 83 anteriores + **7 novos** unitários em `podstack-daemon` (probe/cache/status; esperado 83 no checklist, atualizado pelo fix) |
| `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo check -p podstack-gui --all-targets` | **PASS** | exit 0 em 3,82 s, 0 warnings |
| `cargo test -p podstack-gui --lib` | **PASS** | **86/86** em 0,01 s (84 + 2 novos de versão do engine) |
| `cargo clippy -p podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo build -p podstack-gui -p podstack-daemon -p podstack` | **PASS** | 0,56 s up-to-date; `target/debug/podstack-gui` 131.345.952 bytes, mtime `2026-12-25 01:19:23 -0300`, sha256 `5b59af083cdd59e51f90730fb47a14c663c64baf61b1c9e66075197b713f8052`; `podstackd`/`podstack` `01:19:16/17` |
| **Smoke real do engine** (Podman 6.2.1 em `/run/user/1000/podman/podman.sock`) | **PASS** | `podstack --socket <tmp> system status --json` → exit 0, **115 ms** (1ª chamada; 2ª = 8 ms com cache): `{"mode":"rootless","socket":"/run/user/1000/podman/podman.sock","reachable":true,"version":"6.2.1","apiVersion":"1.44"}` |
| **Smoke engine offline** (`PODSTACK_PODMAN_SOCKET=/tmp/nao-existe.sock`) | **PASS** | exit 0, **9 ms**: `{"mode":"rootless","socket":"/tmp/nao-existe.sock","reachable":false,"version":null,"apiVersion":null,"note":"socket do Podman indisponível"}` (2ª = 8 ms) |
| Smoke e2e padrão | **PASS** | daemon temp: `capabilities --json` 162 comandos (`R65/M76/D18/P3`); `system status --json` `ok:true,state:"ok",engine.reachable:false` (socket Podman ausente no XDG temp); MCP discover 3 eras + **69 tools** únicas; `agent install claude-code --print` exit 0 sem arquivos; `container list --json` exit 7 `PODSTACK_ENGINE_UNAVAILABLE`; temporários/processos do teste removidos |

**Totais:** non-GUI **90/90** (83 pré-existentes + 7 novos do probe) + GUI **86/86** =
**176/176 testes**; **0 lints** em clippy `-D warnings` (non-GUI e GUI all-targets). Binário
GUI e daemon atualizados para o harness visual.

### Não verificado nesta rodada

- Recaptura visual/screenshots da UIs exibindo `Podman 6.2.1` vs `Podman —` no harness.
- Runtime GUI interativo (Wayland/niri validado na Rodada 3), X11/llvmpipe/IME/tray/
  acessibilidade, QEMU/machines reais (Podman real exercitado só em `system.status`),
  operações longas, RPM/DEB.
