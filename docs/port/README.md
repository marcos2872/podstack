# Porte do PodStack para Rust + GPUI — índice executivo

> **Nota (2026-12-25):** o app C++/Qt legado foi removido do repositório; o workspace
> atual contém apenas o porte Rust + GPUI (`crates/`). Os documentos deste diretório
> permanecem como estudo e histórico do porte — inventários e validações antigas citam
> o app anterior como referência.

> **Estado:** estudo de viabilidade e mapeamento concluído em 2026-12-24; decisões D1–D19
> respondidas pelo dono e registradas abaixo. Nenhum código-fonte foi alterado; todos os artefatos
> estão em `docs/port/` (não versionados ainda).
>
> **Objetivo do porte:** app Linux desktop em Rust + GPUI focado em **gerenciar Docker/Podman e
> máquinas virtuais (QEMU/KVM)**, reduzindo a complexidade atual, e **agêntico** — CLI completa,
> servidor MCP que usa a CLI e skill instalável no agente do usuário, com acesso total via MCP
> atrás de política, consentimento e auditoria.

## Relatórios

| # | Arquivo | Conteúdo |
|---|---|---|
| 01 | [`01-inventory-engine.md`](01-inventory-engine.md) | Containers, imagens, volumes, redes, pods, Compose, builds, logs/stats, exec/terminal, prune, registries — 108 funcionalidades |
| 02 | [`02-inventory-machines.md`](02-inventory-machines.md) | VMs QEMU/KVM: ciclo de vida, provisionamento, SSH, arquivos, virtiofs, snapshots, clone, port forwarding, console, export/import, isolamento, k3s — 70 itens |
| 03 | [`03-inventory-platform.md`](03-inventory-platform.md) | Daemon/RPC/CLI, tray, instância única, autostart, notificações, settings (88 chaves), onboarding 7 etapas, coexistência Docker, domínios/HTTPS/Caddy, K8s, updates, logging, i18n, tema, helper/polkit, empacotamento, terminal — 70 itens |
| 04 | [`04-tech-gpui-rust.md`](04-tech-gpui-rust.md) | Estado do GPUI no Linux, crates candidatas, arquitetura, riscos, spikes e esforço |
| 05 | [`05-design-system.md`](05-design-system.md) | Novo design system: princípios, IA/navegação, tokens light/dark, componentes, wireframes, telas de Agentes/MCP, acessibilidade, tokens em Rust |
| 06 | [`06-scope-proposal.md`](06-scope-proposal.md) | Matriz valor × custo × risco (~70 capacidades), pacotes A/B/C, cortes recomendados, riscos agênticos, perguntas abertas |
| 07 | [`07-agentic-cli.md`](07-agentic-cli.md) | Mapa do CLI atual (27 top-level/108 folhas) e dos 155 nomes de método RPC; desenho do novo CLI agent-first e catálogo proposto |
| 08 | [`08-agentic-mcp-skill.md`](08-agentic-mcp-skill.md) | Arquitetura CLI↔MCP↔skill, catálogo de 59 tools fixas (+10 condicionais), política/aprovação/auditoria, skill, UI de agentes, roadmap e testes |
| 09 | [`09-workspace.md`](09-workspace.md) | Fundação do workspace Rust: crates, interfaces congeladas, comandos de build/teste com limites de hardware (GUI GPUI compila separadamente) |

## Números-chave

- Base atual: ~74 mil linhas (~58 mil C++20 + ~15,5 mil QML), 93 arquivos QML, 256 C++/H, 27 testes
  CTest, 12 ADRs, 4 formatos de distribuição (RPM, DEB, Flatpak, AppImage).
- Contrato: 155 nomes de método JSON-RPC (143 operações + 12 `*.unsubscribe`), ~130 na doc; 88
  chaves de settings (44 ocultas, ~30 sem consumidor).
- Camada agêntica proposta: 59 tools MCP fixas + 10 condicionais (Compose/Pods/Build); 20 somente
  leitura, 41 no perfil padrão, 59 no perfil completo.
- MAIORIA do custo **não** está no core Docker+VM, e sim nas bordas: helper root/polkit, updates
  assinados, terminal VT embutido em GPUI, i18n, acessibilidade, empacotamento/testes e agora a
  camada agêntica (~+30% no V1).

## Achados que mais afetam decisões

1. **Terminal não passa pelo daemon hoje:** a GUI lança `podman exec -it` direto (QTermWidget);
   não existe exec TTY por RPC. Em GPUI não há widget de terminal — exige PTY + emulador VT +
   renderização próprios.
2. **Não existe camada de compatibilidade Docker:** o diálogo é Podman/Libpod REST; Docker só
   aparece como leitura read-only no setup. "Gerenciar Docker" precisa ser definido (Podman-only
   vs. Docker Engine real).
3. **Domínios/HTTPS estão inacabados:** helper e daemon têm peças (BindPorts/DnsZone/TrustCa,
   HttpProxy/DnsServer/Caddy), mas não há RPC `domains.*`/`proxy.*` nem comando de CLI.
4. **Muitas settings sem efeito e divergências doc↔código:** `docker.*`, `ssh.*`,
   `machines.forwardPorts`, `autoSuspend`, `telemetry.*` sem consumidor; `meta.json` das VMs é
   escrito mas nunca lido em produção; logs de container descartam stdout/stderr; vários comandos
   documentados não existem.
5. **GPUI 0.3.0 (dez/2026) é pré-1.0**, voltou após 13 meses de hiato, com breaking changes; o kit
   de widgets é de terceiro (`gpui-component`/GPUI Kit 1.0, pin exato). Core já traz Wayland+X11,
   wgpu, cosmic-text, AccessKit, IME, notificações, portais e layer-shell; **não** traz tray SNI,
   barra de menu nativa, webview, terminal nem widgets first-party.
6. **Achados de segurança:** `system.report` pela GUI ignora o default de privacidade
   (`includeLogs=false`); 44 settings ocultas; o RPC não implementa handshake/limites/códigos de
   erro documentados; agente com shell fura o MCP (mesmo UID) — MCP não é sandbox.

## Direções recomendadas pelos agentes (a confirmar)

- **Arquitetura:** reescrever daemon em Rust + GUI GPUI compartilhando crates, em fases, começando
  por um spike de GUI GPUI falando com o `podstackd` C++ atual (contrato JSON-RPC congelado);
  helper pode ficar em C++ até o fim (fronteira D-Bus/polkit estável). Alternativa que corta ~50%
  do esforço: manter daemon/CLI C++ e trocar só a GUI.
- **Escopo:** Pacote **B (V1 recomendado)** — containers/imagens/volumes/redes + Compose básico +
  VMs com SSH/port-forward/arquivos + camada agêntica; cortar K8s, domínios/HTTPS/Caddy, helper
  root/instalação de pacotes, updates assinados, USB/serial/áudio/X11, virtiofs/snapshots/clone/
  export-import, Flatpak/AppImage. Helper root fora do v1. Terminal embutido ou terminal externo
  no v1 (decisão explícita).
- **Design system:** direção "console de bancada" — grafite azulado, índigo para ação/foco, ciano
  só para "vivo", Inter + JetBrains Mono, dark-first com light completo; telas v1: Início,
  Containers (lista+inspetor), Imagens, Volumes, Redes, Máquinas, Detalhe da Máquina,
  Configurações, Agentes (conexões + auditoria), paleta `Ctrl+K`, primeiro uso mínimo.
- **Camada agêntica:** binário único `podstack` com `podstack mcp serve` (stdio); MCP valida schema
  e traduz args → argv canônico do CLI; CLI → `agent.sock` → daemon aplica política/aprovação/
  auditoria. Default **read-only** (`ask` opt-in), exec one-shot e arquivos desligados por default,
  classe privilegiada nunca exposta, consentimento sempre pelo app PodStack (modal; sem GUI = nega),
  auditoria JSONL append-only `0600` com hash-chain e redaction, limites/rate limit, defesas contra
  prompt injection. HTTP loopback só na v3. Skill versionada com o binário, sem download remoto,
  com `doctor`/update/uninstall.
- **Esforço (ordens de grandeza, premissas diferentes):** pacote B 28–40 semanas de 1 dev
  (A: 16–22; C: 65–85); a avaliação técnica estima 2–4 pessoas-ano para o recorte completo com
  qualidade de produção. Divergência vem de premissas (widgets/terminal/acessibilidade/testes);
  validar com spikes antes de comprometer prazo.

## Decisões tomadas pelo dono (2026-12-24)

| # | Decisão | Resposta |
|---|---|---|
| D1 | Arquitetura do porte | Daemon Rust + GUI GPUI em fases; começar com spike GUI GPUI sobre o `podstackd` C++ atual (contrato JSON-RPC congelado); helper C++ até o fim |
| D2 | "Docker" | Podman-only via Libpod; Docker só em detecção/coexistência |
| D3 | Corte definitivo | **Saem:** Kubernetes, domínios/proxy/HTTPS/CA, helper root/polkit + instalação de pacotes, auto-update assinado, Flatpak/AppImage. **Telemetria não foi marcada para sair → permanece** (confirmar se foi intencional) |
| D4 | Pacote de escopo | **B — V1 recomendado** (28–40 sem), porém ampliado pelos itens de D6/D7/D17 (ver "Impacto das decisões") |
| D5 | Terminal embutido | V1 abre **terminal externo** do desktop; VT embutido em GPUI adiado |
| D6 | VMs no V1 | Ficam: ciclo de vida + criação/provisionamento (CPU/mem/disco/cloud-init), SSH/chaves/agente/arquivos, port forwarding, stats/logs, clone/rename/default, snapshots, virtiofs/mounts, export/import `.tar.zst`, modo isolado. **Sai (UI): console serial** |
| D7 | Engine extra no V1 | Ficam: Compose básico, builds single-plataforma, Pods do Podman, prune com prévia + export/import de volumes, exposição LAN de portas (sem abrir firewall), `docker migrate`. **Sai: builds multi-plataforma** |
| D8 | Privilégio | App 100% sem privilégio; firewall e ações root viram instrução ao usuário; nenhum polkit/helper |
| D9 | Distribuição | RPM + DEB, substituindo o pacote C++ **in-place** (mesmos nome/App ID/socket/caminhos), com migração e plano de rollback; piso Fedora 43+ / Ubuntu 24.04+ |
| D10 | Widgets | Aceitar **GPUI Kit (`gpui-component`) 1.x** + fallbacks/componentes próprios |
| D11 | Piso de sistema | Render software (llvmpipe) sem GPU; somente glibc (sem musl/AppImage estático); Wayland prioritário sem restaurar posição de janela; X11 como fallback (suporte pleno a X11 não foi exigido) |
| D12 | Migração de dados | Migrar automaticamente settings/config/SSH keys + VMs existentes (discos/metadados); histórico SQLite/logs descartado |
| D13 | i18n | **rust-i18n** (mesmo mecanismo do GPUI Kit) em todo o app; pt-BR + en-US |
| D13b | Licença | Manter **GPL-3.0-or-later** |
| D14 | Tela inicial | **Home operacional enxuta** no v1 (status, contadores, VMs rodando, ações rápidas, eventos recentes) |
| D15 | Layout | Sim aos três: inspetor fixo em Containers (drawer <1100 px), página própria de detalhe para Máquinas, agrupamento/filtro por projeto Compose |
| D16 | Política padrão do MCP | **`trusted` (acesso total)** desde a primeira ativação; ações destrutivas/alto risco ainda pedem confirmação (desvio da recomendação `read-only` — risco aceito pelo dono) |
| D17 | Tools MCP de alto risco | Todas: exec one-shot, transferência de arquivos, **exec/TTY interativo**, **console serial da VM**, port-forward/túneis, ações destrutivas em massa (sempre com dry-run + aprovação) |
| D18 | Transporte MCP | Somente **stdio local** (`podstack mcp serve`) |
| D18b | Clientes de agente | Claude Code, Codex, pi (`.agents/skills`), Cursor e **opencode** |
| D19 | Instalação da skill | Comando do app (`podstack agent install`) gerando skill/config localmente, com backup, update, doctor e uninstall; sem download remoto |
| D19b | Auditoria | JSONL local `0600` append-only com hash-chain, redaction, retenção 30 dias configurável (7–90), `audit verify` e export manual; agente não tem tool para apagar |

### Impacto das decisões (deltas em relação aos relatórios)

1. **O pacote B ficou maior que o estimado (28–40 sem):** snapshots, virtiofs, clone/rename/default,
   export/import, modo isolado, builds single-plataforma, Pods, prune/volume export-import, exposição
   LAN e `docker migrate` foram todos mantidos; no agêntico entram TTY interativo, console serial,
   port-forward e destrutivas em massa. O esforço real se aproxima do intervalo entre B e C —
   **reestimar após os spikes**. O MVP A não está mais em discussão.
2. **Console serial:** não foi selecionado para a UI das VMs (D6), mas foi selecionado via MCP
   (D17). Como o backend de console serial precisa existir para o MCP, a recomendação é expô-lo
   também na UI da máquina (custo marginal) — **confirmar**.
3. **MCP `trusted` por padrão:** acelera agentes, mas aumenta o risco de prompt injection e ações
   destrutivas. Mitigações preservadas: confirmação de classe destrutiva/alto risco, dry-run em
   massa, redaction, auditoria hash-chain, limites/rate limit, console serial e port-forward só
   com escopo admin. Reavaliar após uso real.
4. **Telemetria:** permaneceu no escopo por não ter sido marcada para sair; se a intenção era
   cortar, remover antes de fechar o V1.
5. **`rust-i18n`:** conferir no spike de UI se o catálogo do app e do GPUI Kit convivem bem e se
   plural/seleção atendem pt-BR/en-US.

## Próximos passos sugeridos

1. Confirmar os dois pontos residuais: **telemetria** (fica ou sai?) e **console serial na UI**
   (expõe, já que o MCP exigirá o backend).
2. Rodar os dois spikes (1–2 dias cada): (a) GUI GPUI 0.3.0 + Wayland/X11/IME/acessibilidade/
   tray `ksni` sobre o `podstackd` atual; (b) daemon Rust mínimo (Libpod + logs) validado por
   contrato.
3. Reestimar o esforço do pacote B ampliado e fechar o recorte normativo do V1 em `docs/port/`,
   criando os documentos do novo produto (architecture, api-rpc, ui-map, settings, security,
   cli-parity) — há divergências doc↔código listadas nos inventários que precisam ser resolvidas
   além de copiadas.
4. Iniciar implementação em branch própria, por fases: fundações/design system → engine →
   machines → agêntico → empacotamento.

## Limitações deste estudo

- Mapeamento estático da doc e do código em 0.1.8; nada foi compilado para Rust/GPUI neste host.
- Itens marcados como "documentado, não encontrado" ou "novo" nos relatórios não existem hoje.
- Estado do ecossistema GPUI/crates verificado na web em 2026-12-24; não foi feito build real nem
  teste de acessibilidade (Orca/AT-SPI), IME (fcitx5), render sem GPU ou bandeja sob
  niri/Noctalia — isso cabe aos spikes.
