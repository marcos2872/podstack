# AGENTS.md — PodStack (Rust + GPUI)

> Leia este arquivo antes de alterar o repositório. Ele descreve o PodStack atual e as regras para agentes e desenvolvedores.

---

## 1. O que é

**PodStack** é o app desktop Linux em **Rust + GPUI** para gerenciar containers (Podman/Libpod), imagens, volumes, redes, pods, Compose e builds, além de máquinas virtuais Linux (QEMU/KVM), com uma camada agêntica completa: CLI agent-first, servidor **MCP stdio** e skill instalável no cliente do agente.

Arquitetura: `podstack-gui` e o binário `podstack` (CLI/MCP/agent) conversam por **JSON-RPC NDJSON sobre Unix socket** com `podstackd`; o daemon fala com o `podman.socket` via **Libpod REST** (sem TCP) e controla VMs com QEMU/KVM (QMP, `qemu-img`, SSH, cloud-init).

**Status:** V1 implementado — engine, machines, daemon, CLI (162 comandos), MCP (69 tools), skill/agent installer, GUI GPUI (Wayland/X11) e validação hermenêutica/visual com fakes e harness. Fora do escopo (D3): helper root/polkit, Kubernetes, domínios/HTTPS/CA, instalação de pacotes e updates assinados. Sem RPM/DEB neste recorte; terminal externo (D5). Podman/QEMU reais, runtime X11/llvmpipe/IME/leitor de tela e operações longas seguem validação manual (ver `docs/port/15-validation.md` e `docs/port/16-visual-validation.md`).

**Licença:** GPL-3.0-or-later (`LICENSE`/`NOTICE`).

---

## 2. Estrutura e documentação

```
crates/
  podstack-protocol/  contrato JSON-RPC NDJSON, erros PODSTACK_*, framing, RpcService/RpcClient
  podstack-core/      paths XDG, redaction, auditoria hash-chain, política, settings, operações, catálogo
  podstack-podman/    engine Podman/Libpod (containers, imagens, volumes, redes, pods, Compose, builds)
  podstack-machines/  VMs QEMU/KVM (cloud-init, QMP, SSH/SCP, portas, snapshots, clone, export/import, virtiofs, isolado)
  podstack-daemon/    binário podstackd: control.sock/agent.sock, política/aprovação/auditoria, operações
  podstack-cli/       CLI agent-first: catálogo, parser, flags globais, envelopes JSON/JSONL, exit codes
  podstack-mcp/       servidor MCP stdio: 69 tools, validação de schema, tool → argv da CLI
  podstack-agent/     agent install/uninstall/status/doctor/print-config (5 clientes)
  podstack/           binário único: CLI, `mcp serve`, `agent ...`
  podstack-gui/       app GPUI 0.3 (Wayland/X11), fora de default-members
docs/
  README.md           índice curto da documentação
  port/               estudo, decisões D1–D19b, contrato implementado, validação, audits/ e reviews/
assets/               marca aprovada (cápsula/camadas), ícones SVG, fontes Inter, PNGs/favicons
Makefile              alvos de desenvolvimento com limites de hardware
Cargo.toml/Cargo.lock workspace (Cargo.lock é versionado)
```

Documentos de referência (edite o existente; não crie documentos paralelos):

| Área | Documento |
|---|---|
| Índice do porte, decisões D1–D19b | `docs/port/README.md` |
| Workspace, crates e interfaces congeladas | `docs/port/09-workspace.md` |
| Design system, tokens, telas e acessibilidade | `docs/port/05-design-system.md` |
| Engine (contrato RPC, erros, limitações) | `docs/port/10-engine.md` |
| Máquinas QEMU/KVM (contrato RPC, jobs, limitações) | `docs/port/11-machines.md` |
| CLI (gramática, flags, saída, exit codes, contextos) | `docs/port/12-cli.md` |
| Camada agêntica (MCP, política, aprovação, auditoria, skill) | `docs/port/08-agentic-mcp-skill.md` e `docs/port/13-agentic.md` |
| GUI GPUI (módulos, tema, backend, telas, i18n) | `docs/port/14-gui.md` |
| Validação funcional/visual e auditorias | `docs/port/15-validation.md`, `docs/port/16-visual-validation.md`, `docs/port/audits/`, `docs/port/reviews/` |

Os documentos `docs/port/01`–`08` e parte dos relatórios/validações são estudo histórico e podem citar o app legado; não os reescreva para “limpar” o histórico.

---

## 3. Build, testes e verificação

Ambiente de referência: Linux com glibc, Rust/Cargo stable, Podman rootless com `podman.socket`; QEMU/OVMF/SSH/virtiofsd opcionais para machines. Máquinas de dev com **4 cores / ~11 GiB**: todo build deve ser econômico.

```bash
export CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0
export CARGO_TARGET_DIR="$PWD/target"

make help                 # alvos e variáveis
make build-core           # podstackd + podstack (sem GUI)
make build                # inclui podstack-gui (pesado)
make run                  # sobe/reusa podstackd e abre a GUI
make cli ARGS='system status --json'
make test                 # cargo test --workspace --exclude podstack-gui -- --test-threads=2
make test-gui             # cargo test -p podstack-gui --lib
make check                # cargo fmt --all -- --check + check + clippy (non-GUI)
make check-gui            # cargo check -p podstack-gui
make clean                # cargo clean (respeita CARGO_TARGET_DIR)
```

Comandos diretos equivalentes (use `timeout` em operações longas):

```bash
cargo fmt --all -- --check
cargo check --workspace --exclude podstack-gui --all-targets
cargo test --workspace --exclude podstack-gui -- --test-threads=2
cargo clippy --workspace --exclude podstack-gui --all-targets -- -D warnings
cargo check -p podstack-gui --all-targets
cargo test -p podstack-gui --lib
cargo clippy -p podstack-gui --all-targets -- -D warnings
```

Regras de build:
- **Nunca** rode `cargo build --workspace` nem compile a GUI sem necessidade; `podstack-gui` fica fora de `default-members` e é membro separado.
- Não commite `target/`, `target-mcp/`, `.env*` nem segredos.
- Testes devem ser herméticos: use `tempfile` e isole `HOME`/`XDG_*`/`PODSTACK_*`; **nunca** toque `~/.config/podstack/contexts.json`/`config.json` reais (use `PODSTACK_CONTEXT_FILE` ou `XDG_CONFIG_HOME`/`XDG_STATE_HOME` temporários).
- Verificação mínima por mudança: fmt + check + testes relevantes + clippy `-D warnings` (non-GUI e, se tocar GUI, GUI), sem warnings novos; smoke e2e quando tocar daemon/CLI/MCP/agent; evidência (comando + resultado) no relatório/PR.

---

## 4. Convenções Rust

- **SPDX:** todo arquivo `.rs` começa com `// SPDX-License-Identifier: GPL-3.0-or-later`.
- Rust 2021, sem `unsafe` novo sem justificativa; RAII e `Result`; sem `unwrap()`/`expect()` em I/O, rede, daemon ou caminhos de produção (testes podem usar).
- **Erros estáveis:** use `PODSTACK_*` (`podstack_protocol`/`podstack_core`) com `code`, `message`, `data.{detail,remediation,retryable,traceId}`; não vaze panic nem mensagem crua do engine. Exit codes do CLI em `docs/port/12-cli.md`.
- **Segredos e redaction:** nunca logar/retornar tokens, senhas, `Authorization`, PEM ou userinfo de URL; use `podstack_core::redact_*` nas saídas/logs. Token de agente só em arquivo `0600` (`token_dir` `0700`), nunca inline em config/argv/log.
- **Sockets e RPC:** `control.sock` e `agent.sock` em dir `0700`, arquivo `0600`, `SO_PEERCRED` mesmo UID, sem TCP. O `agent.sock` exige `agent.hello` com token válido; aplica política → aprovação → auditoria. O `control.sock` é humano e não aplica política de agente.
- **Política e auditoria:** autoridade no daemon/core (`policy::evaluate`); classe 4 e métodos fora do catálogo são sempre negados no `agent.sock`; `agent.allowedLocalPaths` valida caminhos canônicos (rejeita `..`/symlink escape) em mounts/arquivos/exports/Compose/contextos; toda chamada autenticada gera auditoria JSONL `0600` hash-chain redigida (sem saída bruta). Retenção `agent.audit.retentionDays` (7–90).
- **Settings:** `config.json` `0600` com validação de tipo/faixa/enum no core; defaults e schema são a fonte de verdade. Não adicione chave sem schema, default e doc.
- **UI GPUI:** a UI só apresenta; regra de negócio fica no daemon/backend/core. Nada de trabalho pesado na thread da UI (RPC em ator/tokio próprio; a UI nunca bloqueia). Tokens de design (cores, spacing, raios, tipografia, durações) **só** em `crates/podstack-gui/src/theme/` — nenhum hex literal/px mágico fora de `theme/`.
- **i18n:** `rust-i18n` com `locales/pt-BR.json` como fonte e `locales/en-US.json` com paridade de chaves; strings visíveis via `t!`, sem literais hardcoded em telas; nunca `to_uppercase()` em texto traduzido.
- **Acessibilidade e teclado:** `role`/`aria_*`/AccessKit, foco visível, alvos mínimos, `Esc`/`Enter` coerentes, confirmação destrutiva com foco inicial seguro; atalhos globais não roubam campos de texto.
- **Testes:** cubra lógica arriscada (parser, redaction, política/aprovação/auditoria, validações de path/porta, rollback, truncamento UTF-8, schemas MCP, tokens/permissões) com testes herméticos; testes de GUI são puros (`--lib`, sem abrir janela).
- **Nomenclatura:** tipos `PascalCase`; funções/variáveis `snake_case`; constantes `SCREAMING_SNAKE_CASE`; módulos/arquivos descritivos. Siga o estilo do crate vizinho.
- **Contrato e documentação:** mudança de RPC, settings, CLI, MCP/skill, política, auditoria ou GUI atualiza o documento correspondente em `docs/port/` no mesmo PR; interfaces congeladas (`09-workspace.md`) só mudam com coordenação e atualização de todos os consumidores/testes.

---

## 5. Regras inegociáveis

1. **Clean-room.** Proibido copiar código, assets, ícones, textos longos ou layout do OrbStack/Docker Desktop/Podman; marca aprovada = cápsula (principal) + camadas (secundário) em `assets/`. Monograma P, esferas/órbitas, baleia e roxo do Podman são proibidos.
2. **Podman é o engine.** Não reimplemente runtime/rede/storage; containers falam com o Libpod REST via `podman.socket`. Docker é apenas detecção/coexistência (D2).
3. **Rootless por padrão.** Rootful é opt-in explícito (`agent.allowRootful` default `false`); app 100% sem privilégio, sem helper/polkit (D8).
4. **Menor privilégio e consentimento.** Ações destrutivas/alto risco exigem aprovação no app (mesmo em `trusted`); sem GUI = nega; aprovação vinculada a `(client, capability, hash(args))`; não há tool para apagar auditoria.
5. **Sem segredos em log.** Redaction obrigatória; tokens em `0600`; nunca imprimir/retornar segredo em erro, saída ou auditoria.
6. **Escopo.** Não refatore/renomeie/melhore o que a mudança não pediu; sem dependência nova sem justificativa e atualização da doc.
7. **Licença.** GPL-3.0-or-later; dependências/assets precisam ser compatíveis (ver `NOTICE`).

---

## 6. Git, commits e PR

- **Conventional Commits em português:** `feat:`, `fix:`, `docs:`, `refactor:`, `test:`, `build:`, `chore:`. Um commit por mudança lógica; a mensagem explica o **porquê**.
- Trabalhe fora de `main` (protegida), um assunto por branch/PR. Nunca `git push --force` em branch compartilhada.
- Nunca commite `.env*`, segredos, chaves, `target/`, `target-mcp/` ou artefatos locais.
- O PR descreve problema, solução, testes executados (com evidência) e riscos/limitações.

---

## 7. Definição de pronto (DoD)

- [ ] Requisito resolvido e verificado no fluxo afetado.
- [ ] `cargo fmt --all -- --check`, `cargo check`, testes relevantes e `clippy -- -D warnings` verdes (non-GUI e, se GUI, GUI).
- [ ] Teste automatizado cobre o comportamento novo/arriscado (ou justificativa explícita).
- [ ] Documento afetado em `docs/port/` atualizado quando o contrato/comportamento mudou.
- [ ] Nenhum segredo em log/config/saída; permissões `0600`/`0700` preservadas; testes não tocam HOME/XDG reais.
- [ ] Evidência (comando + resultado) registrada no PR.
