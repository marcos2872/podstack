# Inventário de Engine — PodStack (para porte Rust + GPUI)

> Base: commit `7cafae4` (0.1.8, 2026-12-05). Escopo: **apenas Engine** (containers, imagens, volumes, redes, pods, Compose, builds, stats, logs, exec/terminal, inspect, prune, registries e adjacências). Levantado a partir de `docs/engineering/{ui-map,api-rpc,cli-parity,architecture,data-model}.md`, `CHANGELOG.md`, e leitura direta de `src/gui/{qml,controllers,models,app}`, `src/daemon`, `src/podman` e `src/cli`. Onde código e documentação divergem, o código prevalece e a divergência está na §5.
> Convenção de complexidade de porte (Rust+GPUI): **Baixo** (reimplementação direta de UI/validação), **Médio** (exige protocolo/streaming/estado compartilhado), **Alto** (processos externos, hijack/TTY, fan-out de streams, integração com helper/polkit ou semântica de engine difícil de reproduzir).

---

## 1. Visão geral

### 1.1 Telas/páginas de Engine

| Página / superfície | Arquivo principal | O que cobre |
|---|---|---|
| **Containers** | `src/gui/qml/pages/containers/ContainersPage.qml` (1334 linhas) + `ContainerGroups.js` | lista agrupada por projeto Compose, abas de status, busca, filtro de projeto, multi-seleção, diálogo "Novo container", confirmações de lote, módulo de ações do inspetor |
| **Detalhe do container (overlay)** | `src/gui/qml/pages/containers/detail/ContainerDetail.qml` (578) + 14 componentes + `src/gui/windows/ContainerDetailDialog.cpp` | 10 abas: Visão geral, Logs, Stats, Informações, Ambiente, Redes, Volumes, Arquivos, Terminal, Inspect |
| **Inspector lateral** | `src/gui/qml/ds/patterns/AppInspector.qml` | card Info + Ações: start/stop/restart, Expandir, Logs/Stats, Expor LAN, Pausar/Despausar, Matar, Abrir porta, Renomear, Duplicar, Remover |
| **Imagens** | `src/gui/qml/pages/images/ImagesPage.qml` (501) | listar, pull com plataforma, importar tar, tag/untag, prune com prévia, remover (single/lote) |
| **Volumes** | `src/gui/qml/pages/volumes/VolumesPage.qml` (444) | listar, criar, clonar, importar do host, prune com prévia, remover (single/lote) |
| **Redes** | `src/gui/qml/pages/networks/NetworksPage.qml` (329) | listar, criar, conectar/desconectar, remover (single/lote) |
| **Pods** | `src/gui/qml/pages/pods/PodsPage.qml` (226) | listar, criar, start/stop/restart, remover (single/lote) |
| **Compose** | `src/gui/qml/pages/compose/ComposePage.qml` (449) | projetos por label, subir por diretório, up/down/restart/stop/start, lote, logs assináveis, abrir YAML/diretório |
| **Builds** | `src/gui/qml/pages/builds/BuildsPage.qml` (328) | novo build (contexto, Dockerfile, tag, args, plataformas), log ao vivo, histórico, cancelar, remover (single/lote) |
| **Activity Monitor** | `src/gui/qml/features/activity/ActivityMonitorWindow.qml` (378) | stats do host e por container (2 s), sparklines, tabela (superfície de stats de engine) |
| **Dock de terminal** | `MainWindow.cpp` + `src/gui/windows/terminal/TerminalView.cpp` | abas QTermWidget por sessão `podman exec -it` |
| **Bandeja** | `src/gui/app/tray/Tray.cpp` | submenu Containers agrupado por projeto (start/stop/restart/logs/abrir) |
| **Status bar / sidebar** | `src/gui/Main.qml` | contadores containers/imagens/volumes/machines, modo rootless/rootful, estado da conexão, ação "Ativar engine"/"Reiniciar daemon" |

### 1.2 Arquivos principais e tamanhos

| Camada | Arquivos | Linhas (aprox.) |
|---|---|---|
| QML das páginas de engine (23 arquivos) | `pages/{containers,images,volumes,networks,pods,compose,builds}/**` | ~5.340 |
| Controllers de engine | `ContainerController`, `ContainerDetailController`, `ImageController`, `VolumeController`, `NetworkController`, `PodController`, `ComposeController`, `BuildController`, `CatalogController`, `ControllerBase` (+ `Backend.cpp`) | ~2.000 (+ Backend) |
| Handlers RPC | `src/daemon/rpc/handlers/{containers,images,volumes,networks,pods,compose,builds}.cpp` | ~2.200 |
| Cliente Libpod | `src/podman/PodmanClient.cpp`, `client/*.cpp`, `transport/UnixHttpClient.cpp` | ~3.600 |
| Auxiliares de daemon | `compose/ComposeManager.cpp` (408), `builds/BuildStore.cpp` (532), `builds/ManifestBuilder.cpp` (311), `stats/StatsCollector.cpp` (335), `docker/DockerInventory.cpp` (164) | ~1.750 |
| CLI | `src/cli/commands/{containers,images,volumes,networks,pods,compose,builds,system}.cpp` | ~2.100 |
| Norm./util | `src/core/system/DiskUsage.cpp` (`normalizeDiskUsage`), `src/daemon/rpc/Internal.cpp` (validações, proxy env, CA mount) | — |
| Terminal | `src/gui/app/terminal/ExternalTerminal.cpp`, `src/gui/windows/terminal/TerminalView.cpp`, `src/gui/windows/TerminalWindow.cpp` | ~450 |

### 1.3 Quantidades de contrato

- **~82 métodos RPC** ligados a engine em `Daemon.cpp`: containers **28**, images **14** (inclui alias `get`/`inspect` e `unsubscribe`), volumes **8**, networks **5**, pods **6**, compose **8**, builds **6**, events **2**, system **5** (`df`, `engineStart`, `emulation`, `stats.subscribe/unsubscribe`).
- **Canais de stream** consumidos pelo engine: `events`, `containers.logs`, `containers.stats`, `images.pull`, `images.push`, `compose.logs`, `builds`, `system.stats`.
- **Comandos CLI de engine** em `src/cli/main.cpp`: `ps`, `pause`, `unpause`, `kill`, `checkpoint`, `restore`, `inspect`, `exec`, `images`, `volumes`, `networks`, `pods`, `compose`, `build`, `builds`, `system df|disk|emulation`, `top`.
- **Settings relevantes** (`src/core/config/Settings.cpp`): `engine.mode|socketPath|autoStart|restartOnConfigChange`; `docker.exposePortsToLan|enableContainerdImageStore|daemonJsonPath|defaultNetwork` (**sem consumidor no código**); `network.proxy|proxyExclude|bridge|httpPort`; `terminal.*`; `logs.*`; `advanced.buildLogRetentionDays|jobRetentionDays`.

### 1.4 Como o app fala com o engine

```mermaid
flowchart LR
  GUI[QML + Controllers] -->|JSON-RPC 2.0 NDJSON| SOCK[$XDG_RUNTIME_DIR/podstack/control.sock]
  CLI[podstack CLI] -->|JSON-RPC 2.0 NDJSON| SOCK
  SOCK --> D[podstackd handlers + ComposeManager + StatsCollector + BuildStore]
  D -->|HTTP/1.1 sobre Unix socket, libcurl| PS[Podman socket]
  PS --> LIB[/libpod REST/]
  D -->|QProcess| CP[docker-compose / podman-compose / podman compose / docker compose]
  D -->|QProcess| PB[podman build --manifest]
  D -->|QProcess| PCONF[cp -a --reflink=auto]
  GUI -->|QProcess + QTermWidget| PT[podman exec -it ID /bin/sh]
```

- **Transporte do engine**: `PodmanClient` fala **Libpod REST** direto sobre o socket do Podman via `UnixHttpClient` (libcurl, sem TCP). Versão da API descoberta em `GET /_ping` (`libpod-api-version`/`api-version`) e prefixada em `path()` (`/v{N}/libpod/...`). Modo rootless (socket do usuário) ou rootful (socket do sistema, via `engine.mode`/`engine.socketPath`).
- **Execução de comandos no daemon**: nada de shell na GUI; o daemon usa `QProcess` com argv direto para Compose, `podman` CLI (build multi-plataforma e `manifest rm`), `cp --reflink=auto` (clone/import de volume) e SSH/SCP (machines). O stdin/env não passam por shell.
- **Eventos e streams**: `GET /events?stream=true` (NDJSON) repassado cru como notificação `event`; logs via `GET /containers/{id}/logs?follow&stdout&stderr&tail&timestamps=true` com demux do framing (8 bytes/stdout-stderr) e linha a linha (`containers.logs.delta`); stats via **polling** de `GET /containers/stats?stream=false&containers={id}` (não é stream do Libpod); stats de sistema via leitura direta de `/proc/{stat,meminfo,net/dev,diskstats}` + `/containers/stats?stream=false&all=true`; pull/push/build usam `POST` com corpo respondido em stream JSON-lines; exec one-shot usa `POST /containers/{id}/exec` + hijack `POST /exec/{id}/start` (`Upgrade: tcp`).
- **Docker**: **não existe camada de compatibilidade Docker API** nem proxy de socket. O único código Docker é `daemon/docker/DockerInventory.cpp` (leitura read-only de `/system/df` e `/networks` no `docker.sock`, usado só por `setup.dockerImpact`). `docker.*` existe no schema de settings mas nenhum consumidor os lê. O Compose aponta `DOCKER_HOST=unix://<podman socket>` para o provider externo.
- **Threads/limites** (arquitetura): `rpcPool` para handlers e `backgroundPool` (≥32 threads, teto 512) para streams/jobs; 32 conexões, 64 subscriptions/conexão, mensagem ≤8 MiB, timeout RPC padrão 30 s.

---

## 2. Inventário detalhado por categoria

> Legenda "Onde": **Tela** = QML; **Ctrl** = controller GUI; **RPC** = método JSON-RPC; **CLI** = comando `podstack`. "Tipo": *UI-only* (dado já vem de um list/inspect) ou *Backend* (exige RPC/Libpod/processo).

### 2.1 Containers

| Funcionalidade | O que faz | Onde | Tipo | Complex. | Riscos / dependências / UX |
|---|---|---|---|---|---|
| Listar containers | Lista todos (`all=true`), agrupados por projeto Compose, com nome, status, imagem, portas, ID curto, idade, health, badge de projeto | Tela `ContainersPage.qml` + `ContainerGroups.js`; RPC `containers.list`; CLI `ps --all/--running/--stopped/--format/--quiet` | Backend | Baixo | Lista é única e não paginada (GUI ignora `limit/offset/filter` do RPC e filtra no cliente); `state=stopped` inclui `paused/created/dead`. UX: cabeçalhos recolhíveis, foco permanece no item selecionado |
| Abas Todos / Em execução / Parados | Filtra localmente por `state` | Tela (filtro local); RPC aceita `state`; CLI flags | UI-only | Baixo | Contagem por aba recomputada em JS a cada rebuild |
| Busca textual (`Ctrl+F`) | Casa com nome, imagem, ID, projeto, serviço, portas, status | Tela `ContainerGroups.filtered` | UI-only | Baixo | 100% client-side; sem debounce explícito (recalcula a cada mudança) |
| Filtro por projeto Compose | Select "Todos os projetos" + projetos do Compose + "Sem projeto (n)" | Tela | UI-only | Baixo | Opções derivadas também de `backend.compose.items` (pode divergir se o projeto some) |
| Multi-seleção e teclado | `Ctrl+click`/`Shift+click`, barra de lote, setas, Enter, Esc, setas esquerda/direita recolhem/expandem grupo | Tela (JS próprio, não `SelectionState`) | UI-only | Médio | Reimplementação manual de seleção; `Select All`? barra mostra "N selecionados"; acessibilidade parcial |
| Diálogo "Novo container" | Formulário com imagem, nome, comando (sem shell), portas `[ip:]host:container[/udp]`, env `K=V`, volumes `src:dst[:ro]`, labels, workdir, usuário, rede existente, restart policy (`no/always/unless-stopped/on-failure`), CPUs (decimal), memória (MB), flags remove/init/privileged/read-only e "Expor portas na LAN" | Tela modal; Ctrl `ContainerController::createContainer` (parse/validação local); RPC `containers.create`; daemon `rpc/Internal.cpp` validações; CLI **não tem** `create` | Backend | Alto | Validação duplicada GUI/daemon (nome regex até 255, portas 1–65535 sem repetir `hostPort/proto`, mounts absolutos existentes sem `..`, CPUs ≤1024, memória ≤1 TiB, imagem precisa existir local `PODSTACK_IMAGE_NOT_FOUND`); LAN exige helper/`OpenPorts` (polkit) e desfaz o container em falha; `applyProxyEnvironment` + `applyCaTrustMount` injetam env/mounts implicitamente. UX: diálogo não fecha em erro e seleciona o criado |
| Baixar imagem ausente no fluxo de criação | Ao receber `PODSTACK_IMAGE_NOT_FOUND`, mostra botão "Baixar imagem", progresso e repete `containers.create` ao terminar | Tela + Ctrl `ImageController::pullCompleted`; RPC `images.pull` | Backend | Médio | Depende de um pull ativo global (um por vez); correlação por `reference` |
| Start / Stop / Restart | Ciclo de vida individual no inspector, no detalhe e nos menus da bandeja | RPC `containers.start|stop|restart` (stop/restart `timeoutSeconds` default 10); CLI **ausente** | Backend | Baixo | Ação em voo marca `runningTargets[id]`; desabilita botões por item; `Ctrl+Enter` alterna start/stop |
| Pause / Unpause | Pausa/retoma | RPC + Ctrl lifecycle + CLI `pause/unpause` | Backend | Baixo | Botão contextual ("Pausar"/"Despausar") |
| Kill | Envia sinal | RPC `containers.kill` (`signal?`); GUI chama sem sinal; CLI `kill --signal` | Backend | Baixo | UI não permite escolher sinal (usa default do engine) |
| Renomear | Troca o nome do container | RPC `containers.rename`; diálogo no inspector; CLI **ausente** | Backend | Baixo | Validação de nome no daemon; erro inline no diálogo |
| Duplicar | Lê `containers.inspect` e recria com imagem, comando, workdir, user, env, portas, mounts, labels (nome default `<id12>-copy`), aplica proxy env/CA e inicia | RPC `containers.duplicate`; botão no inspector; CLI **ausente** | Backend | Médio | **Não copia** restart policy, limites de CPU/memória, `privileged`, `readOnly`, `init`; conflito de nome retorna sugestão em remediaton |
| Remover container | Remove com `force?`/`volumes?`, confirmação nativa; antes do remove guarda portas wildcard e chama `ClosePorts` no helper (best-effort) | RPC `containers.remove`; inspector/detalhe/lote; CLI **ausente** | Backend | Médio | Fechamento de firewall só se todas as portas eram `0.0.0.0`; erro de helper ignorado; diálogo confirma impacto |
| Iniciar todos / Parar todos | Itera `containers` e chama start/stop por ID | Ctrl `batchAll`/`batchIds` (`runJob` síncrono, N RPCs; remove usa `force=true`) | Backend | Médio | Sem operação em lote no daemon (N+1 chamadas); "Parar todos" confirma com contagem; barra de ações em lote |
| Ações por projeto Compose | Iniciar/parar/reiniciar/remover todos os containers do grupo | Tela + `batchIds` sobre IDs do grupo; remover confirma e não apaga volumes/imagens | Backend | Médio | Reusa o lote por N RPCs; grupo "Sem projeto" também tem ação |
| Expor / Fechar LAN | Alterna `OpenPorts`/`ClosePorts` no firewall para containers publicados em `0.0.0.0` | RPC `containers.exposeLan` + helper; toggle no inspector; checkbox no diálogo de criação | Backend | Médio | Exige `podstack-helper` (polkit); só `tcp/udp` e até 32 portas; binds em `127.0.0.1`/IP fixo retornam `PODSTACK_UNSUPPORTED` e exigem recriar; aviso inline. Dependência forte de firewalld/ufw |
| Abrir porta no navegador | Extrai a 1ª porta do texto (`/(\d+)->/`) e abre `http://localhost:<porta>` | Tela `AppInspector.qml` (`Qt.openUrlExternally`) | UI-only | Baixo | Heurística sobre string de portas (falha com mapeamentos compostos/IP específico); ignora `*.localhost`/HTTPS |
| Inspector lateral (Info + Ações) | Mostra ID, portas, estado, saúde, projeto, criado; ações Pausar/Despausar/Matar/Abrir porta/Renomear/Duplicar/Remover/Expandir | Tela `AppInspector.qml` sobre `containers` do list (sem RPC extra) | UI-only | Médio | Sem campo "copiar ID"/"revelar no gerenciador" (a doc cita; ver §5); ação em voo bloqueia o card; Largura 480/320 com breakpoint 460 |
| Overlay de detalhe (abrir/fechar) | `ContainerDetailDialog` (QWidget filho da MainWindow, scrim, Esc/x) hospeda `ContainerDetail.qml` em `QQuickWidget`; ao abrir: `containers.inspect`, stream de stats e de logs; ao fechar: cancela streams e limpa logs | `ContainerDetailDialog.cpp` + Ctrl `ContainerDetailController` + abas QML | Backend | Alto | Sobreposição widgets/QML com event filter de resize; 2 streams de stats/logs por overlay; guarda contra resposta atrasada de outro container |
| Aba Visão geral / Stats | Cards CPU (%), RAM (usado/%/limite), rede ↓/↑, disco R/W + sparklines de 60 amostras (~1 s) | Tela `OverviewTab/StatsTab/ContainerMetricsGrid/DetailMetricCard` sobre `containerDetail.stats` + históricos do Ctrl | UI-only | Médio | Stats vêm formatados como strings do daemon (`cpu_percent`, `mem_percent`, `mem_io`…); sem botão pausar/retomar (doc cita pausar); erro do stream aparece no painel |
| Aba Informações | Estado/PID/exit/health/criado/iniciado/finalizado/restart/OOMKilled/imagem/digest/entrypoint/cmd/workdir/user/portas/labels | Tela sobre `detail` (inspect bruto) | UI-only | Baixo | Parse do JSON Libpod feito no QML (`Config`, `State`, `HostConfig`) |
| Aba Ambiente | Lista `Config.Env`; mascara chaves com `token|password|secret|authorization|key`; "Mostrar valores"; copiar respeita máscara | Tela `EnvironmentTab.qml` | UI-only | Baixo | Máscara por substring do nome (falso positivo/negativo possível); não persistida/lida do keyring |
| Aba Redes | `NetworkSettings.Networks` (IP, gateway, MAC, aliases, ID) + portas publicadas | Tela `NetworksTab.qml` | UI-only | Baixo | Dados vêm do inspect; sem ação de conectar/desconectar aqui |
| Aba Volumes | `Mounts` (tipo, nome, source, destination, driver, RW, propagação) | Tela `VolumesTab.qml` | UI-only | Baixo | Somente leitura |
| Aba Arquivos | Navega em diretórios, baixa arquivo para `~/Downloads/<nome>` e envia arquivo local por caminho digitado | Tela `FilesTab/AppFileList`; RPC `containers.files.list|download|upload`; `PodmanClient` fala `/containers/{id}/archive` (tar em memória) | Backend | Médio | Lê/escreve o tar inteiro em memória (upload aloca `tamanho+64 KiB`; download/lista baixam todo o diretório); **sem** criar pasta, renomear, apagar ou copiar caminho (doc §5.5 cita, não existe); upload sem seletor de arquivo nativo (campo `AppPathField`); sem barra de progresso |
| Aba Inspect | JSON completo e indentado do `containers.inspect` + Copiar | Tela `InspectTab.qml`; Ctrl `copyInspect` | Backend | Baixo | Reusa o mesmo inspect do detalhe; doc chama de "diferencial" |
| Top / Changes / Export / Commit | Processos (`/top`), diff de FS (`/changes`), export tar (`/export`), commit em imagem (`/commit`) | RPC `containers.top|changes|export|commit`; **sem GUI**; CLI só tem `inspect` (top/changes/export/commit ausentes) | Backend | Médio | `export` é síncrono até 600 s e escreve tar; `commit` não tem validação de repo além de não vazio |
| Checkpoint / Restore (CRIU) | Checkpoint e restauração de container | RPC `containers.checkpoint|restore`; CLI `checkpoint/restore`; sem GUI | Backend | Médio | Depende de CRIU no host (rootless é frágil); fluxo não aparece em nenhuma tela |
| Exec one-shot | Executa `cmd[]` e devolve `exitCode` + `stdout` (TTY=true, hijack) | RPC `containers.exec`; CLI `exec -- cmd...`; GUI não usa | Backend | Médio | Sem stdin, sem resize, `stderr` misturado no `stdout` e com códigos de TTY; CLI propaga exit code |
| Notificações de falha/OOM/unhealthy | Eventos de container viram notificação do desktop com cooldown por container/ação | Backend `eventReceived` → `Notifications` (org.freedesktop.Notifications) | Backend | Médio | Depende de D-Bus/notificações; clique ativa o container |

### 2.2 Imagens

| Funcionalidade | O que faz | Onde | Tipo | Complex. | Riscos / observações |
|---|---|---|---|---|---|
| Listar imagens | `repo:tag`, ID, digest, tamanho, containers que usam, dangling | RPC `images.list` (GUI chama sem `all`; CLI `images ls`) | Backend | Baixo | `total` = tamanho da página (sem paginação real); `all=false` do Libpod omite imagens intermediárias; 1 tag por item (`repoTags[0]`) |
| Pull com plataforma | Baixa referência (`linux/amd64`, `linux/arm64`, etc. ou automático), barra de progresso, cancelar | RPC `images.pull` (stream `images.pull.delta/done/error`); Ctrl `ImageController` (um pull por vez); Tela `ImagesPage`; CLI `images pull --platform` | Backend | Médio | Progresso é o JSON cru do Libpod (status/progress); cancelamento = `unsubscribe` (aborta o curl); bloqueia novo pull enquanto ativo |
| Push para registry | Envia imagem a um destino | RPC `images.push` (stream); CLI `images push <id> --destination`; **sem GUI** | Backend | Médio | Sem UI de credenciais; depende de auth pré-existente do Podman |
| Tag / Untag | Aplica/remove `repo:tag` numa imagem selecionada | RPC `images.tag|untag`; diálogo "Tag da imagem" (id + repo:tag, divide no último `:`); CLI `images tag|untag` | Backend | Baixo | Parsing de `repo:tag` no controller (colon após slash); sem validação de referência na UI |
| Remover imagem | Remove uma ou em lote (com confirmação; `force=false`) | RPC `images.remove`; GUI confirma em lote; CLI `images rm --force` | Backend | Baixo | Lote = loop de N RPCs; erro parcial vira resumo "x de y falharam" |
| Prune de imagens | Remove imagens sem uso (GUI só dangling, `all=false`); CLI aceita `--all` | RPC `images.prune`; Tela + Ctrl; prévia via `system.df` | Backend | Baixo | UI não oferece "todas"; botão "Limpar" só habilita com prévia carregada |
| Importar imagem (tar) | Carrega `.tar/.tar.gz/.tar.zst` | RPC `images.load` (síncrono); diálogo com `AppPathField`; CLI `images load` | Backend | Baixo | Arquivo lido no daemon; erro inline no modal |
| Exportar imagem | Salva imagem em tar | RPC `images.export`; Ctrl tem `exportImage` **sem binding em QML**; CLI `images export` | Backend | Baixo | Funcionalidade só via CLI |
| Histórico de imagem | Camadas (`id/created/createdBy/size/comment`) | RPC `images.history`; CLI `images history`; sem GUI | Backend | Baixo | Sem tela |
| Inspecionar imagem | JSON completo | RPC `images.inspect`; CLI `images inspect`; sem GUI | Backend | Baixo | Inspecionar aponta para o mesmo endpoint de `get` |
| Prévia de prune (Imagens) | Ao abrir o diálogo, chama `system.df` detalhado e lista itens com nome, tamanho, "dangling/sem uso/em uso" e total recuperável | Tela `ImagesPage` + `Backend.refreshDiskUsage`/`prunePreview`; `normalizeDiskUsage` | Backend | Médio | Só seção `images`; não mostra caminhos; total é estimativa (camadas compartilhadas) |

### 2.3 Volumes

| Funcionalidade | O que faz | Onde | Tipo | Complex. | Riscos / observações |
|---|---|---|---|---|---|
| Listar volumes | Nome, driver, tamanho, links, mountpoint (CLI) | RPC `volumes.list` (internamente faz `GET /system/df` adicional para tamanho/links); CLI `volumes ls` | Backend | Baixo | Custo extra de `system.df` a cada refresh; `mountpoint` exposto na resposta |
| Criar volume | Nome + driver | RPC `volumes.create` (aceita options/labels na API); diálogo simples; CLI `volumes create --driver` | Backend | Baixo | GUI não expõe options/labels |
| Remover volume | Remove um ou em lote (com confirmação; `force=false`) | RPC `volumes.remove`; GUI single/lote; CLI `volumes rm --force` | Backend | Baixo | Em lote, um erro não aborta os demais |
| Prune de volumes | Remove volumes sem uso | RPC `volumes.prune` (timeout maior no CLI 600 s); GUI com prévia; CLI | Backend | Baixo | Prévia distingue "em uso · não será removido" / "sem uso · será removido"; aviso de perda de dados |
| Clonar volume | Cria volume destino e copia o conteúdo com `cp -a --reflink=auto <mountpoint>/src/. <mountpoint>/dst/` | RPC `volumes.clone` → `PodmanClient::cloneVolume` (QProcess `cp`, síncrono até 600 s); GUI + CLI | Backend | Médio | Depende de `cp` no host e de acesso direto aos mountpoints (rootless ok; rootful pode falhar por permissão); não usa Libpod; sem progresso/cancelamento; `--reflink=auto` degrada para cópia |
| Importar do host | Copia diretório do host para o volume (cria o volume se não existir; aditivo) | RPC `volumes.importHostPath` (`cp -a --reflink=auto`); diálogo + `PathField`; CLI `volumes import-host` | Backend | Médio | Mesmo risco de acesso a mountpoints/`cp`; sem exclusão do conteúdo existente; síncrono |
| Exportar volume (.tar.zst) | Empacota o mountpoint com libarchive + zstd | RPC `volumes.export`; CLI `volumes export`; **sem GUI** | Backend | Médio | Itera o sistema de arquivos no daemon (pula symlinks; perms normalizadas 0755/0644); sem progresso |
| Importar volume (.tar.zst) | Extrai tar.zst no volume, com `force?` | RPC `volumes.import`; CLI `volumes import --force`; **sem GUI** | Backend | Médio | Rejeita paths absolutos/`..`/symlinks; sem progresso; cria volume se não existir |
| Prévia de prune (Volumes) | Lista volumes com tamanho, em uso/sem uso e total recuperável | Tela `VolumesPage` + `Backend.prunePreview` (`system.df`) | Backend | Baixo | Depende de `ReclaimableSize` do Libpod |

### 2.4 Redes

| Funcionalidade | O que faz | Onde | Tipo | Complex. | Riscos / observações |
|---|---|---|---|---|---|
| Listar redes | Nome, driver, subnet, containers, IPv6, labels | RPC `networks.list`; CLI `networks [ls]` | Backend | Baixo | `PodmanClient::listNetworks` faz um `GET /networks/{name}/json` **adicional por rede** só para contar containers (N+1); não há RPC de inspect de rede |
| Criar rede | Nome, subnet (CIDR), gateway | RPC `networks.create` (API aceita driver/ipv6/labels; GUI não envia); CLI `networks create --subnet --gateway --driver --ipv6` | Backend | Baixo | Validação de CIDR/sobreposição fica no Podman (não há validação no daemon); formulário simples |
| Conectar container | Conecta container (ID ou nome digitado) à rede; API aceita `aliases` | RPC `networks.connect`; diálogo com select de rede + campo texto; CLI `networks connect --alias` | Backend | Baixo | Sem seletor de container (texto livre); aliases não expostos na GUI |
| Desconectar container | Remove vínculo container↔rede | RPC `networks.disconnect`; diálogo; CLI | Backend | Baixo | Mesmo campo texto livre |
| Remover rede | Remove uma ou em lote (com confirmação) | RPC `networks.remove`; GUI single/lote; CLI `networks rm --force` | Backend | Baixo | Containers conectados bloqueiam a remoção (erro do engine) |

### 2.5 Pods

| Funcionalidade | O que faz | Onde | Tipo | Complex. | Riscos / observações |
|---|---|---|---|---|---|
| Listar pods | Nome, status, quantidade de containers, ID, infraId, labels | RPC `pods.list`; CLI `pods [ls]` | Backend | Baixo | — |
| Criar pod | Cria pod com nome (API aceita labels) | RPC `pods.create`; diálogo só com nome; CLI `pods create <nome>` | Backend | Baixo | Sem portas/members/opções no diálogo |
| Start/Stop/Restart pod | Ciclo de vida do pod | RPC `pods.start|stop|restart`; barra de ações (single e lote); CLI | Backend | Baixo | Ação por item usa `runningTargets` |
| Remover pod | Remove pod (e containers) com `force?` | RPC `pods.remove`; confirmação nativa; lote usa force; CLI `pods rm --force` | Backend | Baixo | Diálogo avisa que containers do pod são removidos |
| Ações em lote de pods | Iniciar/parar/reiniciar/remover selecionados | Ctrl `batchPods` (loop N RPCs) | Backend | Baixo | Lote por seleção |

### 2.6 Compose

| Funcionalidade | O que faz | Onde | Tipo | Complex. | Riscos / observações |
|---|---|---|---|---|---|
| Listar projetos | Agrupa containers pelos labels `com.docker.compose.{project,service,project.working_dir,project.config_files}`; status running/stopped/partial; lista serviços | RPC `compose.projects.list` → `ComposeManager::listProjects`; CLI `compose ls` | Backend | Médio | Visão derivada só de containers existentes (projeto totalmente derrubado não aparece); `workingDir` depende do label (sem ele, ações ficam desabilitadas na GUI, que usa `workingDir` como `projectPath`); config file tem fallback `findConfigFile` (`compose.yaml|yml`, `docker-compose.yaml|yml`) |
| Subir por diretório | `compose up -d` no diretório escolhido | RPC `compose.up` (síncrono, timeout 10 min) → `ComposeManager::runCompose`; diálogo com `PathField`; CLI `compose up` | Backend | Alto | Depende de provider externo instalado; processo bloqueia handler do `rpcPool` (1 thread) durante até 10 min; injeta `DOCKER_HOST=unix://<podman socket>` e `COMPOSE_ANSI=never`; erro filtra banners do `podman compose`; sem progresso/stream de saída |
| Derrubar projeto | `compose down` (+ `--volumes` opcional, checkbox com aviso) | RPC `compose.down`; confirmação; CLI `compose down --volumes` | Backend | Alto | Mesmo risco de provider externo/timeout; volumes preservados por padrão |
| Reiniciar / Parar / Iniciar projeto ou serviço | `compose restart|stop|start [serviço]` | RPC `compose.restart|stop|start`; GUI passa `service=""` exceto logs; CLI aceita serviço | Backend | Alto | Sem seletor de serviço para essas ações na GUI |
| Ações em lote (Compose) | Subir/derrubar/reiniciar selecionados | Ctrl `batchCompose` (loop de N RPCs, cada um até 600 s, job local 600 s) | Backend | Médio | Sem transação; lote pode ultrapassar 10 min |
| Logs agregados/por serviço | Assina logs de todos os containers do projeto (ou de um serviço), prefixando `serviço | linha` | RPC `compose.logs.subscribe/unsubscribe` (fan-out de 1 stream de logs por container, tail 200, follow=true) | Backend | Alto | Sem backpressure/`dropped`; thread de stream por container; UI com "Seguir" pausando auto-scroll; `Ctrl+...`? sem filtro de texto/busca no painel |
| Abrir YAML / diretório | Abre `configFile` (ou `workingDir`) e o diretório no app padrão do desktop | Tela `ComposePage` → `Backend.openPath` (`QDesktopServices::openUrl`) | UI-only | Baixo | Depende do caminho do label; abre diretório se não houver configFile |
| Detecção de provider | Env `PODSTACK_COMPOSE_PROVIDER`, depois `docker-compose`, `podman-compose`, `podman compose version`, `docker compose version`, plugin paths `/usr/libexec/docker/cli-plugins/...` | `ComposeManager::resolveProvider` (mutex, resultado cacheado) | Backend | Médio | `podman-compose` standalone é testado (não citado na doc); provider fica cacheado mesmo se instalado/removido depois; erro `PODSTACK_COMPOSE_PROVIDER_MISSING` com remediação por distro |

### 2.7 Builds

| Funcionalidade | O que faz | Onde | Tipo | Complex. | Riscos / observações |
|---|---|---|---|---|---|
| Listar histórico de builds | Imagem, status, duração, origem, plataformas, contexto | RPC `builds.list` (SQLite via `BuildStore`, default 50) ; CLI `builds [ls]` | Backend | Baixo | `total` = tamanho da página; coluna `PLATAFORMAS` só quando há dados; `trigger` gui/cli/compose |
| Novo build (diálogo) | Contexto, Dockerfile (default `Dockerfile`), tag, argumentos `K=V` (vírgula/linha), plataformas (`linux/amd64,linux/arm64`) | Tela `BuildsPage` + Ctrl `BuildController::startBuild`; RPC `builds.start`; CLI `build -f -t --build-arg --platform` | Backend | Médio | Validação de plataformas 1..8 (`os/arch[/variant]`), tag regex, chaves de args (sem espaço/`=`/NUL); `PODSTACK_PODMAN_CLI` sobrescreve binário em testes |
| Build single-plataforma (Libpod) | Empacota contexto em tar e chama `POST /build?t=&dockerfile=&cache=true[&platform][&buildargs]`; captura linhas JSON | `PodmanClient::buildImage` + `buildContextTar`; stream `builds.delta` → `builds.done {status,imageId,error,durationMs,steps}` | Backend | Alto | Contexto inteiro em memória (até **512 MB**, `PODSTACK_CONTEXT_TOO_LARGE`); **ignora `.dockerignore`** (só pula `.git` e symlinks; perms normalizadas 0755/0644); `STEP n/m` parseado por regex e gravado em `build_steps`; log em `state/builds/<buildId>.log` |
| Build multi-plataforma (CLI Podman) | Para 2+ plataformas: `podman manifest rm <tag>` (erro ignorado) + `podman build --platform p1,p2 --manifest <tag> -f <dockerfile> --build-arg ...` | `ManifestBuilder::build` (QProcess, kill no cancel/timeout); mesmo canal `builds.delta/done` | Backend | Alto | Semântica dupla (Libpod vs CLI) e divergência de saída; **sem steps**; exige CLI Podman no PATH (e `binfmt_misc` para arch estrangeira); timeout padrão do `ManifestBuilder`; `builds.done.imageId` fica vazio |
| Log do build em tempo real | Painel de log rolável que segue o fim; mostra `activeBuildId`, badge "em execução" | Ctrl `BuildController` (`logLines` 10k, trim 2000) + Tela `BuildsPage`; RPC `builds.start` stream | UI-only (stream) | Médio | Streams de build sobrevivem à queda do cliente (`cancelOnDisconnect=false`); sem busca/filtro no log; `builds.unsubscribe` = cancelar build |
| Cancelar build | Mata a subscription/processo e marca `cancelled` | RPC `builds.cancel` → `unsubscribe`; botão "Cancelar" quando ativo; CLI `builds`? (sem cancel) | Backend | Médio | Lógica de "cancelar antes do id chegar" no controller; `builds.cancel` exige build em execução |
| Remover build | Cancela (se ativo), apaga arquivo de log e linha no SQLite | RPC `builds.remove`; single/lote na GUI; CLI `builds rm <id>` | Backend | Baixo | Lote = loop; remove log do disco |
| Detalhe do build (`builds.get`) | Retorna registro + `steps` | RPC `builds.get`; **sem GUI** | Backend | Baixo | `build_steps` persistidos só no fluxo Libpod |

### 2.8 Logs / Stats / Streams

| Funcionalidade | O que faz | Onde | Tipo | Complex. | Riscos / observações |
|---|---|---|---|---|---|
| Assinar logs do container | `containers.logs.subscribe {id, tail, follow}` → `containers.logs.delta` por linha; `unsubscribe` encerra | Handler `containers.cpp::subscribeLogs` + `PodmanClient::streamLogs`; streams no Ctrl (inspector) e no `ContainerDetailController` (overlay); CLI **não tem `logs`** | Backend | Alto | Linha vem do Libpod com `timestamps=true` **embutido** e sinalização stdout/stderr descartada no demux (só `{subscriptionId, line}`) — divergente da doc; não há fila/backpressure nem evento `logs.dropped`; stream morre se a conexão cair (`cancelOnDisconnect`); 1 thread por subscription |
| Visualizador de logs (AppLogView) | TextArea único com busca/filtro local, Seguir, Wrap, Timestamp, Copiar, Limpar, pretty JSON (setting `logs.prettyJson`) | Tela `ds/patterns/AppLogView.qml` | UI-only | Médio | Rebuild completo do texto a cada 50 ms (coalescido no Ctrl) com até 10k linhas; `timestamp` é só remoção do 1º token; sem coloração por stream; seleção múltipla preservada ao atualizar |
| Stats do container (stream) | Assinatura `containers.stats.subscribe {id, intervalSeconds}`; daemon faz **polling** de `GET /containers/stats?stream=false&containers=id` a cada N s (default 1, 1..60) e formata para strings (`cpu_percent`, `mem_percent`, `mem_usage`, `net_io`, `block_io`, `pids`) | Handler `containers.cpp::subscribeStats` + `streams.cpp::streamStats` + `formatContainerStats` (Internal.cpp); `containers.stats.error` | Backend | Médio | Não é stream nativo do Libpod (custo de 1 request/s por assinatura); 2 assinaturas simultâneas possíveis (inspector + detalhe/overlay) + Activity Monitor; erro encerra a subscription |
| Cards/sparklines de stats | CPU, RAM, rede RX/TX, disco R/W + histórico 60 amostras | Tela `OverviewTab`, `StatsTab`, `ContainerMetricsGrid`, `DetailMetricCard`; históricos no `ContainerDetailController` | UI-only | Baixo | `net_io`/`block_io` parseados no cliente; sem botão pausar/retomar |
| Stats do sistema / Activity Monitor | Host: CPU/RAM/rede/disco de `/proc` + stats de todos os containers (`/containers/stats?stream=false&all=true`), a cada 2 s (1..10); totais + sparklines + tabela por container | RPC `system.stats.subscribe/unsubscribe` + `StatsCollector`; Tela `ActivityMonitorWindow.qml`; CLI `top [--once --interval S --json --plain]` | Backend | Médio | Coleta por thread de background; primeira amostra zerada; `top --once` espera 2 amostras; tabela só lista containers em execução |
| Eventos globais do engine | `events.subscribe` → `event` (objeto cru do Podman); GUI filtra `Type=container` (`start/stop/die/oom/create/remove/pause/unpause/health_status`), deduplica por `id|action|time`, mostra toast (4 s) e agenda refresh | RPC `events.subscribe` (handler `containers.cpp::subscribeEvents`); `Backend.cpp`; retry com backoff 1→30 s | Backend | Médio | Eventos de imagem/volume/rede/pod não são tratados (nenhum toast/refresh); reconexão automática; 1 subscription de eventos por processo GUI; stream usa 1 thread de background |
| Pull/Push em stream | Eventos JSON-lines do Libpod normalizados como `images.pull.delta/done/error` e `images.push.*` | Handler `images.cpp`; `StreamClient`; Ctrl `ImageController` | Backend | Médio | Payload cru do engine; done/error distintos; cancelamento por unsubscribe |
| Compose logs em stream | Coberto em §2.6 | RPC `compose.logs.*` | Backend | Alto | Fan-out por container |
| Build log em stream | Coberto em §2.7 | RPC `builds.start`/`builds.unsubscribe` | Backend | Alto | — |
| Encerramento de subscriptions | `unsubscribe` por método; cancelamento automático ao cair a conexão (`cancelOnDisconnect`); shutdown do daemon cancela todas | `Daemon.cpp` (`unsubscribe`, `removeSubscription`, shutdown) | Backend | Médio | Exceção: build (continua sem cliente) |

### 2.9 Exec / Terminal

| Funcionalidade | O que faz | Onde | Tipo | Complex. | Riscos / observações |
|---|---|---|---|---|---|
| Terminal embutido em dock | Painel dock (QDockWidget) com abas `QTabWidget`; cada aba é `TerminalView` (QTermWidget + botão "Abrir externo") que roda `podman exec -it <id> /bin/sh` via QProcess | `MainWindow.cpp::openTerminal` + `src/gui/windows/terminal/TerminalView.cpp`; acionado por `ContainerController::openTerminal` (`terminalRequested`) | Backend (processo externo na GUI) | Alto | **Não passa pelo daemon** nem pelo contrato JSON-RPC: usa o binário `podman` do PATH e o socket default do usuário (pode divergir de `engine.socketPath`/modo rootful); shell `/bin/sh` fixo (imagens sem sh falham); resize/copy/paste via QTermWidget; saudação do podman (`Emulate Docker CLI...`) e erro de exec aparecem no próprio terminal |
| Aba Terminal no detalhe | Sessão embutida sobre placeholder do QML (`setGeometry` no QQuickWidget), preservada ao trocar de aba e encerrada ao fechar o overlay | `ContainerDetailDialog.cpp` (`resetTerminalSession`, `applyTerminalArea`), `TerminalTab.qml` | Backend (processo externo) | Alto | Sessão criada ao abrir o detalhe mesmo se o usuário nunca abrir a aba; sincronização de geometria manual QML→C++; sem fallback de shell |
| Nova sessão em janela / Abrir externo | Relança `podman exec -it ...` num emulador externo (xdg-terminal-exec, `$TERMINAL`, config do desktop, fallback alacritty/kitty/foot/…), sem shell | `ExternalTerminal.cpp`; botão na aba Terminal e barra do `TerminalView` | UI/borda | Médio | Descoberta de terminal best-effort; erro só em QMessageBox; `TerminalWindow` legada ainda usada quando não há `terminalRequested` conectado |
| Exec one-shot (RPC) | Ver §2.1; `containers.exec` com hijack + TTY | RPC + CLI | Backend | Médio | Sem sessão persistente |
| Exec interativo via RPC (TTY) | Contrato planejado `containers.exec.create/write/resize/close` + `exec.data/exit` | **Não implementado** (`api-rpc.md` §9; exemplos em §5.4) | — | Alto | Para portar: hoje o terminal depende de QTermWidget + `podman` CLI, não de um protocolo de PTY |
| Terminal de machines (fora do escopo) | Compartilha `TerminalView` para SSH | `MachineDetailDialog`, `MachineInspector` | Backend | Alto | Não é engine; relevante só pelo componente compartilhado |

### 2.10 Prune / Limpeza

| Funcionalidade | O que faz | Onde | Tipo | Complex. | Riscos / observações |
|---|---|---|---|---|---|
| `system.df` normalizado | Agrega por seção (images/containers/volumes/buildCache) contagem, tamanho, recuperável e itens; `totalReclaimableBytes` (imagens + containers + volumes) | RPC `system.df {detailed?}` → `normalizeDiskUsage` (`core/system/DiskUsage.cpp`); CLI `system df [--detailed] [--json]` | Backend | Médio | Estimativa; `buildCache.items` nunca populado; entradas malformadas ignoradas; `containers`/`buildCache` não aparecem na GUI |
| Prévia de prune | `Backend.refreshDiskUsage()` (chamado ao abrir os diálogos e no refresh do catálogo) popula `prunePreview` | Ctrl `Backend.cpp` + Tela `ImagesPage`/`VolumesPage` | Backend | Baixo | Não pré-visualiza prune de containers/redes/build cache |
| Prune de imagens/volumes | Executa `images.prune` / `volumes.prune` e mostra toast; a lista é recarregada | RPC + Ctrl + Tela; CLI | Backend | Baixo | Sem prune de containers, redes ou build cache em RPC/GUI/CLI |
| Reset geral de dados | Doc/CLI cita `podstack reset --yes` | **Documentado, não encontrado** em `src/cli/main.cpp` nem em `Daemon.cpp` | — | — | — |

### 2.11 Registries / Auth

| Funcionalidade | O que faz | Onde | Tipo | Complex. | Riscos / observações |
|---|---|---|---|---|---|
| Login/Logout em registry | Doc de paridade cita `login`/`logout` como opcional P2 | **Não implementado** (sem RPC, sem CLI, sem UI); pull/push herdam o credential store do Podman | — | Médio | Sem gestão de credenciais, mirrors ou insecure registries no PodStack |

### 2.12 Outras funcionalidades de engine (adjacências)

| Funcionalidade | O que faz | Onde | Tipo | Complex. | Riscos / observações |
|---|---|---|---|---|---|
| Proxy HTTP `*.localhost` | Daemon escuta em loopback (`network.httpPort`, default 18080) e roteia `<container>.localhost` para a porta TCP publicada do container por nome; página de índice em `http://localhost:<porta>/`; probe `HEAD /` (300 ms) para escolher a porta HTTP; cache por container/digest; labels `dev.podstack.http-port|https-port|domains` | `src/daemon/domains/HttpProxy.cpp` (991 linhas), instanciado em `daemon/main.cpp`; usa `PodmanClient::listContainers` | Backend | Alto | Depende de containers/portas publicadas; sem RPC de domínios (`domains.*` planejado, não existe); `network.bridge=false` desliga; HTTPS/Caddy/DNS à parte |
| Injeção de proxy/CA em containers | `containers.create`/`duplicate` mesclam `network.proxy`/`proxyExclude` no `env` (sem sobrescrever chaves do usuário) e montam a CA local (`<dataDir>/caddy/.../root.crt`) nos anchors de trust, salvo label `dev.podstack.ca=false` | `src/daemon/rpc/Internal.cpp` (`applyProxyEnvironment`, `applyCaTrustMount`) | Backend | Médio | Efeito colateral invisível na UI; exige `update-ca-trust` na imagem; container existente precisa recriação |
| Estado do engine / `system.engineStart` | `system.hello`/`system.status` (ping, versão, socket, modo); `system.engineStart` ativa `podman.socket` rootless (`systemctl --user start`); banner/status bar e "Ativar engine" | RPC; `DaemonBootstrap::ensureEngineRunning`; CLI `status`; Tela `Main.qml` | Backend | Médio | Em rootful retorna `PODSTACK_UNSUPPORTED` com remediação; `engine.autoStart` liga o socket no start do daemon |
| Emulação de arquitetura (`system.emulation`) | Lista handlers binfmt/FEX habilitados e arquitetura do host | RPC `system.emulation`; CLI `system emulation`; sem GUI | Backend | Baixo | Diagnóstico para builds/pulls multiarch |
| Disco do host (`system.disk`) | Espaço em `/`, `state/` e storage Podman (`~/.local/share/containers`) vs limiar `notifications.diskThresholdPercent` | RPC `system.disk`; CLI `system disk`; sem GUI | Backend | Baixo | Leitura de `/proc`/statvfs no daemon |
| Inventário Docker read-only | Lê `/system/df` e `/networks` do `docker.sock` (candidatos `PODSTACK_DOCKER_SOCKET`, `DOCKER_HOST`, `$XDG_RUNTIME_DIR/docker.sock`, `/var/run/docker.sock`) para estimar impacto da remoção do Docker no setup | `daemon/docker/DockerInventory.cpp`; RPC `setup.dockerImpact` | Backend | Baixo | Único uso de Docker; **não há** shim/compatibilidade Docker API nem comando `docker` no CLI |
| Bandeja (containers) | Menu Containers agrupado por projeto: iniciar/parar/reiniciar/logs (abre modal na aba Logs) e abrir; reconstruído só quando assinatura muda | `Tray.cpp` + `main.cpp`/`MainWindow` (intenções → `containers()->lifecycle`, `compose()`) | Backend | Médio | Menu é reexportado via DBusMenu; desabilita durante `actionActive` |
| CLI de engine | `ps`, `pause|unpause|kill`, `checkpoint|restore`, `inspect`, `exec`; `images` (ls/pull/push/rm/prune/history/tag/untag/inspect/export/load); `volumes`; `networks`; `pods`; `compose`; `build`/`builds`; `system df|disk|emulation`; `top` | `src/cli/commands/*.cpp`, `main.cpp` | Backend | Médio | Saídas humanas + `--json`/`--quiet`/`--format`; ausentes: start/stop/restart/rm/logs/duplicate/rename de containers, `login/logout`, `docker`, `reset`, `domain` |
| Settings de engine | `engine.mode` (rootless/rootful), `engine.socketPath`, `engine.autoStart`, `engine.restartOnConfigChange`; `docker.*` (4 chaves); `network.proxy|proxyExclude|bridge|httpPort`; `terminal.font*/scrollback`; `logs.wrapLines|searchMode|prettyJson|bufferLines` | Schema em `src/core/config/Settings.cpp` + RPC `settings.*` + diálogo schema-driven; CLI `config` | Backend | Baixo | `terminal.*` é lido direto de `Config` no `TerminalView` e `logs.*` no `AppLogView`/`Theme` (via `settingsValues`), não pelo RPC; `docker.*` sem consumidor; mudanças com `restartRequired=true` exigem reiniciar |
| Atalhos e paleta | `Ctrl+N` novo container, `F5` atualizar, `Ctrl+F` busca, `Ctrl+Shift+L` logs, `Ctrl+Shift+T` terminal, `Ctrl+Enter` start/stop, `Ctrl+K` paleta (comandos + "Ir para <seção>"), `Esc` fechar overlay | `src/gui/Main.qml` | UI-only | Baixo | `Delete`/`Ctrl+Delete` planejados (não existem) |
| Notificação de disco baixo | Timer do `SystemController` chama `system.disk`; se `low`, emite `diskLow` com o filesystem acima do limiar (`notifications.diskThresholdPercent`) | RPC `system.disk`; `SystemController::checkDiskHealth` → `Notifications` (D-Bus) | Backend | Baixo | Também existe `system disk` no CLI; verifica `/`, `state/` e storage do Podman |

---

## 3. Matriz resumida

| Categoria | Funcionalidade | Complex. | Dependência crítica | Observação |
|---|---|---|---|---|
| Containers | Listar + agrupar por projeto | Baixo | `containers.list` + labels Compose | Sem paginação; agrupamento em JS |
| Containers | Abas de status / busca / filtro de projeto | Baixo | dados do list | Tudo client-side |
| Containers | Multi-seleção + teclado | Médio | — | Implementação manual de seleção |
| Containers | Criar container (diálogo completo) | Alto | `containers.create`, helper p/ LAN, imagem local | Validações duplicadas; proxy/CA injetados |
| Containers | Pull on-demand na criação | Médio | `images.pull` stream | Um pull global por vez |
| Containers | Start/Stop/Restart | Baixo | RPC de ciclo de vida | Sem CLI correspondente |
| Containers | Pause/Unpause | Baixo | RPC | — |
| Containers | Kill | Baixo | RPC | Sem seletor de sinal na GUI |
| Containers | Renomear / Duplicar | Baixo/Médio | RPC | Duplicar não copia limites/restart/flags |
| Containers | Remover (single/lote) | Médio | RPC + `ClosePorts` helper | Portas wildcard fechadas best-effort |
| Containers | Iniciar/Parar todos e ações por projeto | Médio | N RPCs em loop | Sem lote nativo no daemon |
| Containers | Expor/Fechar LAN | Médio | helper `OpenPorts/ClosePorts`, polkit, firewalld/ufw | Só binds `0.0.0.0`; até 32 portas |
| Containers | Abrir porta no navegador | Baixo | regex na string de portas | Frágil |
| Containers | Inspector lateral Info/Ações | Médio | dados do list | Sem copiar ID/revelar (doc diverge) |
| Containers | Overlay de detalhe (10 abas) | Alto | QWidget/QQuickWidget, `containers.inspect` | 2 streams ao abrir |
| Containers | Visão geral / Stats (60 pts, ~1 s) | Médio | `containers.stats.subscribe` (polling) | Sem pausar/retomar |
| Containers | Abas Info/Ambiente/Redes/Volumes | Baixo | parse do inspect no QML | Ambiente mascara por substring |
| Containers | Aba Arquivos (list/download/upload) | Médio | Libpod `/archive` (tar em memória) | Sem create/rename/delete; upload sem file picker |
| Containers | Aba Inspect | Baixo | `containers.inspect` | Copiar JSON |
| Containers | Top / Changes / Export / Commit | Médio | RPC (sem GUI/CLI) | `export` síncrono até 600 s |
| Containers | Checkpoint / Restore | Médio | CRIU | Só RPC/CLI |
| Containers | Exec one-shot | Médio | hijack + TTY | Sem stdin/resize; stderr misturado |
| Containers | Notificações die/oom/unhealthy | Médio | eventos + D-Bus | Cooldown por container |
| Imagens | Listar | Baixo | `images.list` | `all` não exposto na GUI |
| Imagens | Pull (plataforma, progresso, cancelar) | Médio | `images.pull` stream | Payload cru do engine |
| Imagens | Push | Médio | `images.push` stream | Só CLI |
| Imagens | Tag / Untag | Baixo | `images.tag|untag` | Parsing no controller |
| Imagens | Remover (single/lote) | Baixo | `images.remove` | Lote por N RPCs |
| Imagens | Prune + prévia (`system.df`) | Médio | `images.prune`, `system.df` | GUI só dangling |
| Imagens | Importar tar | Baixo | `images.load` | Síncrono |
| Imagens | Exportar tar | Baixo | `images.export` | Sem GUI |
| Imagens | Histórico / Inspect | Baixo | `images.history|inspect` | Só CLI |
| Volumes | Listar | Baixo | `volumes.list` (+ `/system/df` extra) | Custo duplicado de df |
| Volumes | Criar / Remover (single/lote) | Baixo | `volumes.create|remove` | options/labels não expostos |
| Volumes | Prune + prévia | Baixo | `volumes.prune`, `system.df` | — |
| Volumes | Clonar | Médio | `cp --reflink=auto` nos mountpoints | Depende de `cp`/permissão |
| Volumes | Importar do host | Médio | `cp -a` nos mountpoints | Aditivo, síncrono |
| Volumes | Exportar/Importar `.tar.zst` | Médio | libarchive no daemon | Só API/CLI |
| Redes | Listar / Criar / Remover | Baixo | `networks.*` | List `N+1` (inspect por rede p/ contar containers); GUI não envia driver/ipv6/labels |
| Redes | Conectar / Desconectar | Baixo | `networks.connect|disconnect` | Container digitado à mão; aliases só via API/CLI |
| Pods | Listar / Criar | Baixo | `pods.list|create` | Só nome |
| Pods | Start/Stop/Restart / Remover (single/lote) | Baixo | `pods.*` | Lote por N RPCs |
| Compose | Listar projetos (labels) | Médio | labels `com.docker.compose.*` | Projeto sem container não aparece |
| Compose | Subir por diretório / Derrubar | Alto | provider externo + processo 10 min | Sem stream/progresso; bloqueia thread RPC |
| Compose | Restart/Stop/Start (serviço) | Alto | provider externo | GUI sem seletor de serviço |
| Compose | Lote (up/down/restart) | Médio | N processos Compose | Pode exceder 10 min |
| Compose | Logs (projeto/serviço) | Alto | fan-out de streams de logs | Sem dropped/backpressure |
| Compose | Abrir YAML / diretório | Baixo | `xdg-open` | Depende do label working_dir |
| Compose | Detecção de provider | Médio | binários no PATH / env | Cacheado; inclui `podman-compose` |
| Builds | Listar histórico | Baixo | SQLite `builds` | `total` enganoso |
| Builds | Novo build (contexto/Dockerfile/tag/args/plataformas) | Médio | validações + `builds.start` | Tar em memória ≤512 MB |
| Builds | Build single-plataforma | Alto | Libpod `/build` + libarchive | Ignora `.dockerignore`; steps por regex |
| Builds | Build multi-plataforma | Alto | CLI `podman build --manifest` | Sem steps; `podman manifest rm` antes |
| Builds | Log ao vivo | Médio | stream `builds.delta` | Buffer 10k; sem busca |
| Builds | Cancelar | Médio | `builds.cancel`→unsubscribe | Mata processo/stream |
| Builds | Remover / lote | Baixo | `builds.remove` | Apaga log em disco |
| Builds | Detalhe + steps | Baixo | `builds.get` | Sem GUI |
| Logs/Stats | Logs do container (follow/tail) | Alto | Libpod logs + demux | Sem stream id/dropped; timestamps embutidos |
| Logs/Stats | Visualizador (busca/follow/wrap/timestamp/JSON) | Médio | `AppLogView` | TextArea único, rebuild 50 ms |
| Logs/Stats | Stats do container | Médio | polling 1 s `/containers/stats` | 1 thread/assinatura |
| Logs/Stats | Stats do sistema / Activity Monitor / `top` | Médio | `/proc` + snapshot stats | 2 s; CLI `top` |
| Logs/Stats | Eventos globais (toast/refresh/notificação) | Médio | `events.subscribe` + reconexão | Só containers; backoff 1→30 s |
| Logs/Stats | Streams de pull/push/compose/build | Médio/Alto | handlers dedicados | `builds` sobrevive à desconexão |
| Exec/Terminal | Terminal embutido (dock e aba do detalhe) | Alto | QTermWidget + binário `podman` na GUI | Bypassa daemon/socketPath; `/bin/sh` fixo |
| Exec/Terminal | Nova sessão externa / abrir externo | Médio | descoberta de emulador | Sem shell |
| Exec/Terminal | Exec one-shot | Médio | hijack TTY | CLI/API apenas |
| Exec/Terminal | Exec interativo via RPC | Alto | não implementado | Hoje inexistente |
| Prune | `system.df` normalizado / total recuperável | Médio | Libpod `/system/df` | Estimativa |
| Prune | Prévia + prune de imagens/volumes | Baixo | RPC prune + `system.df` | Sem prune de containers/redes/build cache |
| Prune | Reset geral | — | doc cita, não existe | — |
| Registries | Login/Logout/credenciais | Médio | não implementado | Auth delegada ao Podman |
| Outras | Proxy `*.localhost` | Alto | `HttpProxy` + `listContainers` | Sem RPC de domínios |
| Outras | Injeção de proxy/CA em containers | Médio | settings `network.proxy` + `applyCaTrustMount` | Invisível na UI |
| Outras | Estado do engine / `engineStart` | Médio | ping + systemd user | Só rootless |
| Outras | Emulação (`system.emulation`) | Baixo | binfmt/FEX | CLI/sem GUI |
| Outras | Disco do host (`system.disk`) | Baixo | statvfs | CLI/sem GUI |
| Outras | Inventário Docker read-only | Baixo | `docker.sock` | Só `setup.dockerImpact` |
| Outras | Bandeja (containers) | Médio | eventos/controllers | Reconstrói menu por assinatura |
| Outras | CLI de engine | Médio | RPC/streams | Faltam vários comandos documentados |
| Outras | Settings de engine | Baixo | schema `settings.*` | `docker.*` inertes |
| Outras | Atalhos / paleta | Baixo | `Main.qml` | `Delete` planejado |

---

## 4. Funcionalidades "invisíveis" que sustentam a UI

- **Assinatura única de eventos + reconexão**: `Backend` abre `events.subscribe`; o `StreamClient` reconecta com backoff exponencial 1→30 s após `subscriptionReady`; eventos duplicados são filtrados por `id|action|time` num `QSet` de até 500.
- **Refresh coalescido**: todo evento de container agenda `m_refreshTimer` (single-shot 300 ms) que chama `refresh()` (containers) e `refreshCatalog()` (images/volumes/networks/pods/compose/builds + `system.df`). Vários eventos num intervalo viram uma única rodada.
- **Coalescência por controller**: `CatalogController::refresh()` mantém uma leitura em voo + flag `pending` + **geração** (`m_refreshGeneration`), descartando respostas atrasadas de leituras antigas; evita empilhar RPCs obsoletos.
- **Fila serializada de ações**: `ControllerBase` executa uma ação por vez, enfileira as seguintes, ignora duplicatas no mesmo alvo (`hasPending`) e expõe `actionActive`/`runningTargets` para desabilitar botões por item.
- **Lotes no cliente**: "Iniciar/Parar/Remover todos", ações por projeto, imagens/volumes/redes/pods/compose/builds em lote rodam num `runJob` local que faz N RPCs síncronos com um único `RpcClient` e agrega `{count, failed, lastError}` ("3 de 5 itens falharam…").
- **Reconciliação pós-ação**: `actionCompleted(method, id, ok)` permite ao overlay de detalhe recarregar só o recurso afetado; `catalogDirty` recarrega catálogos.
- **Streams dedicados no detalhe**: `ContainerDetailController` abre inspect + stats + logs próprios ao abrir o overlay e cancela/limpa ao fechar; guarda o alvo mais recente (`m_pendingId`) para nunca aplicar resposta atrasada de outro container.
- **Throttle de logs**: buffers de 10.000 linhas (descarta as 2.000 mais antigas ao exceder) e sinalização de UI a cada 50 ms (`m_logsTimer`); `ComposeController`/`BuildController` repetem o mesmo padrão.
- **Históricos de sparkline**: 60 amostras por métrica (CPU, RAM, rede RX/TX, disco R/W) no detalhe, calculadas em C++ e expostas ao QML.
- **Deduplicação de erros/estado**: `Backend` só mostra toast de evento por 4 s (`m_eventTimer`); erros de ação alimentam `lastError` por controller; `PODSTACK_IMAGE_NOT_FOUND` é tratado como fluxo (botão de pull) e não como erro comum.
- **Validação client-side antes do RPC**: `ContainerController::createContainer` parseia env/labels/portas/mounts (aceita vírgula ou quebra de linha) e falha com `actionFailed` para manter o diálogo aberto; `BuildController` parseia args/plataformas; `ImageController` divide `repo:tag`.
- **Injeção implícita no daemon**: proxy env (`network.proxy`, `proxyExclude`) e CA local (mounts read-only nos anchors de trust) são aplicados em `containers.create`/`duplicate` sem aparecer no formulário; label `dev.podstack.ca=false` desliga.
- **Regra de porta LAN**: todo port mapping sem `hostIp` vira `127.0.0.1`; `exposeLan:true` força `0.0.0.0`, exige helper e abre o firewall; `containers.remove` fecha portas wildcard best-effort.
- **Formatação de stats no daemon**: `formatContainerStats` converte o JSON do Libpod em strings (`"1.5%"`, `"1MB / 1GB"`, `"1.00kB / 2.00kB"`) e o daemon injeta `subscriptionId` — o cliente parseia strings em números para os gráficos.
- **Activity Monitor e `top`**: `StatsCollector` mantém estado prévio para calcular taxas (primeira amostra zerada); `top --once` exige duas amostras.
- **Persistência de builds**: log em `~/.local/state/podstack/builds/<buildId>.log`, registro em SQLite (`builds`/`build_steps`), steps extraídos de `STEP n/m:` só no fluxo Libpod; remoção apaga log e linha.
- **Cache de provider Compose**: `ComposeManager` resolve uma vez (mutex) e reaproveita; `PODSTACK_COMPOSE_PROVIDER` e `PODSTACK_DOCKER_COMPOSE_PLUGIN` permitem override hermético em testes.
- **Normalização de `system.df`**: `core/system/DiskUsage.cpp` (compartilhada entre daemon e GUI) calcula `dangling`/`unused`/`inUse`, `reclaimableBytes` e `totalReclaimableBytes`, ignorando entradas malformadas.
- **Filtros/ordenação**: só em Containers (status, busca, projeto, agrupamento por projeto com "Sem projeto" por último e grupos ordenados alfabeticamente, recolhíveis) — o resto das listas não tem busca/ordenação (Explore: `ImagesPage`, `VolumesPage`, etc. não têm `SearchField`).
- **Estado de terminal sobreposto**: o QML emite `terminalAreaChanged(rect, visible)` a cada resize/troca de aba e o `ContainerDetailDialog` reposiciona o `TerminalView` (QTermWidget) sobre o placeholder.
- **Tema/estado do app**: `AppPalette` espelha `Theme.qml` no `QPalette` (docks, diálogos nativos, clear color) e `UiState` persiste seção/abas/geometria — fora do engine, mas afeta as telas.
- **Status bar/sidebar**: contadores derivam dos itens já carregados (containers running/total, imagens, volumes, machines) — sem RPC extra.

---

## 5. Lacunas / ambiguidades encontradas

1. **`containers.logs.delta` diverge da doc**: `api-rpc.md` §5.1 promete `{stream, ts, line}` e o evento `containers.logs.dropped`; o handler emite apenas `{subscriptionId, line}` e o timestamp vem embutido na linha (o request usa `timestamps=true`). O demux descarta a distinção stdout/stderr (a doc de UI fala em "cores por stream"); não existe fila/backpressure nem `dropped`.
2. **Exec interativo é só plano**: `api-rpc.md` §5.4 mostra `containers.exec.data/exec.exit` como "notificações de stream", mas o próprio §9 e o código confirmam que **não existem**; o terminal real é um processo `podman exec -it` na GUI (QTermWidget), fora do daemon e do socket configurado.
3. **Superfícies de arquivo divergem**: `ui-map.md` §5.5 lista abrir/baixar/enviar/criar pasta/renomear/apagar/copiar caminho/editor externo; o código só tem listar, baixar (clique → `~/Downloads`) e enviar (caminho digitado). `AppFileList` não tem breadcrumb formal (mostra caminho + Subir).
4. **"Copiar ID / revelar no gerenciador"** (ui-map §5.1) e **ações de linha no hover** não aparecem no `AppInspector.qml`/`ContainersPage.qml`.
5. **Logs/Stats no inspetor**: a doc cita botão pausar/retomar nos Stats e cores stdout/stderr; não há pausa no stream (só assinatura por `intervalSeconds`) nem coloração no `AppLogView`.
6. **Export/Import de volumes e export de imagens existem só em API/CLI**: `volumes.export`, `volumes.import` e `images.export` não têm controle na GUI (`ImageController::exportImage` existe sem binding QML; `VolumeController` não tem export/import). O CHANGELOG descreve "CRUD de volumes e redes, clone, export/import .tar.zst" sem distinguir CLI.
7. **Imagens: push/history/inspect sem GUI**; prune da GUI só faz dangling (`all=false`) embora o RPC/CLI aceitem `--all`.
8. **Containers: `top`, `changes`, `export`, `commit` têm RPC mas não têm GUI nem CLI**; `checkpoint`/`restore` só em RPC/CLI. O CLI de containers **não tem** `start/stop/restart/rm/logs` (a `cli-parity.md` exemplifica `podstack start web db`, `podstack logs -f web`).
9. **CLI documentado e ausente**: `docker`, `docker migrate`, `login`/`logout`, `reset`, `domain *`, `debug`, `machine run`, `volume export/import` no topo (existem sob `volumes`), flags de `ps` (`--format` só `json`), `top` está implementado. `podstack` sem args deveria abrir shell na máquina default (não faz: mostra usage).
10. **`docker.*` settings inertes**: `docker.exposePortsToLan`, `docker.enableContainerdImageStore`, `docker.daemonJsonPath`, `docker.defaultNetwork` constam no schema e nos `restartRequired`, mas nenhum código os lê. Não há compatibilidade Docker API nem comando `docker` — o único suporte a Docker é `DockerInventory` (read-only) para o aviso de remoção do setup.
11. **`total` enganoso**: handlers de list com page (`containers.list`, `builds.list`) retornam `total` = tamanho da página/itens retornados, não o total real; `images.list`, `volumes.list`, etc. idem. A GUI nunca usa `limit/offset`; `builds.list` limit default 50 (histórico truncado sem aviso).
12. **`images.list` na GUI não envia `all`**: default do Libpod `all=false` tende a omitir imagens intermediárias (dangling `RepoTags` vazias ainda aparecem no código como `dangling=true`); não há como ver imagens intermediárias na GUI.
13. **Networks**: `createNetwork` aceita `driver`, `ipv6`, `labels` mas a GUI só envia nome/subnet/gateway e não expõe aliases no connect; `listNetworks` faz um `GET /networks/{name}/json` por rede apenas para contar containers (N+1, custo em hosts com muitas redes). O daemon não valida CIDR/sobreposição (erro vem do Podman).
14. **Compose dependente de labels**: projetos cujo container não tem `com.docker.compose.project.working_dir` aparecem na lista, mas a GUI usa `workingDir` como `projectPath` — ações ficam desabilitadas (`selectedPath` vazio). A doc diz que `listProjects` resolve o config file no workingDir; sem workingDir não há fallback para achar o diretório. Além disso, `compose.projects.list` só conhece projetos com containers vivos.
15. **Provider Compose**: a doc cita `docker-compose`, `podman compose` ou `docker compose`; o código também aceita `podman-compose` standalone e plugins em `/usr/libexec/docker/cli-plugins`; o resultado é cacheado para sempre no processo. As ações Compose são **síncronas** no `rpcPool` por até 10 min (sem progresso/stream), e o cliente usa timeout de 10 min.
16. **Build**: `buildContextTar` ignora `.dockerignore` e symlinks, normaliza permissões e carrega tudo em RAM (limite 512 MB, mas o tar é montado em `QByteArray` — pico de memória ~2×); build multi-plataforma não gera `steps` e deixa `imageId` vazio; não há `builds.cancel` no CLI. `parts` de `buildArgs` aceitam qualquer chave sem `-`/espaço/`=`.
17. **Volumes**: `clone`, `importHostPath`, `export`, `import` operam direto em `Mountpoint` no daemon (fora do Libpod) e usam `cp` externo ou libarchive; em modo rootful ou com storage remoto podem falhar. `volumes.list` dispara um `/system/df` extra a cada leitura. Não há `volumes.update`/recriar.
18. **Stats**: `containers.stats.subscribe` é polling (`stream=false`) e não o stream nativo; cada assinatura usa 1 thread do `backgroundPool` e gera 1 request/s. A formatação converte para strings e o cliente reparseia — contrato frágil para porte.
19. **`system.engineStart`** só funciona em rootless; rootful devolve `PODSTACK_UNSUPPORTED` e manda rodar `systemctl` manualmente.
20. **`complete`/`pause` do terminal**: a sessão de terminal do detalhe é criada ao abrir o overlay (não só ao entrar na aba) e o `podman` usado é o do PATH do usuário, não o socket configurado em `engine.socketPath`.
21. **`ContainerListModel` e `TerminalWindow` legado**: `ContainerListModel` está registrado em `main.cpp` mas não é referenciado por QML; `TerminalWindow` só é usado quando não há `terminalRequested` conectado (fallback).
22. **Settings `logs.bufferLines`**: existe `g_logBufferLines` em `ControllerBase` com setter, mas os buffers de logs de containers/compose/builds usam `10000`/`2000` fixos; não foi encontrado ponto que leia `logs.bufferLines` para esses streams.
23. **`containers.duplicate`** não copia `restartPolicy`, limites, `privileged`, `readOnly`, `init` e ignora `remove`; a doc não detalha o escopo da cópia.
24. **Timers e limites não óbvios**: a verificação de disco roda em timer no `SystemController` (não no daemon) e emite `diskLow` para `Notifications`; os streams de stats de container são assinaturas independentes, então abrir o detalhe de um container já ativo no inspetor duplica a coleta (2 pollings de 1 s para o mesmo container) além do snapshot global do Activity Monitor.
25. **Eventos não consumidos**: `events.subscribe` entrega eventos de todos os tipos, mas o `Backend` ignora tudo que não é `Type=container` (imagens/volumes/redes/pods dependem de refresh manual ou de outra ação).
26. **`compose.logs.subscribe`** usa `tail=200` fixo e `follow=true` para todos os containers do projeto; não há `unsubscribe` por serviço nem tratamento de erro do stream além do `lastError` do controller; a UI prefixa `serviço | ` na linha.
27. **`volumes`/`images` em lote** são N chamadas RPC sequenciais no processo GUI (não no daemon); com dezenas de itens a UI fica com `actionActive` até terminar e não há cancelamento.
