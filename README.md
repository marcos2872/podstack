<p align="center">
  <img src="assets/podstack-logo.svg" alt="PodStack" width="360">
</p>

<p align="center">
  <img src="assets/podstack-capsule.svg" alt="Símbolo cápsula (principal)" width="64">
  &nbsp;&nbsp;&nbsp;
  <img src="assets/podstack-layers.svg" alt="Símbolo camadas (secundário)" width="64">
</p>

<h1 align="center">PodStack</h1>

<p align="center">
  <a href="https://github.com/marcos2872/podstack/actions/workflows/ci.yml">
    <img src="https://github.com/marcos2872/podstack/actions/workflows/ci.yml/badge.svg" alt="CI">
  </a>
</p>

<p align="center">
  <strong>Containers, VMs Linux e camada agêntica em um app desktop Linux — Rust + GPUI sobre Podman e QEMU/KVM.</strong><br>
  Alternativa Linux ao OrbStack, com daemon de usuário, CLI agent-first, servidor MCP stdio e skill instalável.
</p>

> **Status:** **V1 implementado** no workspace Rust deste repositório — GUI GPUI, `podstackd` (JSON-RPC NDJSON em Unix socket), CLI agent-first (162 comandos), servidor MCP stdio (69 tools), skill instalável para 5 clientes, engine Podman/Libpod (containers, imagens, volumes, redes, pods, Compose, builds) e machines QEMU/KVM (ciclo de vida, SSH, arquivos, port forwarding, snapshots, clone, export/import, virtiofs/9p, isolado).
>
> **Limitações conhecidas:** sem RPM/DEB neste recorte (build pelo fonte, `make build`); helper root/polkit, Kubernetes, domínios/HTTPS/CA, instalação de pacotes e updates assinados estão **fora do escopo** da decisão D3 (ações privilegiadas viram instrução manual); o terminal é externo ao app (D5); a validação visual foi feita com harness e backend mock, e Podman/QEMU reais, runtime GUI em X11/llvmpipe/IME/leitor de tela e operações longas seguem validação manual (ver [`docs/port/15-validation.md`](docs/port/15-validation.md) e [`docs/port/16-visual-validation.md`](docs/port/16-visual-validation.md)).
>
> **Plataforma:** Linux desktop com glibc — Wayland prioritário, X11 como fallback (render software/llvmpipe suportado).
> **Identidade:** projeto independente, sem afiliação com a Orbital Labs. Nenhum asset, ícone ou código proprietário do OrbStack, Docker ou Podman é reutilizado.
>
> **Licença:** GPL-3.0-or-later (ver [`LICENSE`](LICENSE) e [`NOTICE`](NOTICE)).

---

## O que é

O PodStack reúne, em uma única experiência desktop:

- **Containers**: ciclo de vida, logs, estatísticas, terminal externo, arquivos, inspect e JSON.
- **Imagens, volumes, redes e pods** com gestão visual, prune com prévia e export/import.
- **Compose**: projetos agrupados por labels, up/down/restart/stop/start e logs por serviço.
- **Builds** single-plataforma (contexto tar, log e histórico) e exposição LAN de portas sem abrir firewall.
- **Máquinas (VMs)**: criação/provisionamento com cloud-init, SSH/chaves, arquivos, port forwarding, snapshots, clone/rename/default, export/import `.tar.zst`, virtiofs (ou 9p) e modo isolado.
- **Camada agêntica**: CLI completa com saída JSON/JSONL e envelope estável, servidor **MCP stdio** (`podstack mcp serve`), skill e config instaláveis (`podstack agent install`), política, aprovação no app e auditoria local.
- **Rootless por padrão**, sem privilégio: firewall e ações root viram orientação ao usuário; não há helper nem polkit.

**Arquitetura em uma frase:** GUI GPUI + CLI + MCP conversam por JSON-RPC NDJSON sobre Unix sockets com o `podstackd`; o daemon fala com o `podman.socket` via Libpod REST (sem TCP) e controla VMs QEMU/KVM via QMP, `qemu-img` e SSH.

### Caminhos e sockets

| O que | Onde (default) |
|---|---|
| Socket humano | `$XDG_RUNTIME_DIR/podstack/control.sock` (`0600`, dir `0700`) |
| Socket de agente | `$XDG_RUNTIME_DIR/podstack/agent.sock` (`0600`, dir `0700`, `SO_PEERCRED` + token) |
| Settings | `$XDG_CONFIG_HOME/podstack/config.json` (`0600`) |
| Contextos CLI | `$XDG_CONFIG_HOME/podstack/contexts.json` (`0600`) |
| Tokens de agente | `$XDG_DATA_HOME/podstack/agent/tokens/<cliente>.token` (`0600`) |
| Auditoria | `$XDG_STATE_HOME/podstack/agent/audit.jsonl` (`0600`, hash-chain SHA-256) |
| Engine Podman | `$XDG_RUNTIME_DIR/podman/podman.sock` (ou `engine.socket` / `PODSTACK_PODMAN_SOCKET`) |

Overrides úteis: `PODSTACK_CONTROL_SOCKET`, `PODSTACK_AGENT_SOCKET`, `PODSTACK_PODMAN_SOCKET`, `PODSTACK_CONTEXT_FILE`.

---

## Arquitetura em crates

Workspace Cargo em `crates/` (`Cargo.lock` versionado); a GUI é membro do workspace mas fica fora de `default-members` para não pesar em máquinas pequenas.

| Crate | Papel |
|---|---|
| `podstack-protocol` | Contrato JSON-RPC NDJSON: tipos, erros `PODSTACK_*`, framing 8 MiB, `RpcService`/`RpcClient`, envelope CLI/agente |
| `podstack-core` | Fundação: paths XDG/`PODSTACK_*`, redaction, auditoria JSONL `0600` com hash-chain, política/aprovação, settings, operações duráveis, catálogo de capacidades |
| `podstack-podman` | Engine Podman/Libpod REST sobre Unix socket: containers, imagens, volumes, redes, pods, Compose, builds, logs/stats/exec/arquivos, eventos |
| `podstack-machines` | VMs QEMU/KVM: store/metadados, cloud-init, QMP, SSH/SCP, port forwarding, snapshots, clone, export/import, virtiofs/9p, isolado, stats/console |
| `podstack-daemon` | Binário `podstackd`: servidor tokio em `control.sock`/`agent.sock`, `agent.hello`/token, política, aprovação, auditoria, operações |
| `podstack-cli` | CLI agent-first: catálogo de 162 comandos, parser/flags globais, envelopes JSON/JSONL, exit codes, streams e jobs |
| `podstack-mcp` | Servidor MCP stdio: 69 tools (59 fixas + 10 condicionais), validação de schema, tradução tool → argv canônico da CLI |
| `podstack-agent` | `podstack agent install/uninstall/status/doctor/print-config` para Claude Code, Codex, pi, Cursor e opencode |
| `podstack` | Binário único: roteia CLI, `mcp serve` e `agent ...` |
| `podstack-gui` | App desktop GPUI 0.3 (`wayland`/`x11`): Início, Containers, Imagens, Volumes, Redes, Máquinas, Agentes, Configurações, paleta `Ctrl+K` |

---

## Requisitos

- **Rust/Cargo stable** (edition 2021) com `rustfmt` e `clippy`; `make`.
- **Linux glibc** (sem musl/AppImage estático); Wayland prioritário, X11 fallback.
- **Podman rootless** com socket ativo: `systemctl --user enable --now podman.socket`.
- **QEMU/KVM** para máquinas: `qemu-system-x86_64` (ou `aarch64`), `qemu-img`, firmware OVMF (x86_64) / AAVMF (arm64), `/dev/kvm` (fallback TCG). `virtiofsd` é opcional (fallback 9p); `zstd`, `curl`, `ssh`/`scp`/`ssh-keygen` para export/import, imagens de distro e SSH/arquivos.
- **Compose** (opcional): provider `docker-compose` ou `podman-compose`, ou plugin do Compose.
- **Libs de sistema para a GUI** (Ubuntu/Debian):
  ```bash
  sudo apt-get install -y pkg-config \
    libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev \
    libxcb1-dev libxcb-xkb-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
    libx11-dev libfontconfig1-dev libfreetype-dev libvulkan-dev libasound2-dev
  ```
  (Fedora equivale a `pkgconf-pkg-config wayland-devel libxkbcommon-devel libxkbcommon-x11-devel libxcb-devel libX11-devel fontconfig-devel freetype-devel vulkan-loader-devel alsa-lib-devel`.)
- **Docker/Podman engine:** o engine é sempre Podman (Libpod REST); Docker aparece apenas como detecção/coexistência (D2).

---

## Como rodar

```bash
# Limites de hardware (4 cores / ~11 GiB): o Makefile já exporta estes defaults.
export CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0
export CARGO_TARGET_DIR="$PWD/target"

make help              # lista alvos e variáveis
make build-core        # compila podstackd + CLI (sem a GUI)
make test              # testes do workspace sem a GUI (--test-threads=2)
make check             # cargo fmt --check + check + clippy (non-GUI)
make check-gui         # cargo check -p podstack-gui
make test-gui          # testes unitários puros da GUI (--lib)
make build             # compila podstackd, podstack e podstack-gui
make run               # sobe/reusa podstackd e abre podstack-gui
make cli ARGS="system status --json"
```

> **Aviso de hardware:** a GUI (GPUI/wgpu + Wayland/X11) é pesada. **Não rode `cargo build --workspace`** nem compile a GUI sem necessidade; use `CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_TARGET_DIR=...` e prefira `cargo check -p podstack-gui`/`make test-gui` durante o desenvolvimento. `make run` usa `setsid` quando disponível e encerra o daemon que iniciou; `PODSTACK_SKIP_BUILD=1 make run` pula o build.
>
> `make cli`/`make run` aplicam overrides de socket (`PODSTACK_*_SOCKET`) apenas nas receitas; `make test` não é afetado. Para isolar do daemon do sistema, defina `CONTROL_SOCKET=/tmp/podstack-dev.sock` (ou `PODSTACK_CONTROL_SOCKET`).

---

## CLI, MCP e skill

```bash
# CLI (binário único; use `make cli ARGS="..."` para os sockets do Makefile)
target/debug/podstack system status --json
target/debug/podstack capabilities --json          # catálogo local (162 comandos)
target/debug/podstack schema --command container.create --json
target/debug/podstack container ls --json
target/debug/podstack machine ls --json

# Servidor MCP stdio (JSON-RPC NDJSON em stdin/stdout; nunca TCP)
# Registre no cliente ou deixe o `agent install` gerar a config.
target/debug/podstack mcp serve --client claude-code

# Skill + config MCP + token para o cliente do agente
target/debug/podstack agent install claude-code           # ou --client claude-code
target/debug/podstack agent install codex --project
target/debug/podstack agent install claude-code --print   # dry-run sem criar arquivos
target/debug/podstack agent status --json
target/debug/podstack agent doctor --json
target/debug/podstack agent uninstall claude-code
```

Clientes suportados (D18b): `claude-code`, `codex`, `pi`, `cursor`, `opencode` (escopo usuário ou `--project`). O `install` cria/rotaciona token `0600` em diretório `0700`, grava config apontando `PODSTACK_AGENT_TOKEN_FILE` (token nunca inline) e instala a skill localmente — sem download remoto. Política default `trusted` (D16), com ações destrutivas/alto risco exigindo aprovação no app; `read-only`/`ask` estão disponíveis em Configurações → Agentes e MCP. Toda chamada autenticada em `agent.sock` gera auditoria JSONL redigida com hash-chain (retenção default 30 dias, 7–90 configurável).

Exit codes do CLI: `0` ok · `1` erro genérico · `2` uso/validação/confirmação · `3` update check · `4` não encontrado · `5` conflito · `6` permissão/consentimento · `7` daemon/engine indisponível · `8` timeout · `9` cancelado.

---

## Documentação

| Documento | Conteúdo |
|---|---|
| [`docs/README.md`](docs/README.md) | Índice curto da documentação |
| [`docs/port/README.md`](docs/port/README.md) | Índice executivo do porte: objetivos, decisões D1–D19b e relatórios |
| [`docs/port/05-design-system.md`](docs/port/05-design-system.md) | Design system "console de bancada": tokens, componentes, telas, acessibilidade, i18n |
| [`docs/port/07-agentic-cli.md`](docs/port/07-agentic-cli.md) | Desenho do CLI agent-first e catálogo de comandos |
| [`docs/port/08-agentic-mcp-skill.md`](docs/port/08-agentic-mcp-skill.md) | Arquitetura CLI ↔ MCP ↔ skill, política, aprovação, auditoria e segurança |
| [`docs/port/09-workspace.md`](docs/port/09-workspace.md) | Workspace Rust: crates, interfaces congeladas, build e testes com limites de hardware |
| [`docs/port/10-engine.md`](docs/port/10-engine.md) | Engine Podman/Libpod: métodos RPC, streams, erros e limitações |
| [`docs/port/11-machines.md`](docs/port/11-machines.md) | Máquinas QEMU/KVM: métodos, jobs, overrides e limitações |
| [`docs/port/12-cli.md`](docs/port/12-cli.md) | CLI implementada: gramática, flags, saída, exit codes, contextos e testes |
| [`docs/port/13-agentic.md`](docs/port/13-agentic.md) | Camada agêntica implementada: catálogo, MCP, `agent.sock`, skill e testes |
| [`docs/port/14-gui.md`](docs/port/14-gui.md) | GUI GPUI: módulos, tema, shell, backend RPC, telas, i18n e testes |
| [`docs/port/15-validation.md`](docs/port/15-validation.md) | Validação da integração Rust + GPUI (matriz PASS/FAIL e smoke e2e) |
| [`docs/port/16-visual-validation.md`](docs/port/16-visual-validation.md) | Validação visual/UX e auditórios 16a–16e |
| [`docs/port/audits/`](docs/port/audits/) · [`docs/port/reviews/`](docs/port/reviews/) | Auditorias e reviews do porte (histórico e resoluções) |

Os documentos em `docs/port/` incluem inventários e estudos históricos do porte; o app legado foi removido do repositório.

---

## Marca, assets e clean-room

**Marca aprovada:** **cápsula** (símbolo principal) + **camadas** (símbolo secundário). O monograma P e esferas/órbitas, a baleia do Docker, o roxo do Podman e qualquer asset do OrbStack são proibidos.

| Asset | Descrição |
|---|---|
| [`assets/podstack-logo.svg`](assets/podstack-logo.svg) | Lockup horizontal (cápsula + wordmark) |
| [`assets/podstack-capsule.svg`](assets/podstack-capsule.svg) · [`podstack-capsule-mark.svg`](assets/podstack-capsule-mark.svg) | Símbolo principal (cápsula) |
| [`assets/podstack-layers.svg`](assets/podstack-layers.svg) | Símbolo secundário (camadas) |
| [`assets/podstack-capsule-small.svg`](assets/podstack-capsule-small.svg) · [`podstack-capsule-tray.svg`](assets/podstack-capsule-tray.svg) | Cápsula compacta e para bandeja |
| [`assets/podstack-icon.svg`](assets/podstack-icon.svg) · [`assets/png/`](assets/png) | Ícone do app e PNGs 16–512 (inclui bandeja) |
| [`assets/favicon.ico`](assets/favicon.ico) · [`favicon-32.png`](assets/favicon-32.png) | Favicons |
| [`assets/icons/`](assets/icons) | Ícones SVG da UI (traço monocromático) |
| [`assets/fonts/`](assets/fonts) | Inter (OFL-1.1, ver `assets/fonts/OFL.txt`) |
| [`assets/logo.md`](assets/logo.md) · [`podstack_logo_concepts.svg`](assets/podstack_logo_concepts.svg) | Racional histórico dos conceitos de marca |

Créditos de terceiros: dependências Rust em [`Cargo.lock`](Cargo.lock) (cada uma sob sua licença; `gpui` Apache-2.0 etc.) e fontes Inter sob SIL OFL-1.1 (`assets/fonts/OFL.txt`). As skills genéricas vendorizadas em `.agents/skills/` mantêm suas licenças e origem em [`.agents/skills/SOURCES.md`](.agents/skills/SOURCES.md).

---

## Licença

**GPL-3.0-or-later** — texto completo em [`LICENSE`](LICENSE) e aviso em [`NOTICE`](NOTICE).

Copyright (C) 2026 PodStack contributors.

This program is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version. This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.
