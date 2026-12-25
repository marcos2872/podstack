# Log de validações — porte Rust + GPUI (auditorias)

> Registro das execuções de validação pós-correções das auditorias em
> `docs/port/audits/`. Limites de hardware em todas as rodadas:
> `CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_TARGET_DIR=.../target`,
> comandos sequenciais e `timeout`. Validações anteriores (rodadas 1–7 do porte,
> Makefile, runtime GUI, correções visuais) estão em `docs/port/15-validation.md`.

---

## Audit 1 — pós-correções (HEAD `b711f75`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, commits `6ef7c47`, `7aef5d0`,
> `6708580` (Must-fix 1–10), `90fd66f`, `b7d71f8`, `b711f75` (Should-fix 11–20 + notas);
> `docs/port/audits/audit-1.md` tem a seção "Resolution" com cada item marcado FIXED.

### Matriz PASS/FAIL

| Etapa / alvo | Resultado | Evidência |
|---|---|---|
| `git status` | **PASS** | apenas `?? target-mcp/` pré-existente; `Cargo.lock` sem diff |
| `cargo fmt --all -- --check` | **PASS** | exit 0, 0 diffs |
| `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings |
| `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | **125/125** (antes 90; +35 testes das correções da auditoria) |
| `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo check -p podstack-gui --all-targets` | **PASS** | exit 0 em 2,62 s, 0 warnings |
| `cargo test -p podstack-gui --lib` | **PASS com ressalva (flaky)** | 1ª execução paralela: 87/88 (falha em `app.rs:5304`, ver abaixo); retry e `--test-threads=1`: **88/88** |
| `cargo clippy -p podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo build -p podstack-gui -p podstack-daemon -p podstack` | **PASS** | 19,22 s; `target/debug/podstack-gui` 131.379.600 bytes, mtime `2026-12-25 02:58:06 -0300`, sha256 `2f88d222ddfc932d531dd106a5632784c7a09748bafb61ce1a974d20cef5b6fc`; `podstackd`/`podstack` `02:58:03` |
| Smoke e2e atualizado | **PASS** | ver evidências abaixo (tudo em HOME/XDG/config temporários) |

**Totais:** non-GUI **125/125** + GUI **88/88** = **213/213 testes**; **0 lints** em clippy
`-D warnings` (non-GUI e GUI all-targets).

### Falha flaky encontrada (não bloqueadora; dono: gui)

1ª execução de `cargo test -p podstack-gui --lib` (paralela) falhou 1 de 88:

```
thread 'app::tests::engine_summary_uses_engine_version_not_daemon_version'
panicked at crates/podstack-gui/src/app.rs:5304:9:
assertion `left == right` failed
  left: ("Podman — · rootless", " · waiting for engine")
 right: ("Podman — · rootless", " · aguardando engine")
```

Causa: `crate::i18n::set_locale` é estado global e outro teste paralelo trocou para
`en-US` durante a asserção (o teste faz `set_locale("pt-BR")` no início e não isola).
Reproduzido só em paralelo; `--test-threads=1`, teste isolado e retry passam. Sugestão:
mutex/serial guard para testes que usam `set_locale` (ou locale por thread/parâmetro).

### Smoke e2e (daemon temp, sockets/XDG/config em `mktemp`)

- **`system status --json` com Podman real** (`/run/user/1000/podman/podman.sock`,
  `podman version 6.2.1`): exit 0 em **218 ms**: `engine.reachable:true`,
  `version:"6.2.1"`, `apiVersion:"1.44"`, `mode:"rootless"`.
- **`system status --json` com Podman offline** (`PODSTACK_PODMAN_SOCKET=/tmp/nao-existe.sock`,
  config temp limpa): exit 0 em **11 ms**: `reachable:false`, `version:null`,
  `apiVersion:null`, `note:"socket do Podman indisponível"`.
- **`settings.set`/`settings.get`** (`machines.default =
  http://alice:s3cr3tPW@localhost/vm`): exit 0; `settings.set` devolve `key`, `restartRequired:false`;
  `settings.get` devolve `http://alice:[REDACTED]@localhost/vm` — segredo **não** aparece no
  stdout de set/get nem nos erros; `config.json` persistido em `0600` (850 bytes).
- **`system.df` real**: exit 0 (`system df --json`), `ok:true`, dados com
  `detailed/json/sections/totalReclaimableBytes` (host limpo: 0 imagens/containers/volumes).
- **`agent.connections.list`** (após `agent install claude-code` no HOME temp):
  `{items:[{client:"claude-code", id:"claude-code", scope:"trusted", session:"b2802d32",
  tokenPresent:true}], total:1}`; token/caminho do token não aparece na resposta.
- **`agent install claude-code --print`**: exit 0, `files before=8 after=8` (sem efeitos);
  install real criou token `0600` e skill no HOME temp (removidos ao final).
- **MCP**: `tools/list` → **69 tools** únicas com `inputSchema` e `annotations`;
  `tools/call podstack_status` → `isError:false`, `structuredContent.ok:true`,
  `data.state:"ok"`.
- **`container list --json`**: com Podman real → exit 0 `ok:true` (0 containers);
  com socket inexistente → exit 7, `ok:false`, `error.code:"PODSTACK_ENGINE_UNAVAILABLE"`.
- Limpeza: dois daemons de teste encerrados, temporários removidos; nenhum processo/temp
  remanescente da validação.

### Não verificado nesta rodada

- Recaptura visual/screenshots das mudanças de GUI da auditoria (validadas por
  check/testes/clippy/build); runtime Wayland/niri só testado na Rodada 3 do porte.
- X11/llvmpipe/IME/tray/acessibilidade, QEMU/machines reais, operações longas, RPM/DEB.

---

## Review 1 — pós-correções (HEAD `33168e1`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, commits `a9a67af`, `44e3644`,
> `1d9c42f`, `4cd736c`, `d3fc7c1`, `e0387fc`, `33168e1`; `docs/port/reviews/review-1.md`
> tem a seção "Resolution" (Must/Should/Nice corrigidos).

### Matriz PASS/FAIL

| Etapa / alvo | Resultado | Evidência |
|---|---|---|
| `git status` | **PASS** | apenas `?? target-mcp/` pré-existente; `Cargo.lock` sem diff |
| `cargo fmt --all -- --check` | **PASS** | exit 0, 0 diffs |
| `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings |
| `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | **134/134** (antes 125; +9 testes do Review 1) |
| `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo check -p podstack-gui --all-targets` | **PASS** | exit 0 em 2,30 s, 0 warnings |
| `cargo test -p podstack-gui --lib` (2×) | **PASS** | execução 1: **88/88**; execução 2: **88/88** (flake de locale eliminado em `e0387fc`, lock compartilhado) |
| `cargo clippy -p podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo build -p podstack-gui -p podstack-daemon -p podstack` | **PASS** | 6,98 s; `target/debug/podstack-gui` 131.379.600 bytes, mtime `2026-12-25 03:33:46 -0300`, sha256 `e58f5a9c941d0b8a04913d0f3d05f683a88e0188ef46cd7e5047cdbc5aa358e9`; `podstackd`/`podstack` `03:33:47`/`03:33:45` |
| Smoke e2e Review 1 | **PASS** | ver evidências abaixo (HOME/XDG/config temporários; dados do usuário intactos) |

**Totais:** non-GUI **134/134** + GUI **88/88** (2 execuções) = **222/222 testes**; **0 lints**
em clippy `-D warnings` non-GUI e GUI all-targets. Nenhuma falha encontrada.

### Smoke e2e (fixes do Review 1)

- **`system status --json`**: Podman real (`/run/user/1000/podman/podman.sock`) exit 0 em
  **172 ms** — `reachable:true`, `version:"6.2.1"`, `apiVersion:"1.44"`, `mode:"rootless"`;
  offline (`PODSTACK_PODMAN_SOCKET=/tmp/nao-existe.sock`, config temp limpa) exit 0 em
  **39 ms** — `reachable:false`, `version:null`, `apiVersion:null`, `note:"socket do Podman indisponível"`.
- **`settings.set/get/reset`**:
  - Segredo `http://alice:s3cr3tPW@localhost/vm` em `machines.default` → `settings.get` devolve
    `http://alice:[REDACTED]@localhost/vm`; `s3cr3tPW` não aparece em set/get/reset.
  - **Concorrência:** 8 `settings.set` simultâneos em `machines.cpus` (2..9) → **8/8 ok**;
    `settings.get` completo devolve 25 chaves válidas; `config.json` JSON válido, modo **`0600`**
    (818 bytes).
  - `settings.reset key=machines.default` → `null`, exit ok, sem vazamento; `reset` preserva schema.
- **`agent.connections.list/revoke`**: após `agent install claude-code` (HOME temp), lista
  mostra 1 conexão `claude-code` scope `trusted` tokenPresent `true`, sem caminho/token no
  payload; `agent.hello` abre sessão ativa; `containers.list` pré-revoke responde ok; `revoke
  {id:"claude-code"}` → `{approvalsDenied,id,revoked}`; a **mesma sessão ativa** passa a receber
  `-32004` (`PODSTACK_PERMISSION_DENIED`: "sessão de agente revogada; refaça agent.hello com um
  token válido"); lista posterior tem 0 conexões e o arquivo `claude-code.token` foi removido.
- **`audit.export` path inválido**: path com `..` → erro `-32602`, `escape.json` **não** criado;
  path que é symlink para arquivo vítima → erro `-32602`, arquivo vítima permanece intacto
  (`ORIGINAL`). Nada foi criado/sobrescrito.
- **`agent install claude-code --print`**: exit 0, arquivos antes/depois `8/8` (sem efeitos).
- **MCP**: `tools/list` → **69 tools** únicas com `inputSchema`/`annotations`;
  `tools/call podstack_status` → `isError:false`, `ok:true`, `data.state:"ok"`.
- **CLI `container list --json`**: Podman real → exit 0, `ok:true`, 0 itens; socket inexistente →
  exit 7, `ok:false`, `error.code:"PODSTACK_ENGINE_UNAVAILABLE"`.
- Limpeza: dois daemons de teste encerrados, temporários removidos, sem processos restantes;
  nenhum dado do usuário foi tocado.

### Não verificado nesta rodada

- Recaptura visual/screenshots das mudanças de GUI (validadas por check/testes/clippy/build);
  runtime Wayland/niri só testado na Rodada 3 do porte (`docs/port/15-validation.md`).
- X11/llvmpipe/IME/tray/acessibilidade, QEMU/machines reais (Podman real exercitado via
  status/list/df), operações longas, RPM/DEB.

---

## Audit 2 — pós-correções (HEAD `b70c085`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, HEAD `b70c085` (fixes dos achados
> 1–20 de `docs/port/audits/audit-2.md`, seção "Resolution"). Commits/árvore sem alterações
> de fonte nesta validação; `Cargo.lock` sem diff.

### Matriz PASS/FAIL

| Etapa / alvo | Resultado | Evidência |
|---|---|---|
| `git status` | **PASS** | árvore limpa (apenas `target-mcp/` ignorado por `.gitignore:49`); `Cargo.lock` sem diff |
| `cargo fmt --all -- --check` | **PASS** | exit 0, 0 diffs |
| `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings (incremental 0,49 s) |
| `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | **157/157** em 28 suítes (0 falhas/ignorados; antes 134) |
| `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo check -p podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings (0,72 s) |
| `cargo test -p podstack-gui --lib` (2×) | **PASS** | execução 1: **91/91**; execução 2: **91/91** (0 falhas) |
| `cargo clippy -p podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo build -p podstack-gui -p podstack-daemon -p podstack` | **PASS** | exit 0 (0,56 s incremental); binários abaixo |
| Smoke curto Audit 2 | **PASS** | ver evidências abaixo (HOME/XDG/sockets temporários) |

**Totais:** non-GUI **157/157** + GUI **91/91 × 2 = 182/182** = **339/339 testes**; **0 lints**
em clippy `-D warnings` (non-GUI e GUI all-targets). Nenhuma falha de teste/lint.

Binários de `target/debug`:
- `podstack-gui`: 131.413.784 bytes, mtime `2026-12-25 05:01:41 -0300`,
  sha256 `a36fa4289de0053a8b00fc7d7aeb463a6671d4e9a8631a6edffdb7bb007dc51e`.
- `podstackd`: 26.219.056 bytes, mtime `2026-12-25 05:01:34 -0300`,
  sha256 `32328a451e6f79cf4c36a85e2650cbfd5311aa7a9a1ccb35227a69aadc83e720`.
- `podstack`: 7.287.880 bytes, mtime `2026-12-25 05:01:35 -0300`,
  sha256 `e90bfbefd1e55bf5ebd390ef1dbf6728a91353dd12f9c82e9daf912768dcd2f0`.

### Achado da rodada

- **fake-qemu órfão após os testes non-GUI:** ao final de `cargo test --workspace --exclude
  podstack-gui` ficaram **3** processos `python3 /tmp/.tmp*/bin/fake-qemu` daemonizados
  (`--daemonize`, PPID 1371); PIDs 351490 e 351500 em `/tmp/.tmp1PSusn` e 351643 em
  `/tmp/.tmpDPHlH2`. Os diretórios temp já haviam sido removidos pelo teste, mas os processos
  continuavam vivos. Encerrados com `TERM`/`KILL`; nenhum `fake-qemu` restante. Os testes
  passaram (157/157), mas os testes de QEMU falso deixam processos vazando nessa execução.

### Smoke curto (daemon temp, HOME/XDG/sockets em `mktemp`; dados do usuário intactos)

> Executado sem reaproveitar o diretório da tentativa anterior (removido ao final).

- **`system status --json` real** (Podman em `/run/user/1000/podman/podman.sock`,
  `podman 6.2.1`): exit 0 em **159 ms** — `reachable:true`, `version:"6.2.1"`,
  `apiVersion:"1.44"`, `mode:"rootless"`.
- **`system status --json` offline** (`PODSTACK_PODMAN_SOCKET=/tmp/nao-existe-audit2.sock`):
  exit 0 em **41 ms** — `reachable:false`, `version:null`, `apiVersion:null`,
  `note:"socket do Podman indisponível"`.
- **`settings.set`/`settings.get`** (`machines.default =
  http://alice:s3cr3tPW@localhost/vm`): set/get exit 0; `settings.get` devolve
  `http://alice:[REDACTED]@localhost/vm`; `s3cr3tPW` não aparece em set/get; `config.json`
  persistido em modo **`0600`** (875 bytes).
- **`agent.connections.list`** (após `agent install claude-code` no HOME temp): `ok:true`,
  `total:1`, `claude-code`/`scope:"trusted"`/`tokenPresent:true`; caminho do token não
  aparece no payload; token `0600`.
- **`audit.export` path inválido**: path com `..` → exit 2, `PODSTACK_INVALID_PARAMS`
  (`rpcCode:-32602`) e `escape.json` não criado; path symlink para vítima → exit 2, mesmo
  erro, vítima permanece `ORIGINAL`.
- **`container list --json`**: Podman real → exit 0, `ok:true`, 0 itens; offline → exit 7,
  `ok:false`, `code:"PODSTACK_ENGINE_UNAVAILABLE"`.
- **`agent doctor --json`**: instalação saudável → **exit 0**, `ok:true`, sem checks falhos;
  token com modo `644` → **exit 1**, `ok:false`, falha `token_file` (mensagem de diagnóstico
  no stderr).
- **MCP (`podstack mcp serve --client claude-code`)**: `tools/list` → **69** tools únicas,
  todas com `inputSchema`/`annotations`; `tools/call podstack_status` → `isError:false`,
  `ok:true`, `data.state:"ok"`; exit 0. Ferramenta destrutiva com aprovação interativa **não**
  foi exercitada via MCP (coberta pelos testes unitários), conforme o escopo.
- Limpeza: daemons temp encerrados, temporários e scripts de validação removidos; nenhum
  `fake-qemu`/`podstackd --socket /tmp` restante; nenhum dado do usuário tocado.

### Não verificado nesta rodada

- Aprovação interativa de tool destrutiva via MCP (testes unitários cobrem `--yes`/política);
  runtime GUI/Wayland, screenshots, QEMU/KVM reais, RPM/DEB.

---

## Review 2 — pós-correções (HEAD `244f4cc`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, HEAD `244f4cc` (resoluções
> 2c-1/2c-2/2c-3 em `docs/port/reviews/review-2a-1.md`, `review-2a-2.md`, `review-2b.md`);
> árvore sem alterações de fonte nesta validação. Limites: `CARGO_BUILD_JOBS=2`,
> `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_TARGET_DIR=.../target`, comandos sequenciais com
> `timeout`.

### Matriz PASS/FAIL

| Etapa / alvo | Resultado | Evidência |
|---|---|---|
| `git status` | **PASS** | árvore limpa (apenas `target-mcp/` presente e coberto pela regra de ignore); `Cargo.lock` sem diff |
| `cargo fmt --all -- --check` | **PASS** | exit 0, 0 diffs |
| `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings (5,93 s) |
| `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | **174/174** (0 falhas/ignorados; antes 157; +17 testes do Review 2) |
| `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo check -p podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings (2,26 s) |
| `cargo test -p podstack-gui --lib` (2×) | **PASS** | execução 1: **91/91**; execução 2: **91/91** (0 falhas) |
| `cargo clippy -p podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo build -p podstack-gui -p podstack-daemon -p podstack` | **PASS** | exit 0 (11,46 s); binários/sha abaixo |
| Smoke curto Review 2 | **PASS** | ver evidências abaixo (HOME/XDG/sockets/config temporários) |

**Totais:** non-GUI **174/174** + GUI **91/91 × 2 = 182/182** = **356/356 testes**;
**0 lints** em clippy `-D warnings` (non-GUI e GUI all-targets). Nenhuma falha de teste/lint.

Binários de `target/debug`:
- `podstack-gui`: 131.419.792 bytes, mtime `2026-12-25 09:16:36 -0300`,
  sha256 `60725bfc9890dd7611bc023ccb138d48ff3b63349bf5f9dbb6633ff94c80ee71`.
- `podstackd`: 26.383.856 bytes, mtime `2026-12-25 09:16:34 -0300`,
  sha256 `a94c61eab0db445daf4f7219c45b9bfe825d6906572ed329e9201e1d0c8899d2`.
- `podstack`: 7.298.816 bytes, mtime `2026-12-25 09:16:35 -0300`,
  sha256 `6dfc6d3fbf841c170d6dca6ec489d178241cacc69c31747679db9b1d06a81372`.

### `fake-qemu` vazado?

- **Não.** Ao final de `cargo test --workspace --exclude podstack-gui -- --test-threads=2`,
  `ps`/`pgrep` não mostraram nenhum `fake-qemu`/`fake-virtiofsd` remanescente (o reaper de
  `FakeSetup` cobre pidfiles e varredura `/proc`); nenhum processo teve de ser morto.

### Smoke curto (daemon temp, HOME/XDG/config/sockets em `mktemp`; dados do usuário intactos)

- **`system status --json` real** (Podman em `/run/user/1000/podman/podman.sock`,
  `podman 6.2.1`): exit 0 em **191 ms** — `reachable:true`, `version:"6.2.1"`,
  `apiVersion:"1.44"`, `mode:"rootless"`.
- **`system status --json` offline** (config temp limpa, socket
  `/tmp/nao-existe-review2.sock`): exit 0 em **9 ms** — `reachable:false`, `version:null`,
  `apiVersion:null`, `note:"socket do Podman indisponível"`.
- **`settings.set`/`settings.get`** (`machines.default =
  http://alice:s3cr3tPW@localhost/vm`): set/get exit 0; `settings.get` devolve
  `http://alice:[REDACTED]@localhost/vm`; `s3cr3tPW` não aparece em set/get/show; `config.json`
  persistido em modo **`0600`** (850 bytes).
- **`agent.connections.list`** (após `agent install claude-code` no HOME temp): raw RPC em
  `control.sock` → `total:1`, `claude-code`/`scope:"trusted"`/`tokenPresent:true`, sessão
  `de67208f`; caminho/token não aparecem no payload; token `0600` (65 bytes).
- **`audit.export` path inválido**: path com `..` → exit 2, `PODSTACK_INVALID_PARAMS`
  (`rpcCode:-32602`) e `escape.json` não criado; path symlink para vítima → exit 2, mesmo
  erro, vítima permanece `ORIGINAL`.
- **`container list --json`**: Podman real → exit 0, `ok:true`, 0 itens; offline → exit 7,
  `ok:false`, `code:"PODSTACK_ENGINE_UNAVAILABLE"` (`rpcCode:-32001`).
- **`agent doctor --json`**: instalação saudável → **exit 0**, `ok:true`; token com modo
  `644` → **exit 1**, `ok:false` (diagnóstico de `token_file`).
- **Confirmação destrutiva em `control.sock`**: `container rm foo --no-input` → exit 2
  `PODSTACK_CONFIRMATION_REQUIRED`; com `PODSTACK_CAPABILITY=containers.remove` e sem token
  → continua **exit 2** (bypass removido/condicionado a token+agent.sock); `volume rm foo
  --no-input` → exit 2. Nenhuma mutação real executada.
- **MCP (`podstack mcp serve --client claude-code`)**: sem token via `control.sock`,
  `tools/list` → **69** tools únicas com `inputSchema`/`annotations`; `tools/call
  podstack_status` → `isError:false`, `ok:true`, `data.state:"ok"`; exit 0. Com
  `PODSTACK_AGENT_TOKEN` inline e `PODSTACK_SOCKET` apontando para socket inexistente, o
  mesmo call **funcionou** (`isError:false`, `ok:true`), confirmando roteamento para
  `agent.sock`.
- **Limpeza:** daemons temp encerrados, temporários e scripts removidos; nenhum
  `fake-qemu`/`fake-virtiofsd`/`podstackd` de teste restante; nenhum dado do usuário tocado.

### Não verificado nesta rodada

- Aprovação interativa de tool destrutiva via MCP (testes unitários cobrem `--yes`/política);
  runtime GUI/Wayland, screenshots, QEMU/KVM reais, RPM/DEB.

---

## Audit 3 — pós-correções (HEAD `fae4710`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, HEAD `fae4710` (resoluções
> Must 1–4, Should 5–15 e flake de `podstack-core` em `docs/port/audits/audit-3.md`);
> árvore sem alterações de fonte nesta validação; `Cargo.lock` sem diff. Limites:
> `CARGO_BUILD_JOBS=2`, `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_TARGET_DIR=.../target`,
> comandos sequenciais com `timeout`.

### Matriz PASS/FAIL

| Etapa / alvo | Resultado | Evidência |
|---|---|---|
| `git status` | **PASS** | árvore limpa; `target-mcp/` presente e coberto pelo `.gitignore:49` (`!! target-mcp/`, não `??`); `Cargo.lock` sem diff |
| `cargo fmt --all -- --check` | **PASS** | exit 0, 0 diffs |
| `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings (8,28 s) |
| `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | **184/184** em 28 suítes (0 falhas/ignorados; antes 174; +10 testes da auditoria) |
| `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo check -p podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings (5,61 s) |
| `cargo test -p podstack-gui --lib` (2×) | **PASS** | execução 1: **96/96**; execução 2: **96/96** (0 falhas) |
| `cargo clippy -p podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo build -p podstack-gui -p podstack-daemon -p podstack` | **PASS** | exit 0 (16,16 s); binários/sha abaixo |
| `fake-qemu`/`fake-virtiofsd` | **PASS** | `pgrep -af` vazio ao final dos testes non-GUI; nenhum processo remanescente, nada a matar |
| Smoke curto Audit 3 | **PASS** | ver evidências abaixo (HOME/XDG/config/sockets temporários) |

**Totais:** non-GUI **184/184** + GUI **96/96 × 2 = 192/192** = **376/376 testes**;
**0 lints** em clippy `-D warnings` (non-GUI e GUI all-targets). Nenhuma falha de teste/lint.

Binários de `target/debug`:
- `podstack-gui`: 131.440.664 bytes, mtime `2026-12-25 10:09:23 -0300`,
  sha256 `946761cb07b270a6b28397482abd0626f1da41b8165513c4275f6c6691a346bd`.
- `podstackd`: 26.411.200 bytes, mtime `2026-12-25 10:09:14 -0300`,
  sha256 `36cdfa67ba49ae1973a47ed21b7edf2f6c32222f1f6a82f3ca9d981355322d34`.
- `podstack`: 7.310.208 bytes, mtime `2026-12-25 10:09:13 -0300`,
  sha256 `4d545f7d3dbd64e17505f7b1f5524647e88b247b36733d2cb8abe4c887bc4282`.

### `fake-qemu` vazado?

- **Não.** Ao final de `cargo test --workspace --exclude podstack-gui -- --test-threads=2`,
  `pgrep -af`/`ps` não mostraram nenhum `fake-qemu`/`fake-virtiofsd` remanescente e nenhum
  `podstackd` de teste ficou vivo; nenhum processo teve de ser morto.

### Smoke curto (daemon temp, HOME/XDG/config/sockets em `mktemp`; dados do usuário intactos)

- **`system status --json` real** (Podman em `/run/user/1000/podman/podman.sock`,
  `podman 6.2.1`): exit 0 em **199 ms** — `reachable:true`, `version:"6.2.1"`,
  `apiVersion:"1.44"`, `mode:"rootless"`.
- **`system status --json` offline** (config temp limpa, socket
  `/tmp/nao-existe-audit3.sock`): exit 0 em **6 ms** — `reachable:false`, `version:null`,
  `apiVersion:null`, `note:"socket do Podman indisponível"`.
- **`settings.set`/`settings.get`** (`machines.default =
  http://alice:s3cr3tPW@localhost/vm`): set/get exit 0; saída de ambos devolve
  `http://alice:[REDACTED]@localhost/vm` e o segredo **não** aparece no stdout/stderr;
  `config.json` persistido em modo **`0600`** (844 bytes na execução focada).
- **`container list --json`**: Podman real → exit 0, `ok:true`, 0 itens; offline → exit 7,
  `ok:false`, `code:"PODSTACK_ENGINE_UNAVAILABLE"` (`rpcCode:-32001`).
- **`agent install claude-code` (user) + `doctor`/`status`**: exit 0; `doctor --json`
  `ok:true` com checks `config`/`skill` em `[usuário]`; `status` scope `user`.
- **`agent install claude-code --project` + `doctor`/`status`** (projeto temp, daemon com
  `agent.sock` ativo): install exit 0; `doctor --client claude-code --json` **exit 0,
  `ok:true`**, 0 warnings (checks `config`/`skill` em `[projeto]`, sem avisos falsos de
  `~/.claude.json`/skill de usuário); `status` scope `project`, `configDrift:false`,
  `skillPresent:true`, `scopes.project.installed:true`, `scopes.user.installed:false`.
- **`container create --no-start`**: via `--dry-run --json` (sem mutação real) → exit 0,
  `method:"containers.create"`, `params:{"image":"nginx:alpine","start":false}`;
  `containers.create` real via MCP não foi executado (coberto por testes de argv/engine).
- **`--max-output 50`** (`capabilities --json`): exit 0, stdout total **29 bytes**
  (`{"ok":true,"truncated":true}`), dentro do cap de 50.
- **`--raw` rejeitado**: `capabilities --json --raw` → **exit 2**, `PODSTACK_INVALID_PARAMS`
  (`"--raw não é suportado: a redaction é sempre aplicada ..."`);
  `container list --raw` → exit 2, stdout vazio.
- **MCP (`podstack mcp serve --client claude-code`)**: `tools/list` → **69** tools únicas,
  todas com `inputSchema`/`annotations`, primeira `podstack_status`; `tools/call
  podstack_status` → `isError:false`, `ok:true`, `data.state:"ok"`; exit 0.
- **`audit.export` path inválido**: path absoluto com `..` → **exit 2**,
  `PODSTACK_INVALID_PARAMS` (`"o caminho não pode conter '..'"`), `escape.json` não criado;
  path symlink para vítima → **exit 2**, `"o caminho não pode ser um symlink"`, vítima
  permanece `ORIGINAL`.
- **Limpeza:** daemons temp encerrados, temporários e scripts de validação removidos; nenhum
  `fake-qemu`/`fake-virtiofsd`/`podstackd` de teste restante; nenhum dado do usuário tocado.

### Não verificado nesta rodada

- `containers.create start:false` real no engine/MCP (validado por `--dry-run` no CLI e testes
  unitários de argv/params/engine); aprovação interativa de tool destrutiva via MCP; runtime
  GUI/Wayland, screenshots, QEMU/KVM reais, RPM/DEB.

---

## Review 3 — pós-correções (HEAD `b6b7473`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, HEAD `b6b7473` (resoluções
> Must/Should/Nice de `docs/port/reviews/review-3a.md` e `review-3b.md`); árvore sem
> alterações de fonte nesta validação; `Cargo.lock` sem diff. Limites: `CARGO_BUILD_JOBS=2`,
> `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_TARGET_DIR=.../target`, comandos sequenciais com
> `timeout`.

### Matriz PASS/FAIL

| Etapa / alvo | Resultado | Evidência |
|---|---|---|
| `git status` | **PASS** | árvore limpa (sem `??`, inclusive sem `target-mcp/`); `Cargo.lock` sem diff |
| `cargo fmt --all -- --check` | **PASS** | exit 0, 0 diffs |
| `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings (2,35 s) |
| `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | **189/189** em 28 suítes (0 falhas/ignorados; antes 184; +5 testes das correções do Review 3) |
| `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo check -p podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings (4,18 s) |
| `cargo test -p podstack-gui --lib` (2×) | **PASS** | execução 1: **99/99**; execução 2: **99/99** (0 falhas/ignorados; antes 96; +3 testes) |
| `cargo clippy -p podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo build -p podstack-gui -p podstack-daemon -p podstack` | **PASS** | exit 0 (9,47 s); binários/sha abaixo |
| `fake-qemu`/`fake-virtiofsd` | **PASS** | `pgrep -af`/`ps` vazios; nenhum `/tmp/.tmp*/bin/fake-qemu`/`fake-virtiofsd`; nada a matar |
| Smoke curto Review 3 | **PASS** | ver evidências abaixo (HOME/XDG/config/sockets temporários) |

**Totais:** non-GUI **189/189** + GUI **99/99 × 2 = 198/198** = **387/387 testes**;
**0 lints** em clippy `-D warnings` (non-GUI e GUI all-targets). Nenhuma falha encontrada.

Binários de `target/debug`:
- `podstack-gui`: 131.472.672 bytes, mtime `2026-12-25 10:30:41 -0300`,
  sha256 `cf21d706be3c1f4454767f7dc28dc0f98355f13eae5a395d4889ebbb3c6f7e97`.
- `podstackd`: 26.411.200 bytes, mtime `2026-12-25 10:09:14 -0300`,
  sha256 `36cdfa67ba49ae1973a47ed21b7edf2f6c32222f1f6a82f3ca9d981355322d34`
  (inalterado desde o Audit 3; sem mudança de fonte do daemon no Review 3).
- `podstack`: 7.424.208 bytes, mtime `2026-12-25 10:30:35 -0300`,
  sha256 `e28784a938f28c085ea48afaa61b7294787c438dc9733d3f69aedec4e3997d05`.

### `fake-qemu` vazado?

- **Não.** Ao final de `cargo test --workspace --exclude podstack-gui -- --test-threads=2`,
  `pgrep -af`/`ps` não mostraram `fake-qemu`/`fake-virtiofsd` nem `podstackd` de teste
  remanescente; nenhum `/tmp/.tmp*/bin/fake-qemu` ou `fake-virtiofsd`; nada teve de ser morto.

### Smoke curto (daemons temp, HOME/XDG/config/sockets em `mktemp`; dados do usuário intactos)

- **Sockets:** `control.sock` e `agent.sock` `0600` em dir `0700`.
- **`system status --json` real** (Podman em `/run/user/1000/podman/podman.sock`, `podman 6.2.1`):
  exit 0 — `ok:true`, `state:"ok"`, `engine.mode:"rootless"`, `reachable:true`,
  `version:"6.2.1"`, `apiVersion:"1.44"`.
- **`system status --json` offline** (`PODSTACK_PODMAN_SOCKET` inexistente, config temp):
  exit 0 — `ok:true`, `state:"ok"`, `reachable:false`, `version:null`, `apiVersion:null`,
  `note:"socket do Podman indisponível"`.
- **`settings.set`/`settings.get`** (`machines.default =
  http://alice:s3cr3tPW@localhost/vm`): set/get exit 0; get devolve
  `http://alice:[REDACTED]@localhost/vm`; o segredo **não** aparece em stdout/stderr de
  set/get; `config.json` persistido em modo **`0600`**.
- **`container list --json`**: real → exit 0, `ok:true`, `items:[]`, `total:0`; offline →
  exit 7, `ok:false`, `code:"PODSTACK_ENGINE_UNAVAILABLE"`, `details.rpcCode:-32001`.
- **`agent install claude-code` (user) + `doctor --json`**: install exit 0; token `0600`
  (65 bytes); `doctor --json` exit 0, `ok:true`, 0 warnings (checks `binary`/`version`/
  `token_dir`/`token_file`/`agent_socket`/`config`/`skill`; `config`/`skill` em `[usuário]`).
- **`agent install claude-code --project` + `doctor`/`status` de outro diretório** (HOME):
  `doctor --json` exit 0, `ok:true`, **0 warnings**, checks `[usuário]` e `[projeto]` com
  caminhos reais do projeto (`<tmp>/proj/.mcp.json` e `<tmp>/proj/.claude/skills/podstack`);
  `status --json` `scope:"user"`, `configDrift:false`, `skillPresent:true`, ambos escopos
  `installed:true`.
- **Projeto isolado + `doctor`/`status` fora do projeto**: install `--project` exit 0;
  `doctor --json` exit 0, `ok:true`, 0 warnings (somente checks `[projeto]` com caminhos do
  projeto); `status --json` `scope:"project"`, `scopes.user.installed:false`,
  `scopes.project.installed:true`, `configDrift:false`, `skillPresent:true`.
- **`--max-output` JSONL** (`capabilities --jsonl`): cap **50** → **exit 2**, stdout 0 bytes,
  stderr `erro: --max-output insuficiente para uma linha JSONL válida`; cap **100** → exit 0,
  stdout 93 bytes, linha `type:"result"`, `api:1`, `seq:1`, `ts` RFC3339, `ok:true`,
  `truncated:true`; cap **1KiB** → exit 0, stdout 982 bytes com os mesmos campos estruturais
  preservados e `truncated:true`.
- **`--max-output` em erro/`--raw`**: `container list --json --raw` → exit 2, erro JSON
  `PODSTACK_INVALID_PARAMS`; `container list --json --max-output 50 --raw` → exit 2, stdout
  38 bytes `{"api":1,"ok":false,"truncated":true}` (≤ cap); `container list --jsonl
  --max-output 220 --raw` → exit 2, stdout 220 bytes, linha de erro com `api/type:"error"`,
  `seq:1`, `ts`, `ok:false`, `error.code:"PODSTACK_INVALID_PARAMS"`, `truncated:true`.
- **MCP (`podstack mcp serve --client claude-code`, `PODSTACK_AGENT_TOKEN_FILE` temp)**: exit 0;
  `tools/list` → **69** tools únicas, primeira `podstack_status`; `tools/call
  podstack_status` → `isError:false`, `structuredContent.ok:true`, `data.state:"ok"`,
  `content` presente.
- **`audit.export` path inválido**: path com `..` → **exit 2** `PODSTACK_INVALID_PARAMS`
  (`Caminho de exportação inválido: o caminho não pode conter '..'`), arquivo não criado;
  path via symlink → **exit 2** (`... o caminho não pode ser um symlink`), alvo não criado.
- **Limpeza:** daemons temp encerrados, temporários e logs de validação removidos; nenhum
  `fake-qemu`/`fake-virtiofsd`/`podstackd` de teste restante; nenhum dado do usuário tocado.

### Não verificado nesta rodada

- Runtime GUI/Wayland, screenshots, QEMU/KVM reais, RPM/DEB; aprovação interativa de tool
  destrutiva via MCP; timings reais de concorrência GUI/daemon (`settings.set` e
  `agent.approvals.list`/`AgentsLoad` lentos foram cobertos por testes de estado/reducers).

---

## Audit 4 — pós-correções (HEAD `0d07b25`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, HEAD `0d07b25` (resoluções 1–11 de
> `docs/port/audits/audit-4.md`); árvore sem alterações de fonte nesta validação;
> `Cargo.lock` sem diff. Limites: `CARGO_BUILD_JOBS=2`, `CARGO_PROFILE_DEV_DEBUG=0`,
> `CARGO_TARGET_DIR=.../target`, comandos sequenciais com `timeout`.

### Matriz PASS/FAIL

| Etapa / alvo | Resultado | Evidência |
|---|---|---|
| `git status --short` | **PASS** | árvore limpa (sem `??`, inclusive sem `target-mcp/`); `Cargo.lock` sem diff |
| `cargo fmt --all -- --check` | **PASS** | exit 0, sem diff de formatação |
| `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings (7,41 s) |
| `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | **196/196** em 28 suítes (0 falhas/ignorados; antes 189; +7 testes das correções) |
| `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo check -p podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings (4,75 s) |
| `cargo test -p podstack-gui --lib` (2×) | **PASS** | execução 1: **99/99**; execução 2: **99/99** (0 falhas/ignorados) |
| `cargo clippy -p podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo build -p podstack-gui -p podstack-daemon -p podstack` | **PASS** | exit 0 (12,47 s); binários/sha abaixo |
| `fake-qemu`/`fake-virtiofsd` | **PASS** | `ps`/`pgrep` vazios; nenhum `/tmp/.tmp*/bin/fake-qemu`/`fake-virtiofsd`; nada a matar |
| Smoke curto Audit 4 | **PASS** | ver evidências abaixo (HOME/XDG/config/sockets temporários) |

**Totais:** non-GUI **196/196** + GUI **99/99 × 2 = 198/198** = **394/394 testes**;
**0 lints** em clippy `-D warnings` (non-GUI e GUI all-targets). Nenhuma falha encontrada.

Binários de `target/debug`:
- `podstack-gui`: 131.473.904 bytes, mtime `2026-12-25 11:04:11 -0300`,
  sha256 `6987591eec38955bd0e3db4b0722bced8325fa443d2efbfb7fb604aa3d0f11eb`.
- `podstackd`: 26.422.712 bytes, mtime `2026-12-25 11:04:07 -0300`,
  sha256 `0529dd484e2401e5b2fec00d3378980b5118ef7e7846ad98da6676df28beef3c`.
- `podstack`: 7.481.048 bytes, mtime `2026-12-25 11:04:06 -0300`,
  sha256 `e86ceec203d2dce0b15650c731e2e18b4ad447328bcb68df824aacc8000cde11`.

### `fake-qemu` vazado?

- **Não.** Ao final de `cargo test --workspace --exclude podstack-gui -- --test-threads=2`
  e do smoke, `ps`/`pgrep` não mostraram `fake-qemu`/`fake-virtiofsd` nem `podstackd` de
  teste remanescente; nenhum `/tmp/.tmp*/bin/fake-qemu` ou `fake-virtiofsd`; nada teve de
  ser morto.

### Smoke curto (daemons temp, HOME/XDG/config/sockets em `mktemp`; dados do usuário intactos)

- **Sockets:** `control.sock` e `agent.sock` `0600` em dir `0700`.
- **`system status --json` real** (Podman em `/run/user/1000/podman/podman.sock`, `podman 6.2.1`):
  exit 0 — `ok:true`, `state:"ok"`, `engine.mode:"rootless"`, `reachable:true`,
  `version:"6.2.1"`, `apiVersion:"1.44"`.
- **`system status --json` offline** (`PODSTACK_PODMAN_SOCKET` inexistente, config temp):
  exit 0 — `ok:true`, `state:"ok"`, `reachable:false`, `version:null`, `apiVersion:null`,
  `note:"socket do Podman indisponível"`.
- **`settings.set`/`settings.get`** (`machines.default =
  http://alice:s3cr3tPW@localhost/vm`): set/get exit 0; saída devolve
  `http://alice:[REDACTED]@localhost/vm`; o segredo **não** aparece em stdout/stderr de
  set/get; `config.json` persistido em modo **`0600`**.
- **`container list --json`**: real → exit 0, `ok:true`, `items:[]`, `total:0`; offline →
  exit 7, `ok:false`, `code:"PODSTACK_ENGINE_UNAVAILABLE"`, `details.rpcCode:-32001`.
- **`agent install claude-code` (user) + `doctor --json`**: install exit 0; token `0600`
  (65 bytes); `doctor --json` exit 0, `ok:true`, 0 warnings (checks `binary`/`version`/
  `token_dir`/`token_file`/`agent_socket`/`config`/`skill`; `config`/`skill` em `[usuário]`).
- **Projeto: install/update/uninstall no cwd correto** (após Review 4; HOME temp):
  install `--project` em dois diretórios coexiste no manifesto (um por path canônico);
  update/uninstall de diretório externo recusam com erro claro sem criar/remover arquivos
  (`$HOME` intacto); dentro do projeto correto update repara e uninstall remove apenas o
  projeto selecionado (preservando o outro e o token compartilhado). Coberto pelos testes
  `podstack-agent` `two_project_installs_only_update_and_remove_matching_project` e
  `project_update_and_uninstall_require_matching_cwd_and_use_manifest_paths`.
- **`--max-output 50` / `--raw`**: `capabilities --jsonl --max-output 50` → exit 2,
  stdout 0 bytes, stderr `erro: --max-output insuficiente para uma linha JSONL válida`;
  `capabilities --jsonl --max-output 100` → exit 0, stdout 93 bytes (`type:"result"`,
  `truncated:true`); `capabilities --json --max-output 50` → exit 0, stdout 29 bytes
  (`{"ok":true,"truncated":true}`); `--raw` rejeitado com exit 2 e
  `PODSTACK_INVALID_PARAMS` (`--raw não é suportado...`) em `capabilities --json --raw` e
  `container list --json --raw`; `container list --json --max-output 50 --raw` → exit 2,
  stdout 38 bytes `{"api":1,"ok":false,"truncated":true}` (≤ cap).
- **MCP (`podstack mcp serve --client claude-code`, `PODSTACK_AGENT_TOKEN_FILE` temp)**: exit 0;
  `tools/list` → **69** tools únicas, primeira `podstack_status`; `tools/call
  podstack_status` → `isError:false`, `structuredContent.ok:true`, `data.state:"ok"`,
  `content` presente.
- **`audit.export` path inválido**: path com `..` → **exit 2** `PODSTACK_INVALID_PARAMS`
  (`Caminho de exportação inválido: o caminho não pode conter '..'`), arquivo não criado;
  path via symlink → **exit 2** (`... o caminho não pode ser um symlink`), vítima permaneceu
  `ORIGINAL`.
- **`machine port add/rm --dry-run` (CLI + mock Unix socket JSON-RPC)**: mock só recebeu
  `machines.ports.list` (nenhum `machines.ports.set`); `add vm1 --host 9090 --guest 90 --udp
  --lan --label web --dry-run` → exit 0, `method:"machines.ports.set"`,
  `params:{"id":"vm1","ports":[{"id":"p1","hostPort":8080,"guestPort":80,"protocol":"tcp","exposeLan":false},{"hostPort":9090,"guestPort":90,"protocol":"udp","exposeLan":true,"label":"web"}]}`
  (lista completa, sem `add`); `rm vm1 p1` e `rm vm1 8080` → exit 0, `params:{"id":"vm1","ports":[]}`.
- **`contexts.json` (`~/.config/podstack/contexts.json`)**: **ausente antes e depois** de
  testes, clippy, build e smoke (nenhum criado/alterado; `config.json` real permaneceu com o
  mesmo conteúdo/hash `3557c49c...071a2`).
- **Limpeza:** daemons temp encerrados, temporários e logs de validação removidos; nenhum
  `fake-qemu`/`fake-virtiofsd`/`podstackd` de teste restante; nenhum dado do usuário tocado.

### Não verificado nesta rodada

- Runtime GUI/Wayland, screenshots, QEMU/KVM reais, RPM/DEB; aprovação interativa de tool
  destrutiva via MCP; timings reais de concorrência GUI/daemon.

---

## Review 4 — pós-correções e encerramento (HEAD `34e5ba9`)

> **Data:** 2026-12-25 · branch `feat/rust-gpui-port`, HEAD `34e5ba9` (resoluções Must/Should
> de `docs/port/reviews/review-4.md`: entrada de projeto por `projectPath` canônico e
> `persist_state_best_effort` com fallback `commit_index`); árvore sem alterações de fonte
> nesta validação; `Cargo.lock` sem diff. Limites: `CARGO_BUILD_JOBS=2`,
> `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_TARGET_DIR=.../target`, comandos sequenciais com
> `timeout`.

### Matriz PASS/FAIL

| Etapa / alvo | Resultado | Evidência |
|---|---|---|
| `git status --short` | **PASS** | árvore limpa (sem `??`, inclusive sem `target-mcp/`); `Cargo.lock` sem diff |
| `cargo fmt --all -- --check` | **PASS** | exit 0, 0 diffs |
| `cargo check --workspace --exclude podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings (4,19 s) |
| `cargo test --workspace --exclude podstack-gui -- --test-threads=2` | **PASS** | **198/198** em 28 suítes (0 falhas/ignorados; antes 196; +2 testes das correções do Review 4) |
| `cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo check -p podstack-gui --all-targets` | **PASS** | exit 0, 0 warnings (0,62 s) |
| `cargo test -p podstack-gui --lib` (2×) | **PASS** | execução 1: **99/99**; execução 2: **99/99** (0 falhas/ignorados) |
| `cargo clippy -p podstack-gui --all-targets -- -D warnings` | **PASS** | **exit 0**, 0 warnings |
| `cargo build -p podstack-gui -p podstack-daemon -p podstack` | **PASS** | exit 0 (4,34 s); binários/sha abaixo |
| `fake-qemu`/`fake-virtiofsd` | **PASS** | `ps`/`pgrep -x fake-qemu` vazios; nenhum `/tmp/.tmp*/bin/fake-qemu`/`fake-virtiofsd`; nada a matar |
| Smoke curto Review 4 | **PASS** | ver evidências abaixo (HOME/XDG/config/sockets temporários) |

**Totais:** non-GUI **198/198** + GUI **99/99 × 2 = 198/198** = **396/396 testes**;
**0 lints** em clippy `-D warnings` (non-GUI e GUI all-targets). Nenhuma falha encontrada.

Binários de `target/debug`:
- `podstack-gui`: 131.473.904 bytes, mtime `2026-12-25 11:04:11 -0300`,
  sha256 `6987591eec38955bd0e3db4b0722bced8325fa443d2efbfb7fb604aa3d0f11eb`.
- `podstackd`: 26.424.464 bytes, mtime `2026-12-25 11:15:54 -0300`,
  sha256 `1dfb5c0da3937f3af707ddd3e3d5d37267c81cff35490cb18e2beb4deb81e34f`.
- `podstack`: 7.539.800 bytes, mtime `2026-12-25 11:15:52 -0300`,
  sha256 `dae05676028e61bc15e4118a5322ffd7e335a41d607b3e05febc144f9b3b24a3`.

### `fake-qemu` vazado?

- **Não.** Ao final de `cargo test --workspace --exclude podstack-gui -- --test-threads=2`
  e do smoke, `ps`/`pgrep` não mostraram `fake-qemu`/`fake-virtiofsd` nem `podstackd` de
  teste remanescente; nenhum `/tmp/.tmp*/bin/fake-qemu` ou `fake-virtiofsd`; nada teve de
  ser morto.

### Smoke curto (daemons temp, HOME/XDG/config/sockets em `mktemp`; dados do usuário intactos)

- **Sockets:** daemon iniciado com `--agent-socket` explícito (`agent.mcp.enabled` default
  false); `control.sock` e `agent.sock` `0600` em dir `0700`.
- **`system status --json` real** (`PODSTACK_PODMAN_SOCKET=/run/user/1000/podman/podman.sock`,
  `podman 6.2.1`): exit 0 — `ok:true`, `state:"ok"`, `engine.mode:"rootless"`,
  `reachable:true`, `version:"6.2.1"`, `apiVersion:"1.44"`.
- **`system status --json` offline** (config/XDG limpos, socket Podman inexistente): exit 0
  — `ok:true`, `state:"ok"`, `reachable:false`, `version:null`, `apiVersion:null`,
  `note:"socket do Podman indisponível"`.
- **`settings.set`/`settings.get`** (`machines.default =
  http://alice:s3cr3tPW@localhost/vm`): set/get exit 0; get devolve
  `http://alice:[REDACTED]@localhost/vm`; o segredo **não** aparece em stdout/stderr;
  `config.json` persistido em modo **`0600`** (850 bytes).
- **`container list --json`**: real → exit 0, `ok:true`, `items:[]`, `total:0`; offline →
  exit 7, `ok:false`, `code:"PODSTACK_ENGINE_UNAVAILABLE"`.
- **`agent install claude-code` (user) + `doctor --json`**: install exit 0; token `0600`
  (65 bytes); `doctor --json` exit 0, `ok:true`, 0 warnings (com `agent.sock` ativo);
  nenhum segredo nos outputs.
- **Projetos temp (dois diretórios, cwd diferente)**: `install --project` em A e B → exit 0,
  ambos `.mcp.json` presentes e duas entradas no manifesto; `uninstall --project` de
  diretório externo → exit 1 com erro claro e sem tocar A/B; `install --project --update` em
  A → exit 0 e B inalterado (mesmo sha256); `uninstall --project` em A → exit 0, remove só A
  e preserva B; nenhum vazamento do segredo nos outputs.
- **`--max-output 50` / `--raw`**: `capabilities --jsonl --max-output 50` → exit 2, stdout
  0 bytes, stderr `erro: --max-output insuficiente para uma linha JSONL válida`;
  `capabilities --json --max-output 50` → exit 0, stdout 29 bytes
  (`{"ok":true,"truncated":true}`); `capabilities --jsonl --max-output 100` → exit 0,
  stdout 93 bytes; `--raw` rejeitado com exit 2 e `PODSTACK_INVALID_PARAMS` em
  `capabilities --json --raw` e `container list --json --raw`; `container list --json
  --max-output 50 --raw` → exit 2, stdout 38 bytes (`{"api":1,"ok":false,"truncated":true}`).
- **MCP (`podstack mcp serve --client claude-code`, `PODSTACK_AGENT_TOKEN_FILE` temp)**: exit 0;
  `tools/list` → **69** tools únicas, primeira `podstack_status`; `tools/call
  podstack_status` → `isError:false`, `structuredContent.ok:true`, `data.state:"ok"`,
  `content` presente.
- **`audit.export` path inválido**: path com `..` → **exit 2** `PODSTACK_INVALID_PARAMS`
  (`Caminho de exportação inválido: o caminho não pode conter '..'`), arquivo não criado;
  path via symlink → **exit 2** (`... o caminho não pode ser um symlink`), vítima permaneceu
  `ORIGINAL`.
- **`contexts.json` (`~/.config/podstack/contexts.json`)**: **ausente antes e depois** de
  testes, clippy, build e smoke; `config.json` real permaneceu com o mesmo hash
  `3557c49cc261178fb7b4835b5c5c768e12b9f10413942923401310a8cd9107a2`.
- **Limpeza:** daemons temp encerrados, temporários e logs de validação removidos; nenhum
  `fake-qemu`/`fake-virtiofsd`/`podstackd` de teste restante; nenhum dado do usuário tocado.

### Não verificado nesta rodada

- Runtime GUI/Wayland, screenshots, QEMU/KVM reais, RPM/DEB; aprovação interativa de tool
  destrutiva via MCP; timings reais de concorrência GUI/daemon.
