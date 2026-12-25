# 04 — Avaliação técnica: porte do PodStack para Rust + GPUI (containers + machines)

> **Data da avaliação:** 2026-12-24. **Escopo pedido:** avaliar um porte completo do PodStack para
> Rust + GPUI focado em **gerenciar Docker/Podman e máquinas virtuais**, mantendo o resto do produto
> (K8s, Compose, builds, domínios/HTTPS, DNS) **fora** deste recorte — essa exclusão é tratada como
> premissa e precisa de confirmação (§8).
>
> **Método:** leitura do repositório (`docs/engineering/*`, ADRs 0001/0003/0005/0009/0012, `src/podman`,
> `src/daemon`, `src/machines`, `src/helper`, `src/gui`, `packaging/`), consulta à API do crates.io
> (2026-12-24), inspeção do código-fonte publicado do `gpui 0.3.0` e do `gpui_platform_linux 0.3.0`,
> e pesquisa web no site/documentação oficial do GPUI, blog do Zed e release notes do GPUI Kit.
> Onde algo não pôde ser verificado em execução (build real do GPUI neste host, Orca/acessibilidade,
> IME, NVIDIA/llvmpipe, bandeja sob niri/Noctalia), isso está **explicitamente marcado**.

---

## 0. Resumo executivo

- **GPUI em dez/2026 é bem mais viável do que em 2025, mas ainda é pré-1.0.** O `gpui 0.3.0` saiu em
  **2026-12-09** junto com a separação para repositório próprio (`zed-industries/gpui`, Apache-2.0),
  após **13 meses sem release** (0.2.2 → 0.3.0). O changelog entre as duas versões é enorme e cheio de
  *breaking changes*. O ecossistema de widgets é **terceirizado**: `gpui-component` (hoje "GPUI Kit")
  chegou a 1.0 em 2026-12-14, pinando exatamente `gpui = "=0.3.0"`.
- **O que o GPUI 0.3.0 já entrega no Linux (verificado no source do crate):** backends Wayland e X11
  (ambos por padrão), renderer `wgpu`, texto via cosmic-text, `AccessKit` ligado por padrão via
  `accesskit_unix`, IME (Wayland `zwp_text_input_v3`, X11 com `xim`), notificações do sistema pelo
  barramento de sessão com ações, diálogos de arquivo via `xdg-desktop-portal` (ashpd), layer-shell
  no Wayland, popups nativos. **Não entrega:** bandeja SNI, barra de menu nativa no Linux
  (`set_menus` só armazena), webview no core, widget de terminal, nem kit de componentes first-party
  permissivo (o `ui` do Zed é GPL e não publicado).
- **Recomendação de arquitetura: (b) reescrever daemon em Rust + GUI GPUI compartilhando crates**,
  executado por fases, **começando por um spike de GUI GPUI falando com o `podstackd` C++ atual**
  (contrato JSON-RPC congelado). O helper `podstack-helper` pode ficar em C++ até o fim, porque a
  fronteira D-Bus `dev.podstack.Helper1` + polkit é estável. A opção (a) "só trocar a GUI" é o menor
  risco inicial, mas **não é a arquitetura final**; (c) monolítico viola o ADR-0001.
- **Maiores riscos técnicos (5):** (1) UI/UX e acessibilidade no GPUI sem biblioteca first-party
  (kit de terceiro recém-1.0, API do core instável); (2) terminal embutido (PTY + emulador VT +
  renderização em GPUI não existem prontos); (3) paridade de machines (QEMU/QMP, cloud-init ISO,
  snapshots, scopes systemd, virtiofsd, export/import); (4) bandeja SNI + ativação de janela no
  Wayland (GPUI não tem tray; ksni resolve o tray, mas `xdg-activation` é incógnita); (5) piso de
  GPU (Vulkan/GL; sem GPU cai em software) e integração de empacotamento/atualização contínua.
- **Ordem de grandeza do porte completo (escopo recortado, com GPUI Kit):** ~**2 a 4 pessoas-ano**
  (heurística, não prazo), concentradas em GUI GPUI, machines e terminal. Detalhes em §6.

---

## 1. Estado do GPUI no Linux (dezembro/2026)

### 1.1 O que mudou de fato

| Fato | Evidência |
|---|---|
| `gpui 0.3.0` publicado em **2026-12-09**; 0.2.2 era de 2025-10-22 | [crates.io API](https://crates.io/api/v1/crates/gpui), [blog do Zed](https://zed.dev/blog/gpui-own-repository) |
| Repositório próprio `zed-industries/gpui`, licença **Apache-2.0**, site e docs em [gpui.rs](https://gpui.rs) | [blog do Zed](https://zed.dev/blog/gpui-own-repository) |
| Família de crates: `gpui`, `gpui-platform`, `gpui_platform_linux`, `gpui_renderer_wgpu`, `gpui_scheduler`, `gpui_macros` — todos `=0.3.0` | deps de `gpui 0.3.0` e `gpui-platform 0.3.0` no crates.io |
| Linux: features padrão `wayland` + `x11`; backend escolhe Wayland se `WAYLAND_DISPLAY` estiver setado, senão X11; **não** faz fallback se o display escolhido falhar | [gpui.rs/docs/platforms/linux](https://gpui.rs/docs/platforms/linux/), `Cargo.toml` do `gpui_platform_linux 0.3.0` |
| Renderer Linux é **wgpu** (Vulkan ou GL); exige Vulkan loader ou driver GL; sem GPU usa software (Mesa/llvmpipe) | README do `gpui 0.3.0`, release notes (#452), `Cargo.toml` (`gpui_renderer_wgpu`) |
| Texto Linux: `cosmic-text` + `font-kit`/fontconfig; antialiasing segue portal/GTK | release notes do GPUI 0.3.0 |
| Acessibilidade: `accesskit 0.24` no core e `accesskit_unix` **habilitado por padrão** no Linux (via feature `wayland`/`x11`); existe opt-out `new_inaccessible` | `Cargo.toml` do `gpui_platform_linux 0.3.0`, `src/window/a11y.rs` do `gpui 0.3.0` |
| IME: Wayland usa `zwp_text_input_v3`; X11 inclui `xim`; só funciona em widgets que implementam `EntityInputHandler` | source do `gpui_platform_linux 0.3.0`, `src/input.rs` do `gpui 0.3.0` |
| Notificações: API `SystemNotification` (ações + callback de resposta) via `org.freedesktop.Notifications` no barramento de sessão | `src/linux/system_notifications.rs` do `gpui_platform_linux 0.3.0` |
| **Sem** bandeja SNI e **sem** barra de menu nativa no Linux: `set_menus` em `gpui_platform_linux` só guarda a lista; global menu via DBusMenu (`com.canonical.dbusmenu`) foi fechado sem merge e a discussão continua aberta | `src/linux/platform.rs:1046`, PR [zed#51321](https://github.com/zed-industries/zed/pull/51321), discussão [gpui#360](https://github.com/zed-industries/gpui/discussions/360) |
| Wayland: layer-shell e `xdg_popup` suportados; `set_bounds` no Wayland **só redimensiona** (não posiciona a janela) | release notes do GPUI 0.3.0 |
| `gpui 0.3.0` é **pré-1.0**: README avisa que releases podem quebrar API e não há MSRV garantido (acompanha o stable) | [README do crate](https://github.com/zed-industries/gpui) |
| `gpui-component 1.1.0` (GPUI Kit) é de **2026-12-21**; 1.0 saiu em 2026-12-14 com backend oficial `gpui = "=0.3.0"` e backend alternativo opcional `gpui-fast` (fork Longbridge) | [release v1.0.0](https://github.com/longbridge/gpui-kit/releases/tag/v1.0.0) |

> **Leitura cética:** o GPUI "existe e funciona" — Zed e o Delta o usam em produção — mas o **contrato
> para terceiros** só foi estabilizado em 0.3.0, há ~2 semanas desta avaliação, depois de um hiato de
> 13 meses. O relatório independente de jul/2026 ([03-gpui.md](https://github.com/GoldStrikeArch/rust-gui-desktop-ecosystem-state/blob/main/report/03-gpui.md))
> descrevia acessibilidade como "efetivamente nada" na 0.2.2; em 0.3.0 ela existe como encanamento
> (AccessKit + accesskit_unix), mas **não há evidência pública de validação com Orca/GNOME** e o
> próprio Zed desligou temporariamente o adaptador em 2026 após panics. Trate acessibilidade como
> "presente, não comprovada".

### 1.2 O que é possível vs. o que precisa ser construído em cima

| Necessidade do PodStack | GPUI 0.3.0 dá pronto? | O que falta construir |
|---|---|---|
| Janela principal, layout flexbox, listas virtualizadas (`uniform_list`/List), foco, teclado, atalhos (`actions!`, keymap) | Sim | — |
| Text input com IME, seleção, undo | Primitivas (`EntityInputHandler`) | Widgets prontos só via GPUI Kit |
| Tabelas, combos, diálogos, tabs, dock, sidebar, formulários, toast | Não (core) | GPUI Kit 1.x ou código próprio |
| Tema claro/escuro e tokens | Detecção de aparência do sistema | Mapear os tokens de `ui-map.md` §10 para o tema do kit |
| Bandeja SNI + DBusMenu | Não | [`ksni`](https://crates.io/crates/ksni) (zbus puro) + reconstrução do menu em mudança de estado (ADR-0009) |
| Notificação de falha/OOM/unhealthy | Sim (`SystemNotification`) | Lógica de cooldown por container (já especificada) |
| Abrir janela a partir da bandeja/instância única | Parcial (`request_attention` no Wayland) | `xdg-activation` no Wayland (provável trabalho extra ou limitação) |
| Diálogos de arquivo (upload/download/export) | Sim (portal `xdg-desktop-portal`/ashpd) | — |
| Menu bar nativo | Não no Linux | Desenhar menu próprio no app ou usar "hamburger" |
| Terminal embutido | Não | PTY (`portable-pty`) + emulador (`alacritty_terminal`) + elemento GPUI de grade |
| Webview | Não no core | Irrelevante: PodStack não usa WebEngine |

### 1.3 Alternativas (trade-off, em um parágrafo)

Se o GPUI se mostrar caro demais no spike, as alternativas realistas em Rust são: **iced** (retido,
estilo Elm, acessibilidade via AccessKit, ecossistema menor de tabelas/ docking), **egui** (immediate
mode, ótimo para ferramentas/diagnóstico, fraco em integração desktop "nativa", IME e acessibilidade),
**Slint** (DSL declarativa, binário pequeno, licença GPL/comercial, bom para apps de sistema, mas
menos "IDE-like" para tabelas/arvores densas) e **Tauri** (UI web em WebKitGTK: reaproveita
conhecimento de front-end, porém o rendering varia com o WebKitGTK do distro, adiciona processo
web e IPC, e não é GPU-nativo). Nenhuma resolve mágica: o custo dominante é reimplementar a UI densa
de IDE (sidebar/lista/inspector/tabelas/terminal), não o framework de janela.

---

## 2. Mapa de crates candidatas por necessidade real

Legenda de esforço: **P** pequeno (dias a ~2 semanas), **M** médio (~3–8 semanas), **G** grande
(~2–6 meses) — ordem de grandeza para 1 pessoa, não prazo. Versões/datas verificadas via API do
crates.io em **2026-12-24**.

### 2.1 Engine (Podman/Docker) e streaming

| Necessidade | Recomendação | Versão / estado | Esforço | Riscos |
|---|---|---|---|---|
| Cliente **Libpod** (`/v{api}/libpod/...`: containers, pods, checkpoint, changes, top, images, volumes, networks) | **Cliente próprio** com `serde`/`serde_json` + `reqwest 0.13` (`ClientBuilder::unix_socket`) ou `hyper 1.x` | reqwest 0.13.5 (2026-09); `unix_socket` desde 0.12.23 (PR #2624) | M | O código atual depende de Libpod (header `libpod-api-version`, pods, checkpoint/restore); nenhum crate cobre Libpod inteiro |
| Cliente **Docker Engine** (se o produto for gerenciar Docker direto) | [`bollard`](https://crates.io/crates/bollard) | 0.22.0 (2026-11-30, ~80M downloads) | M | bollard é API Docker/compat; Podman "first-class" segundo o README, mas cobre o subconjunto compat, não `/libpod` |
| Cliente Podman alternativo | `podman-rest-client` — **não usar** | 0.13.0 (2024-08, parado) | — | Abandonado |
| HTTP local sobre Unix socket | `reqwest`/`hyper`; evitar `hyperlocal` | hyperlocal 0.9.1 (2024-07) | P | `reqwest::unix_socket` cobre o caso; sem dependência extra |
| Logs/stats/events em streaming (follow + backpressure) | `tokio` (1.55) + `bytes_stream` + decodificação NDJSON (`tokio-util::codec::LinesCodec`); `tokio::sync::mpsc` com descarte e `dropped` (contrato §5.1) | maduro | M | Volume de logs; reconexão; não bloquear o executor do GPUI |
| `exec` one-shot (hijack `Upgrade: tcp` / 101) | `hyper` upgrade manual (cliente HTTP) ou reproduzir o mesmo fluxo com socket cru | hyper 1.13.1 | M | O `reqwest` não expõe upgrade de forma simples; testar com `MockPodmanServer` |
| Terminal TTY em container | **Spawnar `podman exec -it` sob PTY** (paridade com a GUI C++ atual, que usa `QTermWidget` + binário `podman`, não RPC hijack) | `portable-pty 0.9.0` (2025-02) gera o PTY | M | Contrato TTY via RPC (`api-rpc.md` §9) não existe hoje; manter fora do RPC reduz risco |

### 2.2 Máquinas (QEMU/KVM, cloud-init, SSH, virtiofsd)

| Necessidade | Recomendação | Versão / estado | Esforço | Riscos |
|---|---|---|---|---|
| QMP (NDJSON sobre socket Unix, handshake + `qmp_capabilities`) | **Cliente próprio** (~300–500 LOC, `serde_json` + `tokio::net::UnixStream`) | crate `qmp` 0.1.1 é imaturo (176 downloads); `qapi` é outra coisa | P/M | Timeouts, limite de 1 MiB/linha, eventos assíncronos vs. respostas (o C++ já resolve isso) |
| QEMU, `qemu-img`, `virtiofsd` | **Binários externos** via `std::process`/`tokio::process` + args tipados (paridade com `QemuCommand`); scope em `systemd-run --user --scope --collect` | virtiofsd 1.15 já é escrito em Rust, mas é **binário**, não biblioteca | M | Ordem de args, lifecycle/limpeza de órfãos, fallback sem `systemd-run`, overrides de teste |
| Cloud-init seed ISO (ISO9660 `cidata`, RR/Joliet, entradas 0600, hash `$6$`) | **Sem crate maduro de escrita ISO9660** (`iso9660`/`cdfs` são leitores, parados em 2023); escrever escritor mínimo próprio ou vendorizar; `sha-crypt 0.6` para o hash `$6$` | `sha-crypt` 0.6.0 (2026-04); `cloud-init` 0.1.0 (2026-06, ~1k dl) só gera configs | M | Volume de boot/teste com QEMU; bytes exatos RR/Joliet; senha nunca em texto claro |
| SSH (terminal, stats one-shot, console, `~/.ssh/config`, agent forwarding, `known_hosts`) | **Continuar usando `openssh-clients`** (paridade total, já é dependência do pacote); opcionalmente `russh` + `russh-sftp` depois | russh 0.67.1 (2026-12-22), russh-sftp 4.0.0 | P (CLI) / M (russh) | Reimplementar config/agent/known_hosts em russh é risco desnecessário para v1 |
| Export/import de máquina (`.tar.zst` com manifesto e checksums) | `tar 0.4` + `zstd 0.14` + `sha2`; validação estrita de entradas (sem links/hardlinks, allowlist, limites) | tar 0.4.47, zstd 0.14.6 | M | Path traversal; validação antes de mover o diretório temporário (já especificado em `security.md` §8) |
| Imagens cloud (download + verificação SHA-256/512 + lock + `.part` atômico) | `reqwest` streaming + `sha2` + `tempfile`; lock com `std::fs::File::lock` (Rust atual) ou `rustix` | rustix 1.1.7 | P | Cache `0700`, arquivos `0600`, retomada/ideempotência |
| Estatísticas de máquina (SSH one-shot `/proc`, `df`) | Igual hoje: SSH com comando fixo, parsing próprio; host stats via `sysinfo 0.40` ou `/proc` direto | sysinfo 0.40.5 | P | Parsing de saída remota; nunca logar bruto |
| Snapshots/renames/clone/default | `qemu-img` CLI + manipulação de `meta.json` e SQLite | — | M | Concorrência por lock de machine; restore destrutivo com confirmação |

### 2.3 Daemon, IPC, sistema e helper

| Necessidade | Recomendação | Versão / estado | Esforço | Riscos |
|---|---|---|---|---|
| Servidor JSON-RPC NDJSON em socket Unix (0600, `SO_PEERCRED`, 8 MiB, subscriptions, handshake `apiVersion`) | **Implementação própria** sobre `tokio::net::UnixListener`/`UnixStream` + `serde_json`; `SO_PEERCRED` via `rustix`/`nix` | `jsonrpsee` é focado em HTTP/WS e não traz o contrato NDJSON nem streams/descarte | M | ~400–600 LOC; testes de contrato com fixtures do daemon C++ |
| Cliente RPC no GUI/CLI | Mesmo crate `podstack-protocol` (tipos + codec) com `tokio` em thread/executor próprio (`gpui_tokio`-style bridge ou canal) | — | P/M | Ponte tokio ↔ executor do GPUI sem bloquear frame; 16 ms de orçamento (`AGENTS.md` §3.7) |
| SQLite (machines, builds, clusters, domains, jobs, settings) | `rusqlite 0.44` (feature `bundled` ou libsqlite3 do sistema), single-writer + `r2d2`/pool se necessário | 0.44.0 (2026-12-10) | M | Reusar **exatamente** o schema de `data-model.md` §4; migrações versionadas; WAL |
| Configurações/validação | `serde` + `serde_json` + `schemars 1` (schema JSON); validação manual como hoje | serde_json 1.0.157 | P | Preservar chaves/defaults de `settings.md` para compatibilidade de `config.json` |
| Logging estruturado, rotação/retensão 7 dias, redaction (ADR-0012) | `tracing 0.1.45` + `tracing-subscriber` + `tracing-appender` + **layer próprio** JSON Lines e redaction | — | M | Rotação por tamanho + diária, teto 200 MB, nunca vazar segredo; redaction por campo e regex |
| systemd de usuário (ativar `podman.socket`) | `zbus 6.8` falando com `org.freedesktop.systemd1` **ou** `systemctl --user` via `Command` | zbus 6.8.0 (2026-12-19) | P | Erros/DBus indisponível; permissões do socket |
| Polkit/DBus (helper e cliente) | `zbus 6.8` + `zbus_polkit 7.1` para `CheckAuthorization` | zbus_polkit 7.1.0 (2026-11-28, ~6M dl) | M | Reimplementar o fallback de subject `callerPid` + validação `/proc/<pid>/status` (T15) e a API `dev.podstack.Helper1` idêntica |
| Helper (recomendado manter em C++ na fase 1) | Sem mudança; cliente Rust fala D-Bus | — | 0 (ou M para reescrever em Rust) | Supervisor SELinux, unit systemd, chaves de release, staging root-owned |
| Segredos/keyring (tokens de update) | `keyring 4.2` ou `secret-service 6.0`/`oo7 0.7`; credenciais de registry continuam em `auth.json` 0600 | keyring 4.2.0 (2026-12-24) | P | Compatibilidade com o que o C++ grava hoje |
| Instância única (`gui.sock`, `show`/`quit`) | Implementação própria (~120 LOC): `UnixListener` 0600 + `SO_PEERCRED`; **não** usar `single-instance 0.3.3` (2021) | — | P | Mesmo caminho/comportamento de hoje para não quebrar autostart |
| Autostart (`.desktop` em `~/.config/autostart`) | `std::fs` + `xdg` dirs (`dirs`/`etcetera`) | — | P | Reconciliar com `app.startAtLogin` |
| Update assinado (manifesto minisign/Ed25519 + SHA-256) | `minisign-verify 0.3.2` (chave `Ed`/`ED`) + `sha2`; manter `ed25519-dalek 3.0` como alternativa | minisign-verify 0.3.2 (2026-12-10) | P | Continuidade de formato com o manifesto C++ atual; `StageUpdate`/`InstallUpdate` no helper inalterados |
| i18n pt-BR/en-US | `fluent 0.17` + `fluent-bundle 0.16` + `unic-langid 0.9` **ou** `rust-i18n 4.2` (usado pelo GPUI Kit) — escolher **um** | fluent 0.17.0 (2025-05) | P/M | Misturar dois sistemas de tradução (kit vs. app) é dívida; pt-BR como fonte |
| Testes | `cargo test` + `insta 1.49` (snapshots de payload RPC/UI) + `proptest 1.12` (parsers/paths) + `#[gpui::test]` (`TestAppContext`) + stub de socket Unix; `cargo-nextest` no CI | insta 1.49.0, proptest 1.12.0 | M (transversal) | Recriar os 27 testes CTest, o gate de 80% e os mocks (`MockPodmanServer`, `MockQmpServer`, `MockHttpServer`) |
| Empacotamento RPM/DEB | Manter spec/control atuais empacotando binários Rust; ou `cargo-generate-rpm 0.21` / `cargo-deb 3.8` | cargo-generate-rpm 0.21.1, cargo-deb 3.8.0 | M | Dependências de runtime mudam (sai Qt/QTermWidget/QML, entra Vulkan/Wayland/fontconfig); scripts `%pre`/`postinst` e SELinux continuam |
| Aparência/tema | `gpui` (portal settings) + tokens de `ui-map.md` §10 | — | P | Contraste AA, escala de fonte 80–150% |

---

## 3. Decisão de arquitetura

### 3.1 Comparação

| Critério | (a) Daemon C++ fica, só GUI em GPUI | (b) Daemon Rust + GUI GPUI compartilhando crates | (c) Monolítico sem daemon |
|---|---|---|---|
| Tempo até protótipo | **Muito curto** (contrato pronto) | Curto para GUI; longo no total | Curto |
| Esforço total | Baixo | Médio/alto (reescreve ~metade do backend) | Baixo/médio |
| Um só toolchain/linguagem | Não (Qt6 + C++20 + Rust) | **Sim** | Sim |
| Compartilhar tipos/protocolo/regras | Não (codegen manual/duplicado) | **Sim** (`podstack-protocol`, `podstack-core`) | Sim |
| Estado sobrevive à janela / jobs longos / tray | Sim | Sim | **Não** |
| CLI e instância única/paridade | Sim | Sim | **Não** (ADR-0001) |
| Reaproveitar testes/contrato | Sim | Sim (API vira spec) | Não |
| Consistência com ADR-0001 | Sim | Sim | **Não** (viola) |
| Risco de regressão de domínio (machines) | Nenhum | Alto (reescrita) | Médio |

### 3.2 Recomendação

**Arquitetura (b), em fases, com o contrato JSON-RPC como espinha dorsal:**

1. **Fase 0 (spike, 1–2 dias, §7):** GUI GPUI mínima como cliente do `podstackd` C++ atual. Valida a
   maior incerteza (GPUI + Linux + tray + streaming) sem tocar no backend.
2. **Fase 1:** extrair `podstack-protocol` (tipos serde + cliente/servidor NDJSON + fixtures de
   contrato) em Rust; GUI GPUI cresce contra o daemon C++ (opção (a) como estado transitório
   **estável** — não é retrabalho, é a metade GUI do produto).
3. **Fase 2:** reescrever o daemon em Rust crate a crate, mantendo o mesmo socket, mesmo
   `apiVersion`/handshake e o mesmo schema SQLite: primeiro `podstack-podman` (libpod + streams +
   `exec`), depois `podstack-machines` (QMP/QEMU/cloud-init/SSH/snapshots/archive), depois
   `podstack-core` (settings, jobs, logs, update check, setup, doctor/report). A GUI não muda de
   contrato; testes de contrato rodam contra os dois daemons.
4. **Fase 3 (opcional):** reescrever o helper em Rust (`zbus` + `zbus_polkit`) mantendo
   `dev.podstack.Helper1`, ações polkit, allowlist, `StageUpdate`/`InstallUpdate` e auditoria — ou
   mantê-lo em C++ indefinidamente, já que é um binário pequeno e isolado por D-Bus.
5. **Fora do escopo recortado:** K8s, Compose, builds e domínios/HTTPS/Caddy/DNS **não** são
   portados. Não existe caminho que "meia-porte" esses módulos: ou ficam no daemon C++, ou são
   removidos do produto Rust (decisão §8).

**Crates compartilhados propostos:**

```
podstack-protocol   # tipos JSON-RPC, erros PODSTACK_*, cliente/servidor NDJSON, apiVersion, fixtures
podstack-podman     # cliente Libpod (+ opcional Docker com bollard), streams, exec, tipos do engine
podstack-machines   # QMP, QemuCommand, CloudInit ISO, SSH, snapshots, archive, stats, scopes
podstack-core       # settings, logging/redaction, jobs, update check, setup, doctor, paths
podstack-helper-client  # proxy D-Bus dev.podstack.Helper1 (zbus)
podstackd           # binário do daemon (tokio)
podstack            # CLI (clap) — opcional na v1
podstack-gui        # binário GPUI (gpui + gpui-platform + gpui-kit + ksni)
podstack-helper     # binário root (C++ hoje; Rust na fase 3)
```

**Modelo de concorrência:** daemon 100% `tokio` (um runtime, tarefas por conexão, canais para
streams, single-writer no SQLite). GUI: executor do GPUI para UI e um runtime `tokio` em thread
própria (ou bridge equivalente ao `gpui_tokio`) comunicando por canais; nenhuma chamada de rede/DB
na thread de render; `cx.notify()` só após aplicar deltas. O requisito de "UI nunca bloqueia >16 ms"
continua sendo o teste de aceite.

**Por que não (a) como arquitetura final:** mantém Qt6/C++/SQLite/libcurl como toolchain obrigatória
do daemon, duplica o contrato em duas linguagens (não só RPC: settings, validação, máquinas) e deixa
o módulo mais denso do domínio (machines, ~11,4k LOC C++) fora do Rust. O ganho de (b) é ter um só
cargo workspace, um só CI de Rust, e o helper/D-Bus como fronteira estável. **Por que não (c):**
perde CLI, tray com janela fechada, jobs que sobrevivem à janela e o motivo de existir do
`podstackd` (ADR-0001).

---

## 4. Contrato e estado atual reaproveitáveis

### 4.1 Manter como especificação (quase sem mudança)

| Artefato | Reuso | Observações |
|---|---|---|
| `docs/engineering/api-rpc.md` | **Spec do protocolo Rust** | Transporte, framing NDJSON, `SO_PEERCRED`, 8 MiB, `system.hello`/`apiVersion`, `ErrorData` (`code`, `remediation`, `retryable`, `traceId`), paginação, notificações, limites §7. **Suprimir** as seções 4.7/4.8/4.9 (compose/build/k8s/domains) do recorte, ou mantê-las como não implementadas. |
| `docs/engineering/data-model.md` | **Spec de schema** | SQLite §4, `config.json` §5, `meta.json` §6, retenção §7, migração §8. Usar `rusqlite` com migrações versionadas lendo o mesmo DB (WAL). |
| `docs/engineering/security.md` | **Invariantes de segurança** | Socket 0600/0700 + `SO_PEERCRED`, paths canônicos/`O_NOFOLLOW`, redaction, imagens cloud com checksum obrigatório, helper allowlisted, sem segredos em argv/log. |
| `docs/engineering/settings.md` | **Spec de settings** | Todas as chaves/defaults/restart mudam de QSettings para `config.json` servido pelo daemon (já é assim). |
| `docs/engineering/ui-map.md` | **Spec de UI** | Layout 3 painéis, estados, tokens §10, atalhos §12, acessibilidade §13, tray §9, onboarding 7 etapas. Reimplementar em GPUI, não copiar QML. |
| `docs/adr/0003-machines-qemu-kvm.md` | **Decisão de máquinas** | QEMU direto, QMP, cloud-init NoCloud, virtiofs, qcow2, scopes próprios. |
| `docs/adr/0009-tray-sni-lifecycle.md` | **Comportamento de tray/instância única** | Reexportar DBusMenu a cada mudança, `gui.sock` com `show`/`quit`, `--hidden`. |
| `docs/adr/0012-update-logging.md` | **Fluxo de update e logs** | Manifesto minisign, runner, `StageUpdate`/`InstallUpdate`, logs JSONL 7 dias com redaction. |

### 4.2 Precisa mudar

| Item | Mudança necessária |
|---|---|
| **Linguagem/runtime do daemon** | `tokio` substitui `QCoreApplication`; `tokio::net::UnixListener` substitui `QLocalServer`; `reqwest`/`hyper` substitui `UnixHttpClient` (libcurl). Contrato e `apiVersion` **não** mudam. |
| **Terminal/exec TTY** | Hoje a GUI abre `podman exec -it`/`ssh` em `QTermWidget`; o TTY via RPC nunca foi implementado (`api-rpc.md` §9). No Rust: manter spawn de binário sob PTY **ou** adicionar `containers.exec.create/write/resize/close` versionando `apiVersion`. Decidir (§8). |
| **Terminal embutido (UI)** | Não há equivalente ao QTermWidget: construir em GPUI (grade de células, cursor, seleção, scrollback, OSC-7/8, mouse) ou abrir terminal externo na v1 (o C++ já tem "Abrir em terminal externo"). |
| **Rootful** | Semântica igual (socket `/run/podman/podman.sock`, badge/aviso), mas o cliente Rust deve detectar permissões/erros do socket do mesmo modo; `system.engineStart` só atua em rootless. |
| **Helper** | Fronteira D-Bus/polkit/SELinux idealmente **idêntica**; se reescrito, recriar `callerPid` + validação `/proc`, rate limits, auditoria e staging root-owned. `security.md` §4.2 é a spec. |
| **Packaging** | Remover `qt6-*`, `qtermwidget`, `kf6-kstatusnotifieritem`, módulos QML e `libarchive`/`libcurl`/`libxcrypt` (se tudo migrar); adicionar runtime do GPUI: `libvulkan1`, `fontconfig`, `libwayland-client`, `libxkbcommon(-x11)`, `libxcb`, `xdg-desktop-portal` (diálogos); manter systemd units, polkit, SELinux, tmpfiles, AppStream, `.desktop`. Ajustar `%pre`/`preinst` (mesmos nomes de binário/serviço, novos processos a encerrar) — `packaging.md` §11. |
| **Update** | Manifesto/assinatura minisign **iguais**; verificação Ed25519 em Rust; chave embutida no helper continua. Pipeline `release.yml` passa a gerar binários Rust (RPM/DEB) e SBOM CycloneDX (cargo-cyclonedx). |
| **Compose/builds/K8s/domains** | Remover handlers, tabelas (`builds`, `build_steps`, `clusters`, `domains`, `jobs` só se não usados), páginas QML e settings correspondentes do produto Rust; atualizar `api-rpc.md`/`data-model.md` se o recorte for definitivo. |
| **Catálogo de traduções** | Migrar `.ts` → Fluent/rust-i18n; pt-BR fonte, en-US catálogo; strings do GPUI Kit têm tradução própria (coordenar). |
| **Testes** | Mocks C++ (`MockPodmanServer`, `MockQmpServer`, `MockHttpServer`, `MockMls`/fixtures) precisam de equivalentes; os 27 CTest e o gate de 80% viram `cargo test` + `llvm-cov`/`tarpaulin`. |

---

## 5. Partes mais difíceis e riscos de plataforma Linux

### 5.1 Top 10 dificuldades do porte

1. **UI densa no GPUI (shell, listas, inspector, tabelas, formulários, diálogos, settings).** O core
   não tem widgets; o kit (`gpui-component 1.1`) é de outro fornecedor, tem 10 dias de 1.0 e fixa
   `gpui = "=0.3.0"`. Sem kit, o esforço da GUI cresce substancialmente. É o maior item de esforço.
2. **Terminal embutido.** `portable-pty` + `alacritty_terminal` resolvem PTY/emulação, mas o
   renderizador tem de ser um elemento GPUI próprio (layout de linha monoespaçada, atlas de glifos,
   seleção, clipboard, IME, scrollback, OSC-7/8, mouse). Nada pronto no ecossistema GPUI equivale ao
   QTermWidget.
3. **Ponte de execução tokio ↔ GPUI + streaming de logs/stats/eventos.** Fan-out, backpressure,
   descarte (`logs.dropped`), reconexão e reconciliação sem provocar repaint por linha nem bloquear
   a UI (16 ms). Fácil de acertar; caro de depurar se não houver testes de carga desde cedo.
4. **Paridade de machines.** QMP, argumentos do QEMU (USB, serial, áudio PipeWire, xhci, vhost-user),
   scopes `systemd-run`, limpeza de órfãos, cloud-init ISO sem crate de escrita, hash `$6$`,
   snapshots qcow2, export/import `.tar.zst` com validação de segurança, virtiofsd. É o módulo de
   domínio mais arriscado (~11,4k LOC C++ atuais).
5. **Bandeja SNI + ativação no Wayland.** `ksni` é bom e puro Rust, mas: (a) atualizar DBusMenu
   reconstruindo o menu (o SNI não emite `aboutToShow`); (b) clicar na bandeja precisa levantar a
   janela — no Wayland só com `xdg-activation`/token, que o GPUI 0.3.0 não expõe diretamente; risco
   de "pedir atenção" em vez de ativar; (c) GNOME exige extensão AppIndicator (já é verdade hoje).
6. **Acessibilidade e IME.** `accesskit_unix` está ligado por padrão, mas os widgets precisam
   declarar nome/role/estado (o kit 1.0 adiciona vários) e não há matriz pública de testes com
   Orca/AT-SPI. IME só funciona em widgets que implementam `EntityInputHandler`; o terminal e campos
   custom exigem cuidado. Deve entrar no spike/PoC como critério explícito.
7. **Pilha gráfica e diversidade de desktop.** GPUI exige Vulkan ou GL; em VM sem GPU cai para
   software (llvmpipe) com custo de CPU; NVIDIA proprietário/PRIME é fonte histórica de bugs; seleção
   Wayland→X11 sem fallback se o display escolhido falhar; fractional scaling depende do compositor;
   no Wayland `set_bounds` só redimensiona (posição da janela não é restaurável como no X11). O
   `UiState` de geometria/abas precisa de plano B (tamanho/estado maximizado, não posição).
8. **Fronteira root (helper/polkit/SELinux) e update assistido.** O truque de subject `unix-process`
   via `callerPid` + validação de `/proc/<pid>/status`, o orçamento de 2 min de polkit, os rate
   limits, a allowlist de pacotes, o staging root-owned e as unidades transientes de update são
   fáceis de portar errado. Manter o helper C++ na fase 1 e reescrever só com testes reais de polkit
   em máquina limpa (o checklist de `security.md` §12 ainda tem itens pendentes inclusive no C++).
9. **Podman rootless + coexistência com Docker.** Ativar `podman.socket` do usuário, negociar
   `libpod-api-version` (Podman ≥4.9 vs ≥5.8), tratar eventos/containers mudando por fora, detectar
   Docker sem removê-lo por padrão (ADR-0008) e escolher entre Libpod (próprio) e bollard (Docker/
   compat). Erros de socket/permissão/rootful precisam de mensagens e remediação equivalentes.
10. **Empacotamento, migração e rollback.** Coexistência com o pacote C++ (mesmos caminhos, units,
    polkit, helper), encerramento de processos no `%pre`/`preinst`, migração de `config.json` e do
    SQLite, continuidade da chave de update e do formato minisign, AppStream/desktop/app ID, SBOM e
    SELinux. Um passo errado aqui quebra o update de quem já usa o produto.

### 5.2 Riscos específicos de Linux (resumo)

| Risco | Impacto | Mitigação/verificação |
|---|---|---|
| API do GPUI pré-1.0 quebra entre versões (0.2.2→0.3.0 foi massivo) | Retrabalho na UI | Pinar `gpui = "=0.3.0"`; passar pelo GPUI Kit (que só sobe GPUI em minor); CI semanal de build |
| Kit de componentes terceiro recém-1.0 (e backend alternativo `gpui-fast`) | Dependência crítica de fornecedor | Preferir API oficial; manter componentes próprios onde o kit não cobrir; revisar licença (Apache-2.0, compatível com GPL-3.0-or-later) |
| Sem tray no GPUI; ativação de janela no Wayland | Regressão de UX vs. Qt/SNI | `ksni` + spike de `xdg-activation` em niri/Noctalia; fallback: notificação aciona "show" |
| GPU obrigatória (Vulkan/GL); llvmpipe em VM/RDP | App lento ou sem janela em ambientes sem GPU | Testar `GPUI_DEVICE_ID`/software; documentar requisito; detectar falha de adapter (mensagem já existe na 0.3.0) |
| Wayland sem posicionamento de janela; CSD/titlebar | `UiState` não restaura posição | Persistir tamanho/maximizado; testar X11 e Wayland |
| Renderização de texto/fontes (cosmic-text vs. Qt), escala fracionária, AA por portal | Diferenças visuais e de layout | Testes de snapshot/visuais; respeitar fontconfig e escala; `app.fontScale` mapeado para rem |
| IME (Wayland text-input-v3 / X11 xim) só em `EntityInputHandler` | Digitação CJK/acentos quebrada em campo ou terminal custom | Usar inputs do kit; testar fcitx5/ibus no spike |
| Acessibilidade (AccessKit presente, validação desconhecida) | Requisito de `ui-map.md` §13 e DoD | Auditar com Orca/accerciser; declarar `aria_*` em todos os controles |
| Diálogos de arquivo dependem de `xdg-desktop-portal` | Upload/download/export falham em sessão mínima | Detectar portal ausente e oferecer caminho alternativo (input de path) |
| Empacotamento: libs dinâmicas de Wayland/X11/Vulkan/fontconfig; glibc apenas | Requisitos de runtime e distros alvo | `ldd` no binário release; testar em Fedora e Ubuntu limpos; evitar musl |
| `WAYLAND_DISPLAY` setado sem compositor (ex.: SSH/sessão mista) | Janela não abre (sem fallback automático) | Tentar `x11` explicitamente via configuração/flag; documentar |
| Atualização: binário maior, rebuilds lentos | Ciclo de release mais pesado | Cache de build (sccache), perfis `release` com LTO leve; medir no CI |

---

## 6. Estimativa de esforço por módulo (ordem de grandeza)

**Premissas:** 1 pessoa sênior Rust/Linux, sem experiência prévia em GPUI; escopo = containers/
imagens/volumes/redes/pods + machines + setup/updates/tray/settings/logs + helper (opcional) + CLI
(opcional); **exclui** K8s, Compose, builds, domínios/HTTPS/DNS; usa **GPUI Kit** para componentes;
o backend atual (CPP, ~57k LOC C++ + 15,5k QML) serve de referência; estimativas são heurísticas
(P ≈ 0,5, M ≈ 1,5, G ≈ 4 pessoa-mês).

| Módulo | Tamanho relativo | LOC Rust esperado | Esforço | Incerteza | Observações |
|---|---|---|---|---|---|
| Workspace, `podstack-protocol`, RPC server/client NDJSON, instância única, autostart | **M** | 3–6k | ~1,5 pm | Baixa | Contrato já escrito; testes de contrato contra o daemon C++ |
| `podstack-podman` (cliente Libpod, tipos, streams, exec one-shot; opcional bollard para Docker) | **M** | 4–7k | ~2 pm | Média | Libpod próprio; many endpoints (containers/images/volumes/networks/pods) |
| `podstackd` core (state store, jobs, settings, logging/redaction, update check, setup, doctor/report) | **G** | 8–12k | ~4 pm | Média | Muito código "chato" e sensível a segurança/compatibilidade |
| `podstack-machines` (QMP, QemuCommand, cloud-init ISO, SSH, snapshots, archive, stats, files, scopes, virtiofsd) | **G** | 12–16k | ~5 pm | **Alta** | Maior bloco de domínio; ISO9660 e QMP próprios |
| Helper em Rust (zbus/zbus_polkit, portas/forwarding, CA/DNS fora do escopo, update, pacotes) | **M** (ou 0 se ficar C++) | 2,5–4k | ~2 pm | Alta (polkit/SELinux) | Só reescrever com testes reais de polkit |
| `podstack-gui`: shell GPUI (sidebar/lista/inspector), telas, tabelas, inspector, settings, logs, activity, onboarding, i18n, tema | **G** | 15–25k | ~6–9 pm | **Alta** | Depende do kit; sem kit, some +50–100% |
| Tray SNI + notificações + single instance + autostart no GUI | **P/M** | 1–2k | ~0,5–1 pm | Média | `ksni` + `SystemNotification` do GPUI |
| Terminal embutido (PTY + emulador + render GPUI) | **G** (ou **P** se só terminal externo) | 4–7k | ~3 pm | **Alta** | Fallback: abrir no terminal externo na v1 |
| CLI Rust (paridade com `cli-parity.md`, `clap`) | **M** (opcional) | 4–6k | ~1,5 pm | Baixa | Pode ser adiado; compartilha protocolo |
| Empacotamento RPM/DEB, update runner/chaves, SELinux, CI/SBOM | **M** | ~0,5k + scripts | ~1,5 pm | Média | Reutiliza muito do pipeline atual |
| Testes, contrato, mocks, carga, cobertura 80% | **G** (transversal) | 10–15k | ~4 pm | Média | Precisa começar cedo; gate de cobertura |

**Soma:** ~55–85k LOC Rust (sem testes) + ~10–15k de testes; **~2,5 a 4 pessoas-ano** (ordem de
grandeza, com incerteza alta). A metade GUI (shell + terminal + tray) e `machines` concentram
~65% do esforço e quase toda a incerteza. A Fase 0–1 (GUI GPUI sobre o daemon C++ atual, sem
catálogo de terminal embutido) já é um produto utilizável e custa ~8–12 pm (ordem de grandeza).

---

## 7. Prova de conceito recomendada (1–2 dias)

**Objetivo:** validar as maiores incertezas antes de qualquer reescrita — GPUI 0.3.0 no desktop
alvo (niri/Noctalia e X11), streaming sobre o daemon existente, tray SNI e renderização de listas
grandes. **Não** é um protótipo de daemon.

### Dia 1 — GUI GPUI falando com o `podstackd` C++ atual

1. Criar crate `poc-gpui` com `gpui = "=0.3.0"`, `gpui-platform` (features `wayland`+`x11`),
   `gpui-kit` (features padrão) e `tokio` + `serde_json`.
2. Subir um `podstackd` de dev isolado (`PODSTACK_CONTROL_SOCKET` em runtime dir próprio) com Podman
   real (rootless) e alguns containers parados/rodando.
3. Implementar `system.hello` → `containers.list` → `containers.start/stop`, com:
   - `UniformList`/`List` de containers com 200+ itens sintéticos + reais;
   - view de logs via `containers.logs.subscribe` (streaming contínuo, buffer limitado, autoscroll);
   - um campo de busca (input do kit) e um diálogo de confirmação.
4. Medir: tempo de cold start, FPS/CPU ocioso, memória RSS, latência de streaming com 1000
   linhas/s, tempo do primeiro build (`cargo build --release`), tamanho do binário e `ldd`.
5. Rodar em: (i) niri + Noctalia (Wayland), (ii) X11, (iii) forçado sem GPU (ex.: `GPUI_DEVICE_ID`
   ou driver software/llvmpipe) e anotar o comportamento; testar tema escuro/claro e escala de fonte.

### Dia 2 — integrações de shell e acessibilidade/IME

6. **Tray:** `ksni` com ícone + menu (lista de containers + Abrir/Sair), reconstruindo o DBusMenu a
   cada mudança; clicar em "Abrir" chama o `gui.sock`/tenta ativar a janela — **medir se o Wayland
   ativa a janela** (se não, registrar a limitação e testar `xdg-activation`).
7. **Notificação:** `SystemNotification` do GPUI ao parar/falhar um container, com ação.
8. **Acessibilidade/IME:** abrir o app com `ACCERCISES`/Orca (ou `accerciser`) e ver se a árvore
   AT-SPI aparece; testar digitação com fcitx5/ibus (se instalado) no input do kit.
9. **Instância única:** socket `gui.sock` 0600 + `SO_PEERCRED` com `show`/`quit`.
10. **Terminal (opcional se sobrar tempo):** `portable-pty` + `podman exec -it` + um elemento GPUI
    mínimo desenhando texto monoespaçado; se o custo de renderização for alto, confirmar o fallback
    "abrir em terminal externo" e registrar a decisão.

### Critérios de sucesso / falha

- **Sucesso:** janela em Wayland e X11; lista de 200+ itens fluida; logs a 1000 linhas/s sem travar
  a UI; tray funcional no Noctalia/niri (clicar ativa janela ou sabemos exatamente o que falta);
  notificação com ação; build release reproduzível com libs listadas; sem crash em software render.
- **Falha/redesenho:** GPUI 0.3.0 instável no desktop alvo (crash/artefato de render, IME inutilizável,
  acessibilidade inexistente de forma bloqueante) sem caminho pelo kit; ou ativação da janela a partir
  da bandeja inviável no Wayland → reavaliar kit/versão do GPUI ou alternativa (iced/Slint/Tauri)
  antes de investir na Fase 1.

**Second spike (depois da GUI, 1–2 dias):** daemon Rust mínimo — protocolo + cliente Libpod +
`system.hello`/`containers.list`/`logs.subscribe` — validado com o mesmo teste de contrato contra a
GUI da Fase 0; e um teste isolado de ISO9660 cloud-init + QMP.

---

## 8. Decisões que o usuário precisa tomar

1. **Escopo definitivo:** o recorte "só Docker/Podman + machines" **remove** Compose, builds, K8s
   e domínios/HTTPS/DNS do produto Rust? Eles ficam no C++ (dois apps), somam ao escopo depois, ou
   saem? Isso muda api-rpc/data-model, settings, packaging e a estimativa.
2. **Arquitetura:** confirmar (b) daemon Rust + GUI GPUI em fases (recomendado) ou (a) manter o
   daemon C++ e só reescrever a GUI? (A Fase 0 é igual nos dois casos.)
3. **Terminal embutido na v1:** construir o terminal GPUI (PTY + emulador + render) ou lançar com
   "abrir em terminal externo" e adiar? Manter o spawn de `podman exec -it`/`ssh` ou criar RPC TTY
   versionado?
4. **Docker nativo:** o app deve gerenciar o Docker Engine diretamente (usar `bollard`, socket
   `/var/run/docker.sock`) ou continua sendo Podman/Libpod como engine e Docker só como coexistência
   na detecção/setup?
5. **Dependência do GPUI Kit:** aceitar `gpui-component`/GPUI Kit 1.x (Apache-2.0, terceiro, pin
   exato do GPUI) como camada de widgets, ou investir em widgets próprios sobre o core? (Recomendo
   aceitar o kit com fallback para componentes próprios onde faltar.)
6. **Piso de sistema/GPU:** exigir Vulkan/GL (com software fallback) e quais distros/versões mínimas
   (Fedora 44+, Ubuntu 24.04+?)? Aceitar que Wayland não restaura posição de janela? Manter glibc
   apenas (sem musl/AppImage estático)?
7. **Helper:** manter o `podstack-helper` em C++ indefinidamente (recomendado na fase 1) ou reescrevê-lo
   em Rust na fase 3? Em qualquer caso, a API D-Bus/polkit fica congelada?
8. **CLI e licença:** CLI Rust na v1 ou só GUI (a CLI pode continuar C++ falando com o daemon Rust)?
   Confirmar manutenção da licença GPL-3.0-or-later (compatível com Apache-2.0 do GPUI/kit e com o
   `ui` GPL do Zed, se algum dia for vendorizado).
9. **Migração:** substituir o pacote C++ in-place (mesmos caminhos/units/socket/SQLite/config,
   permitindo downgrade) ou publicar um pacote novo (ex.: nome/app ID distintos) em paralelo?
   Qual o plano de rollback se o daemon Rust corromper/migrar o DB?
10. **i18n:** `fluent` (melhor para plural/seleção) ou `rust-i18n` (o que o GPUI Kit usa) — ou aceitar
    os dois (app + kit) com catálogos separados?

---

## 9. Fontes e o que não foi verificado

### Fontes web (consultadas em 2026-12-24)

- GPUI — Linux e FreeBSD (deps, backends, Vulkan/GL, portal): <https://gpui.rs/docs/platforms/linux/>
- GPUI — Release Notes (breaking changes, Wayland/notificações, `set_bounds`, AccessKit, wgpu): <https://gpui.rs/docs/reference/release-notes/>
- GPUI — Migração e documentação: <https://gpui.rs/docs/reference/migrations/>, <https://gpui.rs/get-started>
- Zed — "GPUI Has Its Own Repository" (2026-12-09, Apache-2.0, repo próprio): <https://zed.dev/blog/gpui-own-repository>
- crates.io — `gpui 0.3.0` (deps, features, licença, data): <https://crates.io/crates/gpui>, <https://crates.io/api/v1/crates/gpui>
- crates.io — `gpui_platform_linux 0.3.0` (features `wayland`/`x11`, `accesskit_unix`, `ashpd`, `wgpu`): <https://crates.io/crates/gpui_platform_linux>
- README do `gpui 0.3.0` (pré-1.0, MSRV, Apache-2.0): <https://github.com/zed-industries/gpui>
- GPUI Kit (`gpui-component`) 1.0/1.1 (backend oficial `gpui 0.3.0`, `gpui-fast`, acessibilidade, componentes): <https://github.com/longbridge/gpui-kit/releases/tag/v1.0.0>, <https://crates.io/crates/gpui-component>
- GPUI Kit — feature request de system tray (inexistente no kit): <https://github.com/longbridge/gpui-kit/issues/3843>
- GPUI Fast (fork opcional da Longbridge): <https://github.com/longbridge/gpui-fast>
- Avaliação independente do GPUI (jul/2026, inclui histórico de AccessKit, wgpu, ausência de tray/widgets): <https://github.com/GoldStrikeArch/rust-gui-desktop-ecosystem-state/blob/main/report/03-gpui.md>
- Menu global Linux (PR fechado / discussão aberta): <https://github.com/zed-industries/zed/pull/51321>, <https://github.com/zed-industries/gpui/discussions/360>
- AccessKit no GPUI (PR): <https://github.com/zed-industries/zed/pull/56065>
- Renderer wgpu no Linux (PR): <https://github.com/zed-industries/zed/pull/46758>
- Bollard (Docker/Podman API): <https://crates.io/crates/bollard>, <https://github.com/fussybeaver/bollard>
- reqwest `unix_socket` (desde 0.12.23): <https://docs.rs/reqwest/latest/reqwest/struct.ClientBuilder.html>, <https://github.com/seanmonstar/reqwest/pull/2624>
- Crates candidatas (versão/atividade verificadas via API do crates.io): `ksni 0.4.0`, `tray-icon 0.29.0`, `libappindicator 0.10.0`, `zbus 6.8.0`, `zbus_polkit 7.1.0`, `portable-pty 0.9.0`, `alacritty_terminal 0.26.0`, `russh 0.67.1`, `russh-sftp 4.0.0`, `rusqlite 0.44.0`, `fluent 0.17.0`, `fluent-bundle 0.16.0`, `minisign-verify 0.3.2`, `ed25519-dalek 3.0.0`, `notify-rust 4.19.1`, `tokio 1.55.0`, `hyper 1.13.1`, `insta 1.49.0`, `proptest 1.12.0`, `sha-crypt 0.6.0`, `tar 0.4.47`, `zstd 0.14.6`, `cargo-deb 3.8.0`, `cargo-generate-rpm 0.21.1`, `keyring 4.2.0`, `sysinfo 0.40.5`, `rustix 1.1.7`, `nix 0.32.0`, `virtiofsd 1.15.0`, `cloud-init 0.1.0`, `iso9660 0.1.1`, `single-instance 0.3.3`, `fs2 0.4.3`, `hyperlocal 0.9.1`, `podman-rest-client 0.13.0`, `qmp 0.1.1`.

### Verificações locais feitas

- Toolchain Rust presente: `rustc 1.100.1` / `cargo 1.100.1` (compatível com o stable exigido pelo GPUI).
- Repositório: ~56,9k linhas C++ em `src/` (core 6.747, podman 3.998, daemon 11.756, machines 11.449,
  helper 3.354, gui C++ 11.487, cli 6.057, k8s 2.018) + ~15,5k linhas QML em 91 arquivos;
  27 executáveis de teste em `tests/CMakeLists.txt`; contratos em `docs/engineering/api-rpc.md`
  (1.040 linhas), `data-model.md`, `security.md`, `packaging.md`, `settings.md`, `ui-map.md`.
- `src/podman/PodmanClient.cpp` usa `/v{apiVersion}/libpod` + header `libpod-api-version`;
  `exec.cpp` usa POST `/containers/{id}/exec` + hijack `Upgrade: tcp`; a GUI abre terminal via
  binário `podman`/`ssh` (`TerminalWindow`), não via RPC.
- `src/machines/runtime/QemuCommand.cpp` monta QEMU com `-M q35`, KVM/TCG, QMP em socket Unix,
  virtiofs (`vhost-user-fs-pci`), USB xHCI, áudio PipeWire, serial em arquivo; `ProcessScope` usa
  `systemd-run --user --scope --collect` com fallback direto; `QmpClient` é NDJSON próprio.
- `src/helper` usa `QDBusContext` + `QDBusMessage` para polkit; `src/core/helper/HelperClient` fala
  D-Bus; `src/core/update/UpdateManifest.cpp` verifica assinaturas Ed25519/minisign (`Ed`/`ED`).
- `packaging/rpm/podstack.spec` / `packaging/deb/control`: BuildRequires/Depends de Qt6, QTermWidget,
  libarchive, libcurl, libxcrypt; units systemd user/system, polkit, SELinux e tmpfiles presentes.
- Código-fonte do `gpui 0.3.0` e `gpui_platform_linux 0.3.0` baixado do crates.io e inspecionado:
  `set_menus` no Linux só armazena; `SystemNotification` via barramento de sessão; `accesskit_unix`
  em feature padrão; IME `zwp_text_input_v3` no Wayland e `xim` no X11; **nenhuma** referência a
  tray/appindicator; `ashpd` para portal; `gpui_renderer_wgpu` como renderer.

### Não verificado (limitações desta avaliação)

- **Não** compilei nem executei o GPUI 0.3.0 neste host (sem PoC); tempos de build, FPS, uso de
  memória e comportamento em niri/Noctalia/X11/NVIDIA/llvmpipe são hipóteses até o spike.
- **Não** validei acessibilidade real (Orca/AT-SPI), IME (fcitx5/ibus), tray `ksni` sob Noctalia,
  nem ativação de janela no Wayland.
- **Não** testei compatibilidade de `bollard` com a versão de Podman alvo (≥4.9/≥5.8) nem o
  subconjunto Libpod coberto; a recomendação é cliente Libpod próprio.
- A busca web sofreu rate limit em parte das consultas; tudo que não pôde ser confirmado por fonte
  primária (código do crate, docs oficiais, crates.io) está marcado como incerto no texto.
