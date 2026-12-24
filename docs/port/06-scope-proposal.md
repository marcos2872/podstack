# Proposta de escopo e criticidade — porte do PodStack para Rust + GPUI

> Documento de decisão (não normativo). Objetivo: dar ao dono dados suficientes para decidir **o que
> o app deve ser** depois do porte, sem proselitismo a favor ou contra o porte.
>
> **Base analisada:** `src/` (~74 mil linhas: ~58 mil C++20 e ~15,5 mil QML), `docs/engineering/*`,
> `docs/user/*`, `docs/adr/*` (12 ADRs), `CHANGELOG.md` (0.1.8), `packaging/`, `web/` (18 páginas),
> `tests/` (22 arquivos `test_*.cpp`, suíte QML e de packaging; 27 testes CTest em `AGENTS.md`).
> Superfície atual: **≈130 métodos JSON-RPC** em 17 namespaces, **~88 chaves de setting**,
> **15 métodos allowlisted** no helper root, **~45 comandos de CLI**, 4 formatos de distribuição
> (RPM, DEB, Flatpak, AppImage).
>
> **Requisito acrescentado (camada agêntica):** o app portado terá **CLI completo**, **servidor MCP
> que usa a CLI** e **skill instalável no agente do usuário**, com acesso total via MCP, porém com
> segurança, consentimento e auditoria. Este documento já incorpora essa camada em §1.12, §2, §3,
> §4.5, §5 e §6.
>
> Convenções: **P** = pequeno (≈1–3 sem de 1 dev), **M** = médio (≈3–8 sem), **G** = grande
> (≈2–4 meses ou mais). Complexidade e valor são do **porte** (reescrita), não do código atual.

---

## 0. Resumo executivo

- O PodStack atual entrega **muito mais** do que "gerenciar Docker e VMs": engine de containers,
  VMs QEMU/KVM, Kubernetes em VM e proxy/DNS/HTTPS + plataforma (helper root, updates, onboarding
  com pacotes, tray/SNI, terminal embutido, empacotamento) + site e documentação.
- Boa parte do custo **não está no "core" Docker+VM**, e sim nas bordas: privilégio (helper/polkit),
  assistente de instalação de pacotes, updates com assinatura, terminal VT embutido, i18n,
  acessibilidade, empacotamento por distro e a suíte de testes.
- O requisito agêntico **não é acessório barato**: CLI completa com contrato estável, MCP,
  política de permissões, confirmações, auditoria redigida e skill instalável formam um subsistema
  próprio (≈+30% no V1), e "acesso total" é a parte de maior risco de segurança do produto.
- O tronco de maior valor por unidade de esforço é: **containers/imagens/volumes/redes + Compose
  básico + VMs com SSH/port-forward/arquivos**. É também o que o dono descreveu como foco.
- Recomendação: **Pacote B (V1 recomendado)** — corta Kubernetes, domínios/HTTPS/Caddy, instalação
  de pacotes pelo app, updates assistidos, USB/serial/áudio/X11 e Flatpak/AppImage. Mantém helper
  mínimo (ou nenhum no v1) e o terminal embutido como decisão explícita.
- Na camada agêntica, o B entrega **acesso total atrás de política**: perfil read-only por padrão,
  escrita com confirmação, destrutivas com escopo próprio + aprovação, exec/terminal com escopo
  `exec` explícito, auditoria de tudo. "Acesso total sem fricção" não combinaria com segurança.
- Atalho de custo: **hoje o daemon/CLI já são headless e falam JSON-RPC por Unix socket**; portar
  só a GUI (mantendo `podstackd`/CLI em C++) reduz o esforço do V1 em ~metade (ver §6.1).

---

## 1. Inventário consolidado de capacidades

Legenda de colunas: **Priv.** = depende de privilégio/helper root (S/N); **Externo** = componentes
externos obrigatórios ou relevantes; **Cplx.** = complexidade de porte (Baixo/Médio/Alto);
**Valor** = valor percebido pelo usuário de "Docker + VMs".

### 1.1 Engine de containers

| Capacidade | O que entrega | Priv. | Externo | Cplx. | Valor | Racional |
|---|---|---|---|---|---|---|
| Cliente Libpod REST (Unix socket) | Lista/inspeciona/controla containers, imagens, volumes, redes, pods via `/libpod` | N | Podman + `podman.socket` | Médio | Alto | É a fundação; em Rust há HTTP sobre Unix socket e streams, mas o trabalho é nas nuances de cada endpoint |
| Ciclo de vida de containers | start/stop/restart/pause/unpause/kill/remove/rename/duplicate, lote e por projeto | N | Podman | Médio | Alto | Muitos endpoints, mas regras simples; boa parte é UI de estado |
| Criar container (formulário completo) | Imagem, portas, env, volumes, labels, workdir, user, rede, restart, CPU/mem, pull sob demanda | N | Podman | Médio | Alto | Diálogo cheio de validação; o pull embutido e o tratamento de `IMAGE_NOT_FOUND` são o custo |
| Logs em streaming | Follow, buffer, backpressure/drop, busca, filtro, timestamps, exportar | N | Podman | Médio | Alto | Hijack/stream e coalescência na UI; simples no conceito, detalhado na prática |
| Stats de containers | CPU/mem/rede/disco/PIDs a cada 1–2 s + sparklines 60 s | N | Podman | Baixo | Médio | Subscription simples; gráficos em GPUI são desenho próprio |
| Exec/terminal em container | `exec -it`, TTY, resize, sessão embutida + terminal externo | N | Podman, terminal do host | Alto | Alto | O custo real é o **emulador VT dentro do GPUI** (ver §4.3); o hijack é médio |
| Arquivos do container | Listar, baixar, enviar, barra de caminho, validação de path | N | Podman | Baixo | Médio | Endpoints tar + validação de path; pouca UI |
| Detalhe/Inspect do container | 10 abas: visão geral, logs, stats, info, ambiente mascarado, redes, volumes, arquivos, terminal, JSON | N | Podman | Médio | Médio | Muito valor de "IDE de containers", porém é sobretudo apresentação de dados já obtidos |
| Imagens | Pull, push, tag, untag, prune com prévia, export/load, history, inspect | N | Podman, registry | Médio | Alto | Pull/push com progresso por camada; prune com prévia exige `system.df` |
| Volumes | Criar, clonar, exportar/importar `.tar.zst`, importar do host, prune | N | Podman, `libarchive` (ou crate) | Médio | Médio | Clone/export/import são os casos caros (reflink, tar.zst, manifesto) |
| Redes | Criar/conectar/desconectar/remover; driver, subnet, gateway, IPv6, labels | N | Podman | Baixo | Médio | CRUD direto |
| Pods (Podman) | Criar/start/stop/restart/remover e listar pods do Engine | N | Podman | Baixo | Baixo | Pouco usado em fluxo Docker; barato, mas opcional |
| Compose | Projetos por labels, up/down/restart, logs agregados/por serviço, abrir YAML/diretório | N | `docker-compose`/`podman compose` (binário externo) | Médio | Alto | Valor alto para fluxo Docker; custo é o provider externo e a interpretação de labels/estados |
| Builds | Build via Libpod, multi-plataforma via CLI Podman, histórico SQLite, log/progresso | N | Podman, `binfmt` | Alto | Médio | Multi-plataforma e histórico são complexos; o build simples é médio |
| Exposição LAN de portas | Alternar bind `0.0.0.0`/`127.0.0.1`, aviso e abertura de firewall | **S** (helper `OpenPorts`/`ClosePorts`) | Podman, firewalld/ufw | Médio | Médio | Depende de helper/polkit e de recriar containers antigos |
| Notificações de containers | Falha, OOM, unhealthy com cooldown e toasts | N | `org.freedesktop.Notifications` | Baixo | Médio | Assinar eventos + regras; pouco código |
| Eventos globais / Activity Monitor | Stream de eventos; CPU/mem/rede/disco do host e por container (2 s) | N | `/proc` | Baixo | Baixo | Utilitário; o stream de eventos já é necessário para atualizar a UI |
| Checkpoint/restore (CRIU) | Salvar/restaurar estado de container | N | CRIU (config do host) | Baixo | Baixo | Código pequeno, dependência frágil em rootless; pouco valor no foco |
| Modo rootful (opt-in) | Conexão ao socket `/run/podman/podman.sock` com badge/aviso | N | Podman rootful | Baixo | Médio | Quase só configuração + aviso; manter é barato |
| `docker migrate` | Importação de containers/imagens/volumes de engine existente | N | Docker/Podman CLI | Médio | Baixo | Fluxo de nicho e cheio de casos de borda |

### 1.2 Máquinas virtuais

| Capacidade | O que entrega | Priv. | Externo | Cplx. | Valor | Racional |
|---|---|---|---|---|---|---|
| Criar machine (provisionamento) | Distros cloud pinadas + cache com checksum, qcow2, seed cloud-init, OVMF vars, chave SSH, porta SSH | N | QEMU, `qemu-img`, OVMF, imagens cloud | Alto | Alto | Muitos estágios, download com cancelamento, ISO9660 próprio e hash de senha |
| Ciclo de vida + reconciliação | Start/stop/restart via QMP, scope transiente `systemd-run`, pidfile/`/proc`, TCG sem KVM | N | QEMU, systemd de usuário | Alto | Alto | Processos sobrevivem ao daemon; reconciliação e shutdown gracioso são o custo |
| Cliente QMP | NDJSON sobre socket Unix, comandos com timeout, eventos | N | QEMU | Baixo | Alto | Pequeno e bem delimitado |
| SSH gerenciado | Chave ed25519, bloco em `~/.ssh/config`, `known_hosts`, terminal SSH, `-A` opcional | N | `ssh`/`scp`/`ssh-keygen` | Médio | Alto | Edição atômica de config, quoting e agente são detalhes fáceis de errar |
| Port forwarding | `hostfwd` SSH + portas extras host→guest, protocolo, bind loopback/LAN, rótulo | N | QEMU | Médio | Alto | Reescrita de cmdline + restart + unicidade/validação |
| Mounts virtiofs do host | Compartilhar até 8 diretórios `origem:destino[:ro]` | N | `virtiofsd` (ou 9p fallback) | Alto | Médio | Scope próprio do virtiofsd, permissões, SELinux, fallback; depuração difícil |
| Modo isolado | Rede `restrict=on`, sem mounts/agente, sem LAN | N | QEMU | Médio | Médio | Regras de validação + combinação de flags; valor de segurança |
| Arquivos da machine | Listar, baixar, enviar via SSH/SCP | N | OpenSSH | Médio | Médio | Parsing de `ls`, escapes e transferências com progresso |
| Logs/console serial | Tail do `console.log` (últimos 512 KiB) + follow em stream | N | — | Baixo | Médio | Leitura de arquivo com validação; simples, mas útil para debug |
| Stats da machine | CPU/RAM/disco/rede/IO por SSH one-shot a cada 2 s | N | OpenSSH | Médio | Médio | Comando remoto fixo + parser + subscription |
| Editar recursos | CPU/memória (restart), disco só cresce (`qemu-img resize` offline) | N | `qemu-img`, QEMU | Médio | Médio | Regras de quando parar/reiniciar e validação |
| Clonar / renomear / default | Clone com disco independente, rename sincronizando SSH/default, default do CLI | N | `qemu-img` | Médio | Médio | Vários arquivos e índices para manter coerentes |
| Exportar / importar `.tar.zst` | Arquivo com disco, seed e chaves; manifesto + checksums; progresso/cancelamento | N | `libarchive`/crate, `zstd` | Alto | Médio | Formato versionado, validação de segurança de archive e retomada |
| Snapshots do qcow2 | Criar/listar/restaurar/remover snapshots internos | N | `qemu-img` | Médio | Médio | Operações destrutivas com parada/retomada e lock |
| USB passthrough | Anexar/detachar dispositivos USB do host (`usb-host`) | N | sysfs, grupo/udev | Médio | Baixo | Útil para nicho; validação sysfs e conflitos entre machines |
| Portas seriais | Anexar/detachar `ttyUSB`/`ttyACM` | N | sysfs | Médio | Baixo | Nicho (embarcados); mesmo custo de USB |
| Áudio PipeWire | `on/off` por machine | N | PipeWire | Baixo | Baixo | Uma flag no QEMU e um erro de start |
| X11 forwarding | `ssh -X`/`-Y` com `xauth` | N | `xauth`/X server | Baixo | Baixo | Dois flags e aviso; pouco usado no desktop Wayland |

### 1.3 Kubernetes

| Capacidade | O que entrega | Priv. | Externo | Cplx. | Valor | Racional |
|---|---|---|---|---|---|---|
| Habilitar cluster (k3s em VM) | Provisiona VM dedicada, instala k3s sem Traefik, espera `Ready`, grava kubeconfig isolado | N | QEMU, cloud image, k3s (baixado no guest), SSH | Alto | Baixo | Reusa o stack de VMs, mas é outro fluxo longo com estados e falhas próprias |
| Operar cluster | Listar pods/services, logs, delete, port-forward, contexto | N | `kubectl` remoto via SSH | Alto | Baixo | Tudo via `ssh` + `sudo k3s kubectl`, polling, port-forward persistente |
| Desabilitar/reset | Remover VM, kubeconfig, registro; idempotente | N | — | Médio | Baixo | Job destrutivo com limpeza |
| UI Kubernetes | Página com contexto, pods, services (planejado parcial) | N | — | Médio | Baixo | Tela extra e conceitos próprios (namespaces, pods) que competem com o foco |
| `*.podstack.local` para K8s e contextos por projeto | Planejado, não entregue | — | — | — | — | Escopo já não concluído no app atual |

### 1.4 Domínios / Proxy / HTTPS

| Capacidade | O que entrega | Priv. | Externo | Cplx. | Valor | Racional |
|---|---|---|---|---|---|---|
| Proxy HTTP `*.localhost` | Escuta em loopback (`18080`), roteia por `Host` para porta publicada, página de índice, labels | N | Podman (consulta containers) | Médio | Médio | Um servidor HTTP + resolução por nome; útil, mas não é "Docker + VMs essencial" |
| Detecção automática de porta | Probe `HEAD /` concorrente (300 ms) com cache por container/digest | N | — | Médio | Baixo | Heurística que gera arestas (containers lentos, múltiplas portas) |
| DNS userspace `*.podstack.local` | Servidor DNS em `127.0.0.1:5353` + drop-in no `systemd-resolved` | **S** (helper `InstallDnsZone`) | systemd-resolved | Alto | Baixo | Fluxo não concluído na GUI/CLI; helper + resolved + reversibilidade |
| HTTPS on-demand com Caddy | Caddy filho, CA interna, certificados on-the-fly | Parcial (helper `TrustCa`) | Caddy | Alto | Baixo | Experimental/oculto no app atual; RPC de domínios planejado, não implementado |
| Bind em portas 80/443 | Unidades `podstack-http.socket`/`https.socket` + `systemd-socket-proxyd` | **S** (helper `BindPorts`) | systemd, helper | Médio | Baixo | Existe na API privilegiada, sem fluxo de UI/CLI |
| CA nos containers | Monta CA local read-only nos dois anchors; opt-out por label | N | Podman | Baixo | Baixo | Depende do bloco HTTPS para ter sentido útil |
| RPC `domains.*`/`proxy.*` | Contrato planejado (`api-rpc` §4.9) | — | — | — | — | Nunca implementado; não há código a portar |
| Firewall para LAN/domínios | `OpenPorts`/`ClosePorts` (runtime + permanente) | **S** | firewalld/ufw | Médio | Baixo | Só faz sentido junto com exposição LAN/domínios |

### 1.5 Plataforma / desktop

| Capacidade | O que entrega | Priv. | Externo | Cplx. | Valor | Racional |
|---|---|---|---|---|---|---|
| Tray SNI | Ícone com status, menu (abrir, containers por projeto, activity, settings, sair), fechar-para-tray | N | StatusNotifier/DBusMenu | Médio | Médio | GPUI não tem tray; exige crates de SNI/DBus e reconstrução do menu |
| Instância única | `gui.sock` com `SO_PEERCRED`, `show`/`quit`, `--hidden` | N | — | Baixo | Médio | Pouco código, evita duas janelas; barato de manter |
| Autostart | `.desktop` em `~/.config/autostart` com reconciliação | N | XDG autostart | Baixo | Baixo | Arquivo + um toggle |
| Notificações de desktop | `org.freedesktop.Notifications` + fallback | N | D-Bus | Baixo | Médio | Algumas dezenas de linhas com crate |
| Terminal embutido (VT) | Abas, seleção, copy/paste, resize, cores, sessão em container/machine, "abrir externo" | N | emulador VT (ex.: `alacritty_terminal`), terminal do host | Alto | Alto | **Maior item escondido da UI**; QTermWidget não existe no ecossistema GPUI |
| Design system / tema | Tokens claro/escuro, primitivas (button, modal, tabs, toast, list, inspector), foco visível | N | — | Médio | Médio | 15,5 mil linhas de QML viram componentes Rust+GPUI do zero; o design já está definido |
| Janela, overlays, splitter, estado persistido | 3 painéis, overlays de detalhe, geometria/seção/abas restauradas, SIGTERM salva estado | N | — | Médio | Médio | Recriar comportamento de janela e layout no GPUI |
| i18n pt-BR/en-US | pt-BR fonte, catálogo en-US (1044 entradas), `qsTr` | N | — | Médio | Baixo | Reextrair 1000+ strings e manter catálogo; fácil de subestimar |
| Acessibilidade | `Accessible.name`, foco, contraste AA, ordem de tab, AT-SPI | N | AT-SPI (risco no GPUI) | Alto | Médio | Depende do suporte de acessibilidade do toolkit; acessibilidade não é "de graça" em GPUI |
| Atalhos e Command Palette | Ctrl+K, Ctrl+N/F/B/,, F5, etc., paleta de comandos | N | — | Médio | Médio | Mapa de ações + busca; barato depois que as ações existem |
| Settings dirigido por schema | ~88 chaves, busca, categorias, tipo/enum/faixa, reinício pendente | N | — | Médio | Médio | O schema pode ser reaproveitado via RPC; a UI é um formulário genérico |
| Arquivos nativos / PathField | Diálogo nativo de abrir/salvar/diretório | N | XDG portal | Baixo | Médio | Crates de portal ou GTK; pequeno |
| Logs do app / diagnóstico na UI | Filtro por nível/componente, exportar, limpar, report | N | — | Baixo | Médio | Consome `system.logs`/`report` do daemon |

### 1.6 CLI / daemon

| Capacidade | O que entrega | Priv. | Externo | Cplx. | Valor | Racional |
|---|---|---|---|---|---|---|
| Daemon JSON-RPC (Unix socket) | ≈130 métodos, streams com backpressure, `SO_PEERCRED`, 0600, pools separados | N | — | Alto | Alto | Base de GUI+CLI; o protocolo é simples, os detalhes de concorrência/cancelamento não |
| CLI `podstack` | ~45 comandos (machine, ps, images, volumes, networks, compose, build, config, kube, domain, setup, update, doctor, report…) + `--json` + exit codes | N | — | Alto | Alto | Muitos comandos; paridade com GUI é o que dá scriptabilidade |
| Bootstrap do daemon | Ativação por socket systemd, `ensureRunning`, retry, unmask runtime, handshake | N | systemd de usuário | Médio | Alto | Sem isso a GUI abre "desconectada"; já teve regressões no app atual |
| Persistência | SQLite (WAL, migrações, backup) + `config.json` versionado + `meta.json` por machine | N | SQLite | Médio | Médio | Esquema reaproveitável; migrações precisam ser reimplementadas |
| Jobs, subscriptions e cancelamento | Staging, progresso, cancelamento, reconexão, retomada após fechar janela | N | — | Alto | Médio | É o que faz create/export/import/setup parecerem sólidos |
| Logs estruturados + doctor + report | JSONL, rotação/retenção 7 dias, redaction, checks, report redigido 0600 | N | — | Médio | Médio | Redaction e retenção são requisito de suporte/segurança |
| Shell completions (bash/zsh/fish) | Geração de completions | N | — | Baixo | Baixo | Crate de clap resolve boa parte |

### 1.7 Setup / onboarding

| Capacidade | O que entrega | Priv. | Externo | Cplx. | Valor | Racional |
|---|---|---|---|---|---|---|
| Diagnóstico read-only | Checks de Podman, Docker, QEMU, `/dev/kvm`, OVMF, virtiofsd, systemd, SQLite, Caddy, k3s | N | binários do host | Baixo | Alto | Barato e muito útil; pode ser o onboarding inteiro |
| Ativar `podman.socket` | `systemctl --user enable --now podman.socket` | N | systemd de usuário | Baixo | Alto | Um comando; é o que realmente destrava o usuário |
| Instalar/atualizar pacotes pelo app | Podman, QEMU/OVMF/virtiofsd, Caddy, k3s via helper + polkit, distro-aware | **S** | helper, dnf/apt/pacman | Alto | Médio | Muitas distros/versões, allowlist, polkit, logs; responsabilidade grande |
| Remover Docker (opt-in) | Impacto read-only + remoção confirmada via helper | **S** | helper, gerenciador de pacotes | Médio | Baixo | Coexistência é o padrão; remover pelo app é perigoso e raramente desejado |
| Onboarding em 7 etapas (UI) | Rail, checks, jobs com progresso, bloqueio até obrigatórios | Parcial | — | Médio | Médio | A UI é grande; o valor real está em 2–3 etapas |
| Validação e persistência do setup | `setup.*` (5 chaves), `showOnboarding`, reexecutar via Settings | N | — | Baixo | Baixo | Simples depois que o diagnóstico existe |

### 1.8 Updates

| Capacidade | O que entrega | Priv. | Externo | Cplx. | Valor | Racional |
|---|---|---|---|---|---|---|
| Checagem assinada | Feed minisign/Ed25519 + versão + 6 h de cache + status (`ok/no-feed/...`) | N | rede, minisign | Médio | Baixo | Agradável, mas o gerenciador de pacotes já avisa versão |
| Instalação assistida | Runner `setsid`, helper `StageUpdate`/`InstallUpdate`, unidade transiente, lock global, `state.json`, polkit | **S** | helper, systemd, polkit | Alto | Baixo | Muito código e estados de falha para substituir `dnf upgrade`/`apt upgrade` |
| Logs root do helper | `GetLogs` com auth_admin, cap, redaction | **S** | helper, polkit | Médio | Baixo | Só existe por causa do helper de pacotes/update |
| Scriptlets de pacote (parar/retomar processos) | `preinst`/`postinst`/`%pre`/`%post` que param GUI/daemon/helper e religam | **S** (root no scriptlet) | systemd | Média | Alto | Independente do updater próprio; resolve upgrade com app aberto |

### 1.9 Helper / segurança

| Capacidade | O que entrega | Priv. | Externo | Cplx. | Valor | Racional |
|---|---|---|---|---|---|---|
| Helper D-Bus allowlisted + polkit | 15 métodos declarativos (`InstallPackages`, `OpenPorts`, `TrustCa`, `InstallDnsZone`, `StageUpdate`, `GetLogs`…), `callerPid`, rate limit, auditoria | **S** | D-Bus system bus, polkit | Alto | Baixo/Médio | Só vale a pena se as funções que o usam forem mantidas; `callerPid`/sessão gráfica é armadilha real |
| Segurança do socket de controle | `0600`, dir `0700`, `SO_PEERCRED`, limites, timeout, sem TCP | N | — | Baixo | Alto | Barato e inegociável |
| Segredos e redaction | Chaves 0600, chaves SSH, `config.json` 0600, proxy mascarado, redaction em log/report | N | — | Médio | Alto | Fácil de errar em Rust também; precisa de testes |
| Firewall LAN | Abrir/fechar portas em firewalld/ufw, reverter abertura parcial | **S** | firewalld/ufw | Médio | Baixo | Só com exposição LAN; pode virar orientação na doc |
| SELinux/AppArmor | Módulo mínimo para helper/portas/CA, não validado em enforcing | **S** | SELinux | Médio | Baixo | Pode ficar para depois do v1; não bloqueia Fedora em permissive |
| `podstack doctor` de segurança | Detecta socket errado, helper sem uso, CA órfã, portas LAN, containers privileged | N | — | Baixo | Médio | Reusa os checks do diagnóstico |
| Telemetria opt-in | Categorias desligadas por padrão | N | endpoint TLS | Baixo | Baixo | Ninguém pediu; cortar reduz superfície |
| XDG/portal, `xdg-terminal-exec` | Abrir terminal externo sem shell, prioridades do desktop | N | desktop do usuário | Baixo | Médio | Pequeno, mas com many-cases por emulador |

### 1.10 Distribuição / packaging

| Capacidade | O que entrega | Priv. | Externo | Cplx. | Valor | Racional |
|---|---|---|---|---|---|---|
| RPM (Fedora, primário) | Spec, unidades systemd, polkit, dbus, tmpfiles, logrotate, desktop, metainfo, SELinux | S (scriptlets) | Fedora, systemd | Médio | Alto | Caminho principal de instalação; Rust reduz o nº de dependências, mas não o trabalho de spec/scriptlets |
| DEB (Ubuntu 24.04–26.04) | `control`, scripts, qtermwidget vendorizado (deixa de existir em Rust) | S | Ubuntu/Debian | Médio | Médio | Em Rust o DEB fica mais simples (binário estático/único); scriptlets continuam |
| Units systemd (usuário/sistema) | `podstack.socket`/`.service`, hardening, `KillMode`, helper service | S (system unit) | systemd | Médio | Alto | Contrato de ativação e sobrevivência das VMs fora do cgroup |
| Flatpak | Manifesto + permissões; cliente de daemon/helper do host | N | Flatpak | Médio | Baixo | Declarado não-v1 no app atual; manter fora |
| AppImage | Empacotamento demo sem helper/systemd | N | AppImage | Médio | Baixo | Sem helper perde metade do valor; cortar |
| Pipeline de release + SBOM + assinatura | `release.yml`, RPM/DEB/SHA256SUMS, SBOM CycloneDX, manifesto de update | Parcial (GPG/minisign) | GitHub Actions | Médio | Médio | Sem updater próprio ainda vale para publicar pacotes e SBOM |
| Instalação limpa automatizada | Container Fedora/Ubuntu descartável + checklist manual | N | Podman | Médio | Médio | Precisa ser refeito para os novos binários/units |
| Suíte de testes (~27 CTest) | Mocks de Libpod/QMP/HTTP, testes de RPC, contract, CLI, máquinas, setup, QML, packaging; gate 80% | N | — | Alto | Alto | **Não é portável**: a maior parte vira reescrita do zero |
| Docs de engenharia e usuário (10 + 5 + 12 ADRs) | Contratos, segurança, settings, CLI, troubleshooting | N | — | Médio | Médio | Reaproveitável como especificação; terá de ser revisada para o novo contrato |

### 1.11 Site / web

| Capacidade | O que entrega | Priv. | Externo | Cplx. | Valor | Racional |
|---|---|---|---|---|---|---|
| Site estático (18 páginas) + `web_build.py --check` | Landing, features, docs, install, troubleshooting; validação no CI | N | `python` | Baixo | Baixo | Conteúdo texto/HTML; atualizar depois que o produto mudar |

### 1.12 Camada agêntica (CLI completa, MCP, skill, política, auditoria)

| Capacidade | O que entrega | Priv. | Externo | Cplx. | Valor | Racional |
|---|---|---|---|---|---|---|
| CLI completa e estável | Todos os comandos do escopo com `--json`, exit codes estáveis, `--dry-run`/`--yes`, saída sem cor quando não-TTY | N | — | Médio | Alto | Base do MCP; exige congelar nomes, flags e erros (hoje ~45 comandos) |
| Servidor MCP (`podstack mcp serve`) | Tools 1:1 com a CLI, schema/descrição, `tools/list`, sessões concorrentes, timeout/cancelamento | N | cliente MCP do agente (stdio) | Médio | Alto | Transporte stdio é simples; o custo é schema, validação e paridade CLI↔tool |
| Skill instalável no agente | `podstack skill install <cliente>` grava instruções + config do MCP no cliente; versão, update, uninstall, doctor | N | Claude Code/Codex/Cursor/etc. | Médio | Alto | Vários clientes e formatos de config; drift de versão e desinstalação limpa |
| Política de permissões/capabilities | Escopos por tool (`read`/`write`/`destructive`/`exec`), perfis (read-only/assistido/total), allow/deny, elevação explícita | N | — | Alto | Alto | "Acesso total" e segurança brigam; exige modelo de capabilities e aprovação |
| Confirmações e dry-run | Preview de impacto, confirmação fora de banda (TTY/token/flag), bloqueio em modo não interativo | N | — | Médio | Alto | Destrutivas (rm, prune, delete, restore, reset) não podem depender de prompt implícito |
| Auditoria de invocações | JSONL append-only 0600: sessão/agente, tool, params redigidos, decisão, resultado, duração, correlation id; `podstack audit ls/export` | N | — | Médio | Alto | Sem isso não se responde "o que o agente fez"; redaction e integridade são o custo |
| Segredos e redaction via MCP | Nunca devolver chaves/env/URLs com credenciais; mascarar por padrão; sem segredos em argv/log/audit | N | — | Médio | Alto | Nova superfície de exfiltração: inspect, env, logs, arquivos, console, config, kubeconfig |
| Limites e contenção | Rate limit, orçamento por sessão, max output, timeouts, cancelamento, sem shell implícito | N | — | Médio | Médio | Evita loops de agente e abuso; define o que "total" significa na prática |
| Exec/terminal via MCP | Executar comando one-shot ou abrir sessão TTY em container/machine | N | Podman, terminal externo | Alto | Alto | Shell remoto é o tool mais poderoso e perigoso; TTY interativo via MCP é caro |
| Port-forward / console / arquivos | Abrir túnel host→guest, ler console serial, upload/download de arquivos | N | QEMU/SSH/Podman | Médio | Médio | Console e túnel expõem dados do guest; arquivos ampliam exfiltração |
| Ações destrutivas expostas | delete/remove/prune/snapshot restore/reset como tools | N | — | Médio | Médio | Precisam de escopo destrutivo + confirmação; ausentes no perfil read-only |

---

## 2. Matriz de decisão

Valor e custo em três níveis. **Risco** = chance de atrasar/instabilizar o v1 ou de criar
superfície de segurança/manutenção. Recomendação: **Manter no v1**, **Adiar** (pós-v1) ou **Cortar**.

| Capacidade | Valor | Custo de porte | Risco | Recomendação | Justificativa curta |
|---|---|---|---|---|---|
| Cliente Libpod + ciclo de vida de containers | Alto | Médio | Médio | Manter no v1 | É o produto; risco concentrado em streams/hijack |
| Criar container + pull sob demanda | Alto | Médio | Baixo | Manter no v1 | Fluxo principal; formulário completo já especificado |
| Logs em streaming | Alto | Médio | Médio | Manter no v1 | Diagnóstico do dia a dia; exige backpressure |
| Stats de containers | Médio | Baixo | Baixo | Manter no v1 | Barato; sparklines próprias em GPUI |
| Exec/terminal embutido | Alto | **Alto** | **Alto** | **Decisão** (manter só se aceitar o custo) | Requer emulador VT no GPUI; alternativa v1: abrir terminal externo |
| Arquivos do container | Médio | Baixo | Baixo | Manter no v1 | Barato e útil |
| Detalhe/Inspect (abas) | Médio | Médio | Baixo | Manter no v1 (subset) | Manter Info/Logs/Stats/Inspect; abas extras opcionais |
| Imagens (pull/push/prune) | Alto | Médio | Médio | Manter no v1 | Uso diário de Docker |
| Volumes (básico) | Médio | Baixo | Baixo | Manter no v1 | CRUD + prune; clone/export/import adiar |
| Volumes clone/export/import | Baixo | Médio | Baixo | Adiar | Reflink/tar.zst/manifesto não são essenciais |
| Redes | Médio | Baixo | Baixo | Manter no v1 | CRUD simples |
| Pods (Podman) | Baixo | Baixo | Baixo | Adiar | Público de Docker quase não usa; barato depois |
| Compose (up/down/logs) | Alto | Médio | Médio | Manter no v1 | Alto valor para Docker; provider externo é o risco |
| Builds | Médio | Alto | Médio | Adiar (só build simples se sobrar) | Multi-plataforma/histórico são caros; `docker build`/Podman resolve fora |
| Exposição LAN de portas + firewall | Médio | Médio | Médio | Adiar | Depende de helper/polkit para ganho pequeno |
| Notificações de containers | Médio | Baixo | Baixo | Manter no v1 | Baixo custo, boa percepção |
| Activity Monitor / eventos | Baixo | Baixo | Baixo | Adiar | Stream de eventos fica; tela dedicada não |
| CRIU checkpoint/restore | Baixo | Baixo | Alto | Cortar | Dependência frágil, pouco valor |
| Modo rootful | Médio | Baixo | Baixo | Manter no v1 | Quase só configuração + aviso |
| Provisionar machine (create) | Alto | Alto | Alto | Manter no v1 | Pilar do produto; maior item do bloco VM |
| Ciclo de vida/QMP/reconciliação | Alto | Alto | Alto | Manter no v1 | Sem isso a VM não é confiável |
| SSH gerenciado + terminal SSH | Alto | Médio | Médio | Manter no v1 | Coração da experiência de VM |
| Port forwarding de machines | Alto | Médio | Baixo | Manter no v1 | Diferencial prático (acessar serviço do guest) |
| Mounts virtiofs | Médio | Alto | Alto | Adiar (ou fallback 9p no v1) | Custo/risco desproporcional ao v1 |
| Modo isolado | Médio | Médio | Baixo | Manter no v1 | Regras de validação simples; valor de segurança |
| Arquivos da machine | Médio | Médio | Baixo | Manter no v1 | Par com o terminal; valor direto |
| Logs/console serial | Médio | Baixo | Baixo | Manter no v1 | Barato e salva debug de boot |
| Stats da machine | Médio | Médio | Baixo | Manter no v1 | Reusa SSH/parser |
| Editar recursos | Médio | Médio | Baixo | Manter no v1 | Esperado em qualquer gerenciador de VM |
| Clone/rename/default | Médio | Médio | Baixo | Adiar (rename/default manter) | Clone é o caro; rename/default é barato |
| Export/import `.tar.zst` | Médio | Alto | Médio | Adiar | Muito código de formato/segurança para uso ocasional |
| Snapshots qcow2 | Médio | Médio | Baixo | Adiar | Útil, mas não essencial no v1 |
| USB / serial / áudio / X11 | Baixo | Médio | Médio | Cortar | Nichos independentes; cortar todos reduz superfície e testes |
| Kubernetes (VM k3s + operação) | Baixo | Alto | Alto | **Cortar** (ou plugin pós-v1) | Outro produto dentro do app; baixo uso no foco Docker+VM |
| Proxy HTTP `*.localhost` | Médio | Médio | Médio | Adiar | Interessante, mas é mais um servidor para manter |
| DNS `*.podstack.local` + Caddy/HTTPS + CA | Baixo | Alto | Alto | **Cortar** | Inacabado no app atual, exige helper e Caddy; maior custo/benefício ruim |
| Bind 80/443 + firewall de domínios | Baixo | Médio | Alto | Cortar | Só existe para o bloco acima |
| Tray SNI | Médio | Médio | Médio | Adiar (ou mínimo: abrir/sair) | GPUI não tem tray; menu completo é trabalho de D-Bus |
| Single instance + autostart | Médio | Baixo | Baixo | Manter no v1 | Barato e evita bugs clássicos |
| Terminal VT embutido | Alto | Alto | Alto | Decisão (ver pergunta §6.3) | Ou investe em VT no GPUI, ou v1 usa terminal externo |
| Design system + tema + overlays | Médio | Médio | Baixo | Manter no v1 | O design já está especificado; só há de ser reescrito |
| i18n pt-BR/en-US | Baixo | Médio | Baixo | Adiar en-US | pt-BR é a fonte; en-US é catálogo a reextrair |
| Acessibilidade (AT-SPI) | Médio | Alto | **Alto** | Manter o básico; auditar depois | Depende do toolkit; não prometer paridade AA no v1 |
| Settings schema-driven | Médio | Médio | Baixo | Manter no v1 | Schema reaproveitável; UI é formulário |
| Logs do app + diagnóstico na UI | Médio | Baixo | Baixo | Manter no v1 | Suporte e depuração |
| Daemon JSON-RPC + streams | Alto | Alto | Alto | Manter no v1 (ou **não portar**) | Se mantiver o daemon C++, some o maior bloco |
| CLI completa | Alto | Alto | Médio | Manter subset no v1 | Priorizar machine/ps/images/volumes/networks/compose/status/doctor/config |
| Bootstrap do daemon/systemd | Alto | Médio | Médio | Manter no v1 | Sem isso o app não abre confiável |
| Persistência SQLite/config | Médio | Médio | Baixo | Manter no v1 | Esquema já documentado; migrações precisam de teste |
| Logs estruturados/report/redaction | Médio | Médio | Médio | Manter no v1 | Segurança e suporte |
| Setup: diagnóstico + ativar socket | Alto | Baixo | Baixo | Manter no v1 | Onboarding inteiro pode ser isto |
| Setup: instalar pacotes via helper | Médio | Alto | **Alto** | **Cortar** | Polkit/distros/allowlist; virar instruções + link |
| Setup: remover Docker | Baixo | Médio | Alto | Cortar | Coexistência é o padrão |
| Onboarding 7 etapas | Médio | Médio | Baixo | Simplificar (3 passos) | Diagnóstico + ação + validar |
| Updates assinados (check) | Baixo | Médio | Baixo | Adiar | Gerenciador de pacotes já notifica |
| Updates assistidos (install + helper) | Baixo | Alto | Alto | **Cortar** | Complexidade altíssima para substituir `dnf/apt upgrade` |
| Helper D-Bus + polkit | Baixo/Médio | Alto | **Alto** | Cortar no v1 (ou mínimo) | Só se mantiver pacotes/portas/CA/update; sem eles, não precisa |
| Segurança do socket + segredos | Alto | Baixo/Médio | Médio | Manter no v1 | Inegociável; exige testes próprios |
| SELinux/AppArmor | Baixo | Médio | Baixo | Adiar | Manter só `context`/`team` se já existir |
| RPM + units + polkit(desktop) | Alto | Médio | Médio | Manter no v1 | Canal principal |
| DEB | Médio | Médio | Baixo | Manter no v1 | Fedora+Ubuntu são o alvo documentado |
| Flatpak / AppImage | Baixo | Médio | Baixo | Cortar | Já não-v1; AppImage perde o helper |
| Release + SBOM + instalação limpa | Médio | Médio | Baixo | Manter no v1 | Qualidade de entrega |
| Suíte de testes (mocks + contract) | Alto | Alto | Alto | Manter no v1 (priorizar) | Sem mocks de Libpod/QMP não há regressão confiável |
| Site (18 páginas) | Baixo | Baixo | Baixo | Adiar atualização | Atualizar só o essencial (install/features) |
| Telemetria opt-in | Baixo | Baixo | Baixo | Cortar | Sem demanda; reduz superfície |
| CLI completa (contrato estável) | Alto | Médio | Médio | Manter no v1 | Requisito do dono e base do MCP; congelar comandos/flags/exit codes |
| Servidor MCP (stdio) | Alto | Médio | Médio | Manter no v1 | Requisito do dono; o risco está em schema/validação e não no transporte |
| Skill instalável + descoberta | Alto | Médio | Médio | Manter no v1 (1–2 clientes) | Valor direto; limitar clientes no v1 evita matriz de configs |
| Política de permissões/capabilities | Alto | Alto | **Alto** | Manter no v1 (essencial) | Sem ela "acesso total" é inaceitável; perfis + elevação explícita |
| Confirmações e dry-run | Alto | Médio | Médio | Manter no v1 | Destrutivas precisam de preview + aprovação fora de banda |
| Auditoria redigida | Alto | Médio | Médio | Manter no v1 | Requisito de segurança/suporte; redaction, retenção e integridade |
| Redaction/segredos via MCP | Alto | Médio | **Alto** | Manter no v1 | Nova superfície de exfiltração; mascarar por padrão |
| Limites/timeout/cancelamento | Médio | Médio | Médio | Manter no v1 | Contenção básica de sessões agênticas |
| Exec/terminal via MCP | Alto | Alto | **Alto** | Adiar (ou só com escopo `exec` explícito) | Tool mais perigoso; one-shot com argv e timeout antes de TTY |
| Port-forward/console/arquivos via MCP | Médio | Médio | **Alto** | Arquivos no v1; port-forward/console com escopo admin | Exposição de dados do guest e túneis de rede |
| Ações destrutivas via MCP | Médio | Médio | **Alto** | Manter só com confirmação + escopo destrutivo | rm/prune/restore são rotina; não podem ser one-click do agente |
| Transporte HTTP local/mTLS | Baixo | Médio | Médio | Adiar | stdio cobre clientes locais; HTTP só se houver multi-cliente remoto |

---

## 3. Pacotes de escopo alternativos

Premissas comuns: 1 dev sênior em Rust, aprendendo GPUI no caminho; Linux Wayland/X11; docs
reaproveitados como especificação; **testes reescritos do zero** (mocks de Libpod/QMP/HTTP). Se o
daemon/CLI C++ for mantido (§6.1), reduza o esforço do backend em ~50% e o pacote C para ~B.

### A) MVP enxuto — "Docker + VMs essencial" (esforço **G**, ≈16–22 semanas)

**Entra**
- Daemon mínimo + GUI: lista/ciclo de vida/criar container, logs, stats, inspect; imagens (pull/rm),
  volumes e redes básicos.
- VMs: criar (distros pinadas), start/stop/restart, SSH (chave + bloco config), terminal via
  **terminal externo**, port forwarding básico (SSH + portas extras), console.log, arquivos (SSH).
- Plataforma: janela única/tema pt-BR, settings essenciais (~25 chaves), instância única,
  autostart, notificações.
- Setup: diagnóstico read-only + "ativar podman.socket" + instruções.
- Distribuição: RPM (ou DEB) + units systemd de usuário; sem helper root; sem tray.
- **Agêntico (total sobre o escopo do A):** CLI completa do escopo A (`--json`, exit codes,
  `--dry-run`), `podstack mcp serve` em stdio cobrindo todas as tools do A, perfil **read-only por
  padrão** com escrita/lifecycle atrás de confirmação e destrutivas atrás de escopo + token/`--yes`,
  auditoria JSONL local com redaction, `skill install` para **um** cliente. Sem exec/terminal, sem
  port-forward/console via MCP, sem transporte HTTP.

**Fica de fora**
Compose, builds, pods, LAN/firewall, helper/polkit, instalação de pacotes, updates, Kubernetes,
domínios/proxy/HTTPS/CA, virtiofs, snapshots, export/import, clone, USB/serial/áudio/X11, tray,
terminal embutido, Activity Monitor, i18n en-US, acessibilidade avançada, Flatpak/AppImage, site,
telemetria, MCP para exec/terminal, port-forward/console, transporte HTTP, múltiplos clientes.

### B) V1 recomendado (esforço **G**, ≈28–40 semanas)

**Entra (além do A)**
- Compose: agrupar por labels, up/down/restart, logs por serviço via provider externo.
- Terminal embutido **como decisão explícita**: se entrar, +4–8 semanas e um VT próprio em GPUI;
  se não, manter "abrir no terminal externo" (recomendado se o prazo for curto).
- Detalhe completo do container (abas de leitura) e da machine (Info/Logs/Stats/Files).
- Volumes: prune e criação; Imagens: push/tag/prune com prévia.
- VMs: editar recursos, modo isolado, logs/console serial em stream, notificações de containers.
- Plataforma: tray **mínimo** (ícone + abrir/sair + status; sem submenus de containers), logs do
  app, Command Palette/atalhos, i18n pt-BR (en-US adiado), acessibilidade básica (foco/teclado/contraste
  AA, sem prometer AT-SPI completo).
- Daemon: JSON-RPC completo para o que existe, streams com backpressure, SQLite/config, bootstrap
  systemd, `doctor` + `report` redigido.
- Distribuição: RPM + DEB + units, scriptlets que param/religam processos no upgrade, release + SBOM.
- Testes: mocks Libpod/QMP/HTTP + contract + CLI + pelo menos um teste E2E com Podman real.
- **Agêntico (acesso total atrás de política, sobre todo o escopo do B):** CLI completa com
  `--json`/`--dry-run`/`--yes` e exit codes documentados; `podstack mcp serve` em stdio com
  `tools/list` + schema para todas as capacidades do B (containers, imagens, volumes, redes,
  compose, VMs, port-forward de VM, arquivos, logs, console); **política de capabilities** com
  perfis `read-only` (default) / `assistido` / `total`, allow/deny por tool, escopos
  `read`/`write`/`destructive`/`exec`; **confirmação fora de banda** (TTY/token/`--yes`) e preview
  para destrutivas; **exec/terminal** apenas com escopo `exec` explícito (one-shot sem shell
  implícito, timeout, sem TTY interativo) ou adiado; **auditoria** JSONL 0600 com sessão/agente,
  params redigidos, decisão, resultado e retenção configurável; **redaction** de segredos em toda
  saída de tool; rate limit e max output; `podstack audit ls/export`; `skill install` com
  `update`/`uninstall`/`doctor` para **2 clientes**; `podstack doctor` valida policy e skill.

**Fica de fora**
Kubernetes, domínios/proxy/HTTPS/CA, helper root e qualquer operação privilegiada (pacotes,
remoção do Docker, firewall LAN, trust de CA, portas 80/443), updates assinados e runner, virtiofs,
snapshots, clone, export/import, USB/serial/áudio/X11, CRIU, builds multi-plataforma,
Flatpak/AppImage, en-US completo, telemetria, MCP interativo/TTY, HTTP/mTLS, >2 clientes.

**Ganhos de corte:** um único processo de usuário, sem root/polkit, sem D-Bus de sistema, sem
Caddy/k3s/docker-compose para rodar, sem estados de update. A superfície de segurança vira
socket `0600` + validação de paths + política/auditoria do MCP.

### C) Paridade completa (esforço **G+**, ≈65–85 semanas)

Entra tudo o que existe hoje, incluindo: Kubernetes (VM k3s), DNS/HTTPS/CA/Caddy com helper,
helper allowlisted com 15 métodos, instalação de pacotes e remoção de Docker, firewall LAN,
updates assinados com runner, virtiofs, snapshots, export/import/clone, USB/serial/áudio/X11,
builds multi-plataforma, CRIU, tray completo, terminal embutido, i18n completo, acessibilidade
AA/AT-SPI, RPM+DEB+Flatpak+AppImage, site e suíte de testes completa com gate de cobertura.
**Agêntico em paridade:** MCP cobre também exec/TTY, console, snapshots, USB/serial, Kubernetes e
operações privilegiadas (com aprovação/polkit); política declarativa em arquivo com quotas por
sessão; transporte HTTP local com autenticação por token/mTLS para múltiplos clientes; export de
auditoria para SIEM; skill para todos os clientes suportados com distribuição assinada.

**Riscos específicos:** (1) o helper reescrito em Rust mantém paridade de polkit/`callerPid` e
passa a ser acionável por agente; (2) o terminal VT em GPUI não tem equivalente maduro ao
QTermWidget; (3) AT-SPI no GPUI pode não existir no nível necessário; (4) 15+ integrações com o
host (systemd, resolved, firewalld, SELinux, Caddy, k3s, QEMU, virtiofsd) precisam ser testadas em
Fedora e Ubuntu; (5) site/doc refletem o novo contrato; (6) a superfície de ataque do agente cresce
para tudo, inclusive root via helper.

---

## 4. Recomendação do agente

### 4.1 Pacote

**Pacote B (V1 recomendado)**, com ajustes condicionais:
- **Terminal embutido** só entra se o dono aceitar o custo (é o item que mais surpreende). Para
  entregar antes, o V1 pode abrir o terminal externo já existente do desktop e evoluir depois.
- **Helper root fora do v1.** Mantém `docker compose` como dependência opcional, mas nenhum
  prompt de senha admin para usar o app.
- **Camada agêntica no B:** CLI completa + MCP stdio + skill para 2 clientes + política de
  capabilities + confirmação/dry-run + auditoria redigida. O "acesso total" fica disponível via
  perfil `total` explícito; o default é `read-only`, e destrutivas exigem escopo + aprovação.
  Exec/terminal via MCP só com escopo `exec` e one-shot (TTY interativo adiado).

Se o objetivo for validar "Rust + GPUI resolve e é mais simples" antes de investir de verdade,
comece pelo **A** (16–22 semanas) e promova capacidades do B conforme uso real.

### 4.2 O que cortar primeiro (em ordem)

1. **Kubernetes** (provisionamento e operação) — maior bloco de baixo valor no foco.
2. **Domínios/Proxy/HTTPS/CA + bind 80/443 + firewall** — inacabado hoje, depende de helper e Caddy.
3. **Helper root + instalação de pacotes + remoção do Docker** — elimina polkit/D-Bus de sistema e
   evita que um agente dispare prompts de admin.
4. **Updates assinados e runner de instalação** — `dnf upgrade`/`apt upgrade` já resolve.
5. **USB, serial, áudio, X11, virtiofs, snapshots, export/import, clone** — nichos independentes.
6. **Flatpak/AppImage, telemetria, site** — manutenção sem retorno de produto no curto prazo.
7. **Agêntico:** MCP interativo/TTY, HTTP/mTLS, clientes extras de agente, port-forward/console via
   MCP (só com escopo admin) e qualquer auto-aprovação de ação destrutiva.

### 4.3 Itens que parecem pequenos mas custam caro escondido

| Item | Por que parece pequeno | Custo real escondido |
|---|---|---|
| Helper/polkit | "um D-Bus com 15 métodos" | Subject do polkit fora da sessão gráfica, `callerPid` validado em `/proc`, rate limit, auditoria, SELinux, allowlist por distro, logs root com `auth_admin` |
| Updates assinados | "baixar JSON e comparar versão" | Minisign/Ed25519, chave embutida vs `/etc/podstack/update.pub`, runner `setsid`, unidade transiente, spawn, lock global, `state.json`, retry/backoff |
| Tray SNI | "um ícone" | GPUI não tem tray; D-Bus SNI + DBusMenu reexportado a cada mudança, fechar-para-tray só quando há host, `--hidden`, instância única |
| Terminal embutido | "um widget de terminal" | Emulador VT completo (core, seleção, clipboard, resize, cores, bracketed paste, mouse) + sessão sobre socket/hijack + abas + fallback externo |
| i18n | "traduzir strings" | 1044 entradas, reextração de todas as strings, catálogo sincronizado, pluralização, fontes pt-BR/en-US |
| Acessibilidade | "colocar `Accessible.name`" | Depende da árvore de acessibilidade do toolkit; foco, ordem de tab, contraste AA, leitor de tela (AT-SPI) e zoom 100–200% |
| Docker vs Podman | "é tudo API Docker" | Podman ≠ Docker em detalhes (labels de Compose, `inspect` de rede, image store, podman socket vs docker socket, provider Compose, rootless sem IP roteável) |
| Port forwarding de VM | "três flags no QEMU" | Reescrever cmdline, parar/relançar, unicidade de porta/protocolo, bind loopback/LAN, SSH preservada, rollback em erro |
| Virtiofs | "compartilhar um diretório" | Processo `virtiofsd` em scope próprio com cgroup, permissões do usuário, SELinux, mount namespace herdado do daemon, fallback 9p, limpeza de órfãos |
| Console serial | "ler um arquivo" | Tail limitado, follow com revalidação de symlink a cada 300 ms, UTF-8 lossy, tratado como dado não confiável |
| Snapshots | "qcow2 tem snapshots" | Parar/retomar a VM sob lock, restaurar substitui o disco, remover é destrutivo, confirmação, nomes validados, export/clone não preservam |
| Compose | "rodar `docker compose up`" | Provider pode ser binário/plugin, `DOCKER_HOST` próprio, estado por labels, logs agregados por serviço, timeout de 10 min, locks |
| Onboarding | "sete telas" | Bloqueio do app até obrigatórios, jobs que continuam com a janela fechada, retomada por subscription, erros inline, "continuar mesmo assim" |
| Packaging RPM/DEB | "gerar um .rpm" | Spec/deb, scriptlets que param todos os usuários e religam, units systemd, hardening sem `ProtectHome`, polkit, desktop, AppStream, ícones, SBOM, instalação limpa em container |
| Cobertura de testes | "boa prática" | Mocks de Libpod/QMP/HTTP, contract de ~130 métodos, CLI com exit codes, testes de máquinas/setup/streams/pools e QML; o gate de 80% exige reescrever tudo |
| Servidor MCP | "um wrapper que chama a CLI" | Schema/validação de cada tool, paridade CLI↔tool, sessões concorrentes, timeout/cancelamento, `tools/list` com capabilities reais, erros estáveis para o agente |
| Política + confirmação + auditoria | "um arquivo de config e um log" | Modelo de capabilities por tool, perfis e elevação, token/confirmação fora de banda em não interativo, redaction de params/resultados, retenção e integridade do log, correlação por sessão |
| Skill instalável | "um SKILL.md" | Caminhos e formatos de config MCP por cliente, versão/drift vs binário, backup, update/uninstall, `doctor`; instruções que não podem virar vetor de injeção |

### 4.4 Riscos de plataforma (GPUI) e de entrega a validar

- **Maturidade/API**: GPUI é o framework do editor Zed, com API instável; não há equivalentes a
  QTermWidget, Qt Settings ou paleta nativa (exigem crates/DBus/portal: ksni/zbus/ashpd).
- **Acessibilidade no Linux**: a árvore de acessibilidade do GPUI é recente; AT-SPI/leitor de tela
  pode não ser paridade no v1 (ver §6.2).
- **Terminal**: `alacritty_terminal` dá parser/modelo VT, mas renderização, seleção, IME e
  clipboard no GPUI são trabalho próprio.
- **Distribuição**: binário Rust estático simplifica DEB/Flatpak, mas units, polkit e scriptlets
  continuam iguais; o risco maior segue sendo o **conjunto de widgets e o terminal**.

### 4.5 Riscos específicos da camada agêntica

| Risco | Cenário | Mitigação obrigatória |
|---|---|---|
| Prompt injection | Logs, labels, env, arquivos, console ou nomes de containers trazem texto que induz o agente a chamar tool destrutiva | Marcar saída como dado não confiável, exigir confirmação/escopo para destrutivas, nunca incluir instruções em descrições de tool, não auto-aprovar |
| Ações destrutivas | Agente chama `rm`, `prune`, `delete`, `restore`, `reset`, `kube disable`, remoção de volume | `--dry-run`/preview obrigatório, confirmação fora de banda (token/TTY), escopo `destructive` separado, `--yes` nunca implícito |
| Segredos | `inspect`/env mostram tokens, `config` retorna proxy com credenciais, arquivos/console expõem chaves; agente resume em texto | Redaction por padrão em toda resposta de tool, mascarar segredos, não registrar valores no audit, path confinement em upload/download |
| Exec/terminal | Comando arbitrário no container/guest = shell; TTY interativo escapa de timeout e auditoria | Escopo `exec` explícito, one-shot com argv (sem shell implícito), timeout, output cap, audit de comando; TTY interativo só para humano |
| Port-forward / console | Túnel expõe serviço do guest; console serial traz dados sensíveis | Bind só loopback, TTL/stop explícito, escopo `admin`, aviso e registro no audit |
| Auditoria | Log adulterado ou vazado; agente apaga rastros | Append-only `0600`, retenção/rotação, redaction, hash-chain opcional, export `0600`; agente sem tool para apagar audit |
| Skill / supply chain | Config MCP apontando para binário errado; skill desatualizada ou instruções maliciosas | Skill gerada localmente e versionada com o binário, sem download remoto, checksum, `doctor`, uninstall; não guardar segredos na skill |
| Escala/abuso | Loop de agente cria containers/VMs ou enche disco; sessões concorrentes | Rate limit, orçamento por sessão, max output, timeouts, cancelamento, sem retries automáticos em mutações |
| Privilégio | Se helper root voltar, MCP destrutivo pode disparar polkit/pacotes | Manter helper fora do v1; se entrar, tools privilegiadas exigem escopo próprio + aprovação humana explícita |

---

## 5. Dependências externas e requisitos de ambiente

### 5.1 O que o novo app assume (por área)

| Dependência | Necessária para | Obrigatória? | Observação |
|---|---|---|---|
| `podman.socket` rootless (systemd de usuário) | Todo o engine | **Sim** | Ativar sem privilégio; modo rootful opt-in usa `/run/podman/podman.sock` |
| Socket Docker (opcional) | Compose? Coexistência | Não | Compose fala com socket do **Podman** via `DOCKER_HOST`; Docker puro fora do escopo |
| Compose provider (`docker-compose`/plugin ou `podman compose`) | Compose | Opcional | ~70 MB; detectado, com aviso se ausente |
| `qemu-system-x86_64`/`aarch64`, `qemu-img` | VMs | Para VMs | Setup só diagnostica e instrui (pacote recomendado) |
| OVMF/AAVMF (firmware UEFI) | VMs | Para VMs | Sem ele, create falha com mensagem de remediação |
| `/dev/kvm` | VMs | Opcional | Sem KVM, TCG (muito mais lento) com aviso |
| OpenSSH (`ssh`, `scp`, `ssh-keygen`) | SSH de VMs, arquivos, stats, k8s | Para VMs | Nunca shell local; `BatchMode`, `IdentitiesOnly`, `accept-new` |
| `virtiofsd` (ou 9p) | Mounts de host | Só se mantiver virtiofs | Cortado/adiado no B |
| Imagens cloud pinadas (URLs HTTPS + checksum) | Provisionar VMs | Para VMs | Cache `0700`/`0600`, download com `.part` e lock |
| `systemd-run --user --scope`/systemd | VMs fora do cgroup, socket activation | Sim | Fallback `QProcess` sem scope se não houver systemd de usuário |
| systemd-resolved + helper | `*.podstack.local` | Só no bloco cortado | Não no B |
| Caddy | HTTPS on-demand | Só no bloco cortado | Não no B |
| k3s + `kubectl` | Kubernetes | Só no bloco cortado | Não no B |
| `org.freedesktop.Notifications` | Notificações | Recomendado | Fallback para toast na janela |
| StatusNotifier/DBusMenu | Tray | Opcional | Tray mínimo no B |
| `xdg-terminal-exec`/emulador do host | Abrir terminal externo | Opcional | Necessário se o terminal embutido for adiado |
| XDG portal (`ashpd`) | Diálogo de arquivos | Recomendado | Portais de Open/Save File |
| SQLite | Histórico, índice, settings | Sim | Pode ser crate `rusqlite` |
| Helper root + D-Bus system + polkit | Só funções privilegiadas | **Não no B** | Se mantiver: allowlist, `callerPid`, rate limit, auditoria |
| firewalld/ufw | Exposição LAN/portas | Somente se LAN | Pode virar instrução na doc |
| `libarchive`/`zstd` | Export/import, tar | Só se mantiver | Crates `tar`/`zstd`/`flate2` |
| Cliente MCP do agente (stdio) | Camada agêntica | **Sim, no B** | Sem porta/rede; o cliente inicia `podstack mcp serve` |
| Config do cliente de agente (ex.: `~/.claude/`, config MCP) | `skill install/update/uninstall` | Para skill | Escrita confinada, backup e remoção limpa |
| Arquivo de política (`mcp-policy.json`) | Perfis, escopos, allow/deny | **Sim, no B** | Default read-only; `0600`, validado no start |
| Store de auditoria (`~/.local/state/podstack/audit`) | Auditoria do MCP | **Sim, no B** | JSONL append-only `0600`, retenção configurável, redaction |

### 5.2 Decisões de ambiente que precisam ser tomadas pelo usuário

Estão consolidadas em §6: **escopo do porte** (app inteiro vs só GUI mantendo `podstackd` C++; Podman
vs Docker real), **capacidades** (Kubernetes/domínios, terminal embutido, helper/polkit,
auto-update), **camada agêntica** (perfil padrão, tools de alto risco, skill/transporte) e
**entrega** (migração de dados, RPM/DEB, alvos Linux e licença).

---

## 6. Perguntas abertas para o dono decidir

### 6.1 Escopo do porte (a pergunta que mais muda o esforço)
1. O porte é do **app inteiro** (GUI + daemon + CLI em Rust) ou **só da GUI** (Rust/GPUI falando o
   JSON-RPC do `podstackd` C++ atual)? Manter o daemon corta ~50% do esforço e preserva a CLI.
2. O produto passa a ser **Podman-only** ou precisa de **cliente Docker real** (socket Docker,
   além/dentro do Podman)? "Gerenciar Docker" é marketing/UX ou compatibilidade de API?

### 6.2 Capacidades a confirmar
3. **Kubernetes** e **domínios/HTTPS/CA** saem de vez, viram plugin/CLI separado, ou precisam
   sobreviver de alguma forma no v1? (Recomendação: cortar ambos.)
4. **Terminal embutido**: obrigatório no v1 (aceitando escrever um VT em GPUI) ou v1 abre o
   terminal externo do desktop?
5. **Helper root/polkit**: o novo app pode ser 100% sem privilégio (instalar pacotes, firewall e
   CA ficam por conta do usuário), ou a instalação guiada de Podman/QEMU precisa continuar?
6. **Auto-update assinado**: basta `dnf/apt upgrade` + aviso de versão nova, ou o updater interno
   (helper, runner, minisign) é requisito de produto?

### 6.3 Camada agêntica
7. **Modelo de permissão padrão do MCP**: v1 **read-only por padrão** com elevação explícita para
   escrita/destrutivas (recomendado), ou perfil **total** logo na primeira execução, confiando só
   na confirmação por ação?
8. **Tools de alto risco no v1**: o que fica atrás de escopo explícito — exec one-shot (sem shell,
   com timeout), exec/TTY interativo, console serial, port-forward, upload/download? Recomendação:
   exec one-shot e arquivos com escopo `exec`/`write`; adiar TTY, console e port-forward.
9. **Skill e transporte**: quais clientes no v1 (Claude Code, Codex, Cursor…) e basta **stdio
   local** (recomendado) ou há requisito de HTTP local com token/mTLS para vários agentes?

### 6.4 Migração e entrega
10. **Dados e distribuição do v1**: o novo app lê machines (`meta.json`, `machines/`),
    `config.json` e SQLite atuais, ou começa limpo com migração manual? E RPM+DEB (Fedora 43/44,
    Ubuntu 24.04–26.04) ou um formato só (ex.: RPM primeiro)?
