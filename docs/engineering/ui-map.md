# Mapa de UI — PodStack

> Especificação de telas, navegação, componentes QML, design tokens, atalhos e estados. Identidade visual própria, inspirada em densidade e organização de IDEs de containers — **sem copiar assets/layout proprietário**.

---

## 1. Princípios

1. **Três painéis**: sidebar → lista → inspector. O usuário nunca perde o contexto.
2. **Densidade com respiro**: linhas compactas (32–36 px), agrupamentos claros, detalhes sob demanda.
3. **Status sempre visível**: cor + ícone + texto (nunca só cor).
4. **Ação no contexto**: toolbar para o global, menu de contexto para o item.
5. **Feedback imediato**: estados otimistas + reconciliação; skeletons em vez de spinners infinitos.
6. **Acessível**: foco visível, contraste AA, atalhos completos.

---

## 2. Layout da janela principal

```
┌────────────────────────────────────────────────────────────────────────────┐
│ Toolbar  [☰] PodStack   [+ Criar] [Importar] [Abrir]   [🔍 Buscar] [⚙]    │
├───────────────┬──────────────────────────────────────┬─────────────────────┤
│ Sidebar (220) │ Lista (flex)                         │ Inspector (480)     │
│               │                                      │                     │
│ ENGINE        │ Tabs: Todos | Rodando | Parados      │ [Info][Stats][Logs] │
│  Containers 12│ Filtro: [todos ▾]  Ordenar: [nome ▾] │ [Terminal][Files]   │
│  Images     8 │ ┌──────────────────────────────────┐ │                     │
│  Volumes    5 │ │ ● api        running   nginx  80 │ │  api                │
│  Networks   4 │ │ ● db         running   pg     5432│ │  nginx:alpine       │
│  Compose    3 │ │ ○ worker     stopped   node       │ │  ...                │
│  Builds     3 │ └──────────────────────────────────┘ │                     │
│  Pods       2 │                                      │                     │
│ KUBERNETES    │                                      │                     │
│  Services   2 │                                      │                     │
│  Contextos    │                                      │                     │
│ LINUX         │                                      │                     │
│  Machines   2 │                                      │                     │
│  Devices    5 │                                      │                     │
│ GENERAL       │                                      │                     │
│  Activity     │                                      │                     │
│  Commands     │                                      │                     │
│               │                                      │                     │
│ [Settings]    │                                      │                     │
├───────────────┴──────────────────────────────────────┴─────────────────────┤
│ Status: engine rootless · Podman 5.8.9 · 12 containers · CPU 3% · 1.2 GB   │
└────────────────────────────────────────────────────────────────────────────┘
```

- Splitter arrastável; larguras persistem por seção.
- Colapsar sidebar (`Ctrl+B`) e inspector (`Ctrl+Shift+B`).
- Mínimo 1024×640; layout adapta inspector para drawer abaixo de 900 px.

---

## 3. Sidebar

| Grupo | Item | Contador | Ação primária |
|---|---|---|---|
| **Engine** | Containers | running/total | criar container |
| | Imagens | total | baixar/importar |
| | Volumes | total | criar/importar |
| | Redes | total | criar rede |
| | Compose | projetos/ativos | subir por diretório |
| | Builds | ativos/histórico | novo build |
| | Pods | running/total | criar pod |
| **Kubernetes** (só com cluster habilitado) | Kubernetes | pods + services | atualizar |
| **Linux** | Máquinas | running/total | criar máquina |
| | Dispositivos | conectados | anexar/desanexar |
| **General** | Activity Monitor | — | abrir |
| | Commands | — | abrir referência |
| **Rodapé** | Configurações | — | abrir preferências |
| | Logs | — | abrir logs do app |

- **Idioma da UI:** pt-BR é a língua-fonte das strings visíveis. `en-US` é catálogo de tradução
  (`translations/podstack_en_US.ts`), não vocabulário misturado no código.
- **Valor cru do engine não é texto de UI.** Estados (`running`, `exited`, `stopped`) e
  políticas aparecem traduzidos via `Theme.stateLabel()` / `Theme.machineStateLabel()`; o valor
  original fica para o Inspect e para o tooltip.
- **Pods do Podman ficam em Engine**; K8s Pods aparecem no contexto do cluster (M5), não como o mesmo item.
- **Seleção usa fundo `accent.soft`**, sem barra vertical ou outline de acento.
- Grupos colapsáveis; estado persistido.
- Badge de erro/atenção agregado no grupo.
- Modo rootful indicado por badge "root" no rodapé.
- Busca na sidebar filtra itens e seções.

---

## 4. Lista

### 4.1 Elementos

- **Tabs** por seção (ex.: Todos / Rodando / Parados; Compose groups).
- **Barra de filtro**: texto, chips (status, arquitetura, projeto), ordenação.
- **Cabeçalho de colunas** clicável (nome, status, imagem, portas, idade).
- **Linhas**: status dot + ícone + nome + metadados; hover revela ações rápidas.
- **Multi-seleção**: `Ctrl+click`, `Shift+click`; barra de ações em lote.
- **Menu de contexto**: iniciar/parar/remover, copiar ID/imagem/endereço, abrir no navegador, revelar no gerenciador.

### 4.2 Por seção

| Seção | Colunas principais (implementado) | Ações de toolbar |
|---|---|---|
| Containers | agrupado por projeto Compose (cabeçalho recolhível; containers sem projeto no fim), nome, status, imagem, portas | criar, start/stop all, filtro de status + filtro de projeto, ações por projeto (iniciar/parar, reiniciar, remover o projeto inteiro), expandir (overlay com terminal) |
| Images | repositório:tag, digest, tamanho, uso | baixar, importar, tag, untag, prune (prévia), remover, lote por seleção |
| Volumes | nome, driver, tamanho, links | criar, clone, importar do host, prune (prévia), remover, lote por seleção |
| Networks | nome, driver, subnet, containers | criar, conectar, desconectar, remover, lote por seleção |
| Pods (Podman) | nome, status, containers, ID | criar, start, stop, restart, remover, lote por seleção |
| Compose | projeto, status, serviços, diretório | subir, derrubar, reiniciar, logs, abrir YAML/diretório, lote por seleção |
| Builds | imagem, status, duração, origem, plataformas | novo build, cancelar, remover, log, lote por seleção |
| Services (K8s) | planejado (M5) | — |
| Machines | nome, distro, estado, SSH | criar, importar, exportar, start/stop/restart, excluir, lote por seleção |
| Devices | tipo, nome, VID:PID, status | attach/detach |

**Prune com prévia (T2-18):** os diálogos de Imagens e Volumes chamam
`backend.refreshDiskUsage()` ao abrir, consultam `system.df` e listam
`sections.images.items`/`sections.volumes.items` com nome, tamanho e situação
(dangling/sem uso/em uso) e o total recuperável estimado. A lista tem altura limitada e,
quando vazia, mostra uma mensagem. Nenhum mountpoint/path é exposto na prévia.

### 4.3 Estados

- **Vazio**: ilustração leve + título + ação primária + dica de CLI.
- **Carregando**: skeleton de 6 linhas.
- **Erro**: mensagem + `Tentar novamente` + `Ver diagnóstico`.
- **Sem permissão**: explicação + como habilitar (rootless/rootful).
- **Filtro sem resultado**: "Nenhum item corresponde" + limpar filtro.

---

## 5. Inspector

Hierarquia de ações (padrão do card lateral e do overlay): **uma primária + uma secundária
no corpo + `⋯` com o resto**. Em Machines ficam expostos iniciar/parar, SSH e expandir; o menu
agrupa ciclo de vida, acesso (portas, serial, USB, áudio), armazenamento (recursos, snapshots),
arquivo (clonar, exportar, renomear) e a ação destrutiva. Em Containers a única porta de remoção
é o painel de lote; `Parar todos` pede confirmação com a contagem.

Abas por tipo (estado do M4 após o redesenho do detalhe):

| Aba | Container | Machine | Volume | Image | Observação |
|---|---|---|---|---|---|
| **Info** | ✅ card lateral | ✅ | planejado | planejado | nome, imagem, portas, estado, health, ações |
| **Logs** | ✅ overlay (Detalhes) | ✅ | — | — | container: streaming/follow; machine: one-shot + Atualizar |
| **Stats** | ✅ overlay (aba Stats) | ✅ | — | — | CPU, memória, rede, disco/PIDs + gráfico; machine via SSH (2 s) |
| **Files** | ✅ overlay (Detalhes) | planejado | planejado | — | enviar, baixar e navegar via `FilesView` no detalhe; saiu do card lateral |
| **Terminal** | ✅ aba interna do detalhe | ✅ aba interna do detalhe | — | — | `TerminalView`/QTermWidget em placeholder do QML; **Nova sessão em janela** via `ExternalTerminal` |
| **Inspect** | ✅ overlay | — | — | — | JSON completo via `containers.inspect` |

### 5.0 Containers — diálogo **Novo container**

Campos: imagem (obrigatória), nome, comando (sem shell), portas (`host:container`,
`ip:host:container`, sufixo `/udp`), env (`CHAVE=valor`), volumes (`origem:destino[:ro]`),
labels (`chave=valor`), workdir, usuário, rede (seletor das redes existentes + **Padrão**),
restart (`no`/`always`/`unless-stopped`/`on-failure`), CPUs (decimal) e memória em MB.
Flags: remover ao parar, init, privileged, read-only e **Expor portas na LAN**.

Fluxo: o diálogo **não** fecha ao criar; ele desabilita o botão enquanto o daemon responde e
mostra o erro no próprio formulário (os campos digitados continuam lá). Se a imagem não existir
localmente (`PODSTACK_IMAGE_NOT_FOUND`), aparece **Baixar imagem** com o progresso do pull e a
criação é repetida ao terminar. No sucesso, a lista seleciona o container recém-criado.

Lista e inspector: a linha mostra `imagem · id curto · idade · portas`, badge do projeto Compose
e saúde; a busca casa com nome, imagem, ID e projeto. O inspector mostra **PROJETO** (projeto /
serviço), **CRIADO** e o ID. A remoção em lote (multi-seleção) pede confirmação e usa `force`.

Sem lista: a página distingue **Carregando…**, **Nenhum container encontrado** (com o botão
*Novo container*) e **daemon inacessível**, com *Tentar novamente* e *Reiniciar daemon*.

Ações da GUI no M3: criar container (diálogo), start/stop/restart/pause/unpause/kill/remove, renomear, duplicar, abrir porta, abrir terminal, `Iniciar todos`/`Parar todos`, ações por projeto (parar/reiniciar/remover o grupo) e logs/stats do container selecionado no inspetor, multi-seleção (`Ctrl`/`Shift` + lote) em Images, Volumes, Networks, Pods, Compose, Builds e Machines, upload para containers, e Settings dirigido pelo schema (88 chaves, T7-01). O catálogo tem seções navegáveis para Images (pull/importar/tag/untag/prune/remover), Volumes (criar/clone/importar do host/prune/remover), Networks (criar/conectar/desconectar/remover) e Pods (criar/start/stop/restart/remover). **Compose** agrupa projetos por labels, sobe/derruba via provider, abre YAML/diretório e assina logs por serviço ou agregados. **Builds** inicia builds via Libpod (uma ou nenhuma plataforma) ou uma manifest list via CLI do Podman (duas ou mais), exibe as plataformas no diálogo e na coluna `PLATAFORMAS` do catálogo quando há dados, mostra progresso/log (sem steps no fluxo multi-plataforma) e mantém histórico em SQLite. **Machines** (M4) lista NOME/DISTRO/ESTADO/SSH, mostra Info (incluindo os mounts virtiofs source → target e o toggle **Encaminhar SSH agent** com aviso de segurança), Logs do `console.log` (com seleção de texto, copiar e horário da captura) e Stats (cards e sparklines de CPU, RAM, disco, rede e I/O) e permite criar (com senha opcional só em hash, mounts `origem:destino[:ro]` e o checkbox **Modo isolado**, que desabilita mounts/agent e força a rede restrita), importar/exportar `.tar.zst` (com progresso e cancelamento), start/stop/restart, expandir o detalhe em overlay, abrir SSH na aba Terminal desse detalhe (com `-A` quando o agent está encaminhado), gerenciar arquivos na aba Files (listar, baixar para `~/Downloads` e enviar), gerenciar snapshots do disco (criar/restaurar/remover com confirmação) e excluir com confirmação. **Eventos globais** aparecem como toasts no topo. A barra de status mostra a conexão com o daemon, contagens de containers/imagens/volumes/machines e a licença. Services e Devices permanecem desabilitados até os marcos seguintes.

### 5.1 Info

- Cabeçalho: ícone, nome, status, ações (start/stop/ssh/restart/delete).
- Largura do painel: ~480 px no modo normal e ~320 px no compacto (janela < 1100 px);
  a lista encolhe com `Layout.fillWidth`. As grades de Info/Ações usam uma coluna quando
  não há espaço (limiar de 460 px) para não cortar ID, portas, estado ou botões.
- Botão **Expandir** (ícone expand, quatro setas para fora) abre o detalhe do container
  em overlay integrado (seção 5.7). O card lateral mostra somente **Info** e **Ações**.
- Machines: o botão **Expandir** abre o overlay da machine (seção 5.8); o botão **SSH**
  do card lateral abre o mesmo overlay já na aba **Terminal**. **Portas** abre o diálogo de
  port forwarding da machine.
- Grid de metadados: ID, portas publicadas, estado, criado e saúde.
- Ações: abrir no navegador, copiar ID, revelar no gerenciador.
- **Exposição LAN (T2-15):** na célula de portas, o botão alterna **“Expor na LAN”** /
  **“Fechar LAN”** para containers com portas publicadas (`backend.exposeContainerLan`).
  O aviso lembra que só as portas publicadas são afetadas e que containers antigos em
  `127.0.0.1` exigem recriação; erros (`PODSTACK_UNSUPPORTED`/`PODSTACK_HELPER_REQUIRED`)
  aparecem junto ao botão e no rodapé de ações. O diálogo de criação tem o checkbox
  **“Expor portas na LAN”** com o mesmo aviso; sem ele, o bind é `127.0.0.1`.

### 5.2 Stats

- Cards: CPU %, memória (usado/limite), rede RX/TX, disco R/W, PIDs.
- Gráfico de linha (60 s) com tooltip; atualização 2 s.
- Botão pausar/retomar.
- **Machines (M4):** a aba **Stats** coleta de dentro da VM por SSH one-shot a cada 2 s
  (`machines.stats.subscribe`) e mostra cards de CPU, RAM (usado/total), disco (usado/total),
  rede ↓/↑ e I/O de disco (leitura/escrita), com sparklines de CPU/RAM (0–100) e rede
  (autoescala). Ao abrir a aba a subscription começa; ao sair, é cancelada. Estados vazios
  (“aguardando amostras”, machine parada) e erros de SSH aparecem no próprio painel.

### 5.3 Logs

- Toolbar: follow (toggle), busca, filtro (só matching), wrap, timestamps, pretty JSON, limpar, exportar.
- Lista virtualizada com cores por stream (stdout neutro, stderr vermelho suave).
- Auto-scroll pausa ao subir; badge "novas linhas".
- Machines (M4): `console.log` one-shot com as últimas 200 linhas, seleção de texto, botão
  Copiar e indicador "Atualizado em" (horário da captura). O botão **Seguir console** liga o
  stream serial (`machines.console`): o mesmo `TextArea` passa a mostrar os deltas, com
  auto-scroll, e o botão vira **Parar console**; o follow para ao trocar de aba, trocar de
  machine ou fechar o inspetor. Erros do stream aparecem no cabeçalho da aba, sem substituir
  o `lastError` global. Copiar/Atualizar ficam desabilitados durante o follow. A aba
  **Info** lista os mounts virtiofs (`source → target`, com marca de somente leitura), se
  houver.

### 5.4 Terminal

- Emulação completa (cores, cursor, seleção, copy/paste, mouse).
- Componente reutilizável `TerminalView` (QTermWidget + barra com título e botão
  **Abrir externo**) usado no dock, na `TerminalWindow` legada e no overlay de detalhe.
- Terminal embutido em painel dockável (`QDockWidget` "Terminal") da janela principal,
  com abas (`QTabWidget`) por sessão; título = container/machine.
- Containers abrem `podman exec -it <id> /bin/sh`; machines abrem `ssh` na aba
  **Terminal** do detalhe da machine (seção 5.8), montada com `sshKeyPath`/`sshPort`/
  `sshUser` (`IdentitiesOnly=yes`, `StrictHostKeyChecking=accept-new`,
  `user@127.0.0.1`). O caminho legado `Backend::openMachineSsh` continua emitindo
  `terminalRequested` para quem não usa o overlay (dock/`TerminalWindow`). Fechar a aba
  encerra a sessão; fechar o dock apenas o esconde (as sessões continuam e uma nova
  sessão reabre o painel).
- **Abrir externo** relança o mesmo programa/argumentos priorizando
  `xdg-terminal-exec`, depois `$TERMINAL`, a configuração do desktop
  (`xdg-settings`/gsettings/KDE), `TERM_PROGRAM` e o desktop atual (niri → alacritty);
  os emuladores comuns são o último fallback. Nunca passa por shell.
- Menu: copiar tela/seleção (texto/ANSI/HTML), reset, fonte, fechar.

### 5.5 Files

- Breadcrumb + listagem (nome, tamanho, modo, mtime).
- Ações: abrir, baixar, enviar, criar pasta, renomear, apagar, copiar caminho.
- Editor externo com save-back opcional.

### 5.6 Inspect

- JSON viewer com árvore, busca, copiar, exportar.
- **Diferencial PodStack** (não existe como aba no OrbStack).

### 5.7 Detalhe do container (overlay integrado)

- Botão **Expandir** no cabeçalho do inspector abre o `ContainerDetailDialog`, um
  `QWidget` **filho da `MainWindow`** que cobre a janela inteira (sem frame nem janela
  separada) com fundo escurecido e um card central de margens ~24 px e cantos
  arredondados. O botão **x** do cabeçalho (ou `Esc`) encerra o overlay, os streams e a
  sessão de terminal. Ao redimensionar a janela, um event filter reajusta o overlay.
- O card lateral mantém apenas **Info** e **Ações**; logs, stats, files, ambiente,
  redes, volumes e inspect vivem no overlay.
- O card do overlay hospeda `ContainerDetail.qml` diretamente em um `QQuickWidget`
  (sem `QTabWidget` nativo). O terminal é uma **aba interna** do detalhe, entre
  **Arquivos** e **Inspect**: o QML reserva a área e o C++ sobrepõe a sessão
  `TerminalView` (`podman exec -it <id> /bin/sh`) sobre o placeholder, ocultando-a
  ao trocar de aba e preservando a sessão até fechar o overlay. O botão **Nova
  sessão em janela** abre uma nova sessão via `ExternalTerminal`; o **Abrir
  externo** do `TerminalView` continua no dock e na `TerminalWindow`.
- Cabeçalho do detalhe: nome, status, imagem, start/stop/restart, remover com
  confirmação e **x** para fechar. O terminal não fica mais no cabeçalho.
  O inspetor lateral tem atalhos **Logs** e **Stats** que abrem este detalhe já na
  aba correspondente.
- Abas de Detalhes (10):
  - **Visão geral** — cards de CPU, RAM (usado/total), rede ↓/↑ e disco R/W com sparklines
    de 60 amostras; stats em stream próprio (`containerDetailStats`), ~1 s.
  - **Logs** — `LogsView` em `TextArea` único (seleção multi-linha, Ctrl+C, Copiar, busca,
    wrap, timestamps, seguir e limpar) alimentado por `containerDetailLogLines`.
  - **Stats** — os mesmos cards de CPU, RAM, rede ↓/↑ e disco R/W em uma coluna
    (gráficos empilhados), com aviso de amostras ausentes e do erro do stream.
  - **Info** — estado, PID/exit, health, criado/iniciado, restart policy, imagem/digest,
    entrypoint/comando, workdir, usuário, portas publicadas e labels.
  - **Ambiente** — todas as `Config.Env` (`KEY=VALUE`); chaves com token/password/secret/
    authorization/key ficam mascaradas até **Mostrar valores**; Copiar respeita o mascaramento.
  - **Redes** — `NetworkSettings.Networks` (IP, gateway, MAC, aliases, NetworkID) e portas publicadas.
  - **Volumes** — `Mounts` (tipo, nome, source, destination, driver, RW e propagação).
  - **Arquivos** — `FilesView` para navegar, baixar e enviar arquivos do container.
  - **Terminal** — sessão embutida `podman exec -it <id> /bin/sh` sobre o placeholder,
    com o botão **Nova sessão em janela**.
  - **Inspect** — JSON completo e indentado de `containers.inspect`, com Copiar.
- Ao abrir: `loadContainerDetail(id)` + streams próprios de stats/logs. Ao fechar: ambos os
  streams são cancelados e os logs do detalhe são limpos. Erros de inspect aparecem no
  banner do overlay, sem poluir `backend.lastError` do inspector de containers.

### 5.8 Detalhe da machine (overlay integrado)

- `MachineDetailDialog` segue o padrão do detalhe do container: `QWidget` **filho da
  `MainWindow`**, sem janela do sistema, com scrim e card central, event filter de resize
  e **x**/`Esc` para fechar (parando a subscription de stats e encerrando a sessão SSH).
- O card hospeda `MachineInspector.qml` diretamente em um `QQuickWidget`, com
  `showTerminalTab=true` e `showFilesTab=true`; o mesmo componente continua no card lateral
  com ambos `false` (somente Info/Logs/Stats).
- Abas: **Info**, **Logs** (`console.log` one-shot + Copiar/Atualizar), **Stats**
  (métricas via SSH a cada 2 s), **Terminal** e **Files**. Entrar em Terminal interrompe a
  coleta de stats; sair dela não inicia logs. Entrar em Files (ou abrir o overlay nessa aba)
  chama `refreshMachineFiles(id, "/")`.
- A aba **Terminal** mostra a sessão SSH (`ssh -i <sshKeyPath> -p <sshPort> ... user@127.0.0.1`,
  com `-A` quando o SSH agent está encaminhado) sobre o placeholder e o botão **Nova sessão
  em janela** (`ExternalTerminal`). Sem `sshKeyPath`, nenhuma sessão é criada e o placeholder
  explica o motivo.
- A aba **Files** (`MachineFilesView.qml`) lista o diretório remoto via SSH, permite editar
  o caminho/subir um nível, baixar arquivo ao clicar (destino `~/Downloads/<nome>`) e enviar
  um arquivo local digitado no campo + **Enviar**. Erros aparecem no próprio painel; o
  estado de transferência não polui `backend.lastError`.
- Abertura: `openMachine(id, tab)` busca a machine em `Backend::machines()`, carrega
  `machines.get` (`loadMachineInfo`) e atualiza o card quando `machineInfoChanged`/
  `machinesChanged` chegam. Abrir pela lista usa a aba Info, pelo botão **Expandir**;
  o botão **SSH** do card lateral abre direto na aba Terminal (`tab=3`).
- Ações de ciclo de vida continuam no cabeçalho; **Exportar** abre o diálogo de
  arquivo `.tar.zst` (com progresso e cancelamento) e **Excluir** pede confirmação
  nativa e fecha o overlay após remover. **Renomear** abre um diálogo só com o novo nome
  (`machines.rename`) e **Clonar** pede o nome da cópia e acompanha o job de clone com o
  mesmo bloco de progresso/erro do export/import (`archiveStageLabel` + `machineCreate*`).
  **Recursos** abre o diálogo “Editar recursos” (`machines.update`): CPUs, memória e disco
  em GiB preenchidos da machine, com aviso de que o disco só cresce e que CPU/memória
  exigem restart; erro permanece inline e o diálogo fecha só no sucesso. **Portas** abre o
  diálogo “Portas da machine” (`machines.ports.list/set`): lista as portas extras com
  host→guest/protocolo/bind/rótulo e remover, campos host/guest/protocolo/LAN/rótulo com
  **Adicionar**, aviso de segurança para LAN e erro inline. A lista enviada exclui a SSH
  (gerenciada pelo daemon) e o diálogo fecha só no sucesso. **Serial** abre o diálogo
  “Portas seriais” (`machines.serial.list/attach/detach`): anexadas com **Desanexar** e
  portas do host (`ttyUSB`/`ttyACM`) com **Anexar**; aviso de restart e erro inline.
  **USB** abre o diálogo “Dispositivos USB” (`machines.usb.list/attach/detach`): anexados
  com **Desanexar** e dispositivos do host (`bus:address`) com **Anexar**.
  O botão **Ativar/Desativar áudio** chama `machines.audio.set` (PipeWire; restart se rodando).
  **Snapshots** abre o diálogo
  “Snapshots do disco” (`machines.snapshots.list/create/restore/remove`): lista nome/data/
  tamanho, campo de nome + **Criar**, e **Restaurar**/**Remover** por item com confirmação
  inline (restaurar avisa que o disco atual será substituído); a lista é recarregada ao abrir
  e depois de cada ação, e erros ficam inline.
- A aba **Info** tem o checkbox **“Encaminhar SSH agent”** (`backend.updateMachine` com
  `forwardSshAgent`), ligado ao `forwardSshAgent` da machine. A troca não reinicia a
  machine e sincroniza o bloco do `~/.ssh/config`; o `ssh` do PodStack (terminal embutido,
  terminal externo e CLI) passa a usar `-A` quando ativo. Abaixo do checkbox há o aviso:
  processos no guest podem usar as chaves do SSH agent do host — ative só em machines
  confiáveis. Em erro, o valor anterior é restaurado.

---

## 6. Diálogos

| Diálogo | Campos | Validação |
|---|---|---|
| Criar container | imagem, nome, comando, portas, env, volumes, workdir, user, flags, recursos, expor na LAN | imagem existente/pull; nome único; portas válidas; helper para LAN |
| Criar rede | nome, driver, subnet4, gateway, IPv6, labels | CIDR válido; sem sobreposição |
| Criar máquina | distro/versão, nome, CPU/mem/disco, user, user-data, modo isolado, mounts (`origem:destino[:ro]`, até 8), isolar rede, SSH agent | recursos mínimos; nome único; YAML válido; mounts absolutos/existentes e tags seguras; isolado desabilita/limpa mounts e agent, marca/desabilita “Isolar a rede” e envia `isolated` |
| SSH agent (Info) | checkbox “Encaminhar SSH agent” + aviso de segurança | máquina fora de `provisioning`/`deleting`; persiste e sincroniza sem reiniciar |
| Clonar máquina | novo nome; progresso (`stopping`/`disk`/`copy`/`metadata`/`starting`) | nome único; RFC 1123 |
| Exportar máquina | arquivo `.tar.zst`, substituir | caminho absoluto; padrão em `~/Downloads/<nome>.tar.zst` |
| Importar máquina | arquivo `.tar.zst`, nome, substituir | checksum/manifesto; nome RFC 1123 |
| Renomear | novo nome | nome único; RFC 1123 |
| Editar recursos | CPUs, memória (GiB), disco (GiB) | 1..256 CPUs; memória/disco ≥ 1 GiB; disco só cresce |
| Portas da machine | lista de portas (host/guest/protocolo/bind/rótulo), host, guest, protocolo, LAN, rótulo | 1..65535; hostPort único por protocolo; SSH preservada; aviso para LAN |
| Portas seriais | portas do host (`ttyUSB`/`ttyACM`/`ttyS`), anexadas por machine | caminho absoluto e legível; uma machine por porta; restart ao anexar/desanexar |
| Dispositivos USB | dispositivos USB do host (`bus:address`), anexados por machine | device presente no sysfs; um device por machine; restart ao anexar/desanexar |
| Snapshots do disco | lista nome/data/tamanho + Criar; Restaurar/Remover por item | nome `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$` e único; restauração/remoção pedem confirmação inline; restaurar substitui o disco atual |
| Confirmar remoção | lista + impacto | requer confirmação ou `force` |
| Reset Docker/K8s | escopo + aviso | digitar nome/`--yes` |
| Instalar helper/CLI | explicação + polkit | consentimento |
| Migração | origem, itens, prévia | espaço/rollback |

Todos com: foco inicial no campo primário, `Esc` cancela, `Enter` confirma quando válido, erros inline. Campos de caminho usam `PathField` com botão **Procurar…** que abre o `QFileDialog` nativo (abrir, salvar ou escolher diretório).

---

## 7. Settings

Diálogo modal (`AppDialog`, `Ctrl+,`) dirigido pelo schema do daemon (`settings.schema`), com
`AppSelect` de categoria, **busca global** (`AppSearchField` filtra por chave, descrição e
categoria em todas as categorias de uma vez) e uma lista rolável de linhas. Cada linha é gerada a partir de
`SettingsRow.qml`: chave, descrição, valor padrão, `AppBadge` de **reinício**/segredo, controle
adequado ao tipo (`FormCheck` para bool, `AppSelect` para enum, `FormField` para string/int/
int64/lista; `echoMode: Password` em `network.proxy`), botões **Salvar** e **Restaurar** e erro
inline. Nada é gravado direto no arquivo: `Backend::refreshSettings/setSetting/resetSetting` usam
`settings.get/set/reset/schema` via `RpcClient` em worker thread.

| Categoria | Conteúdo |
|---|---|
| **Geral** | iniciar no login, tema, idioma, tray, manter rodando, confirmações, onboarding e o bloco **Atualizações do PodStack** (checkbox “Verificar atualizações ao iniciar”, **Verificar atualizações** e **Instalar atualização** quando disponível) |
| **Engine** | rootless/rootful, socket, auto-start, restart em mudança de config |
| **Docker** | expor portas na LAN, containerd image store, containers.conf, rede default |
| **Rede** | HTTPS, proxy + exclusões, subnet, bridge, IPv6, LAN, domínio, portas |
| **Máquinas** | default, portas/forward, CPU/memória/disco, SSH agent, isolamento, SSH (porta, config, chave) |
| **Kubernetes** | habilitar, expor serviços, kubeconfig por domínio, SANs, CPU/memória/disco, paths |
| **Terminal/Logs** | fonte, tamanho, scrollback, wrap, busca, JSON, buffer |
| **Avançado** | helper, DNS, CA, log level, retenção de jobs/builds, cache de imagens, diagnóstico/report e telemetria |
| **Setup** | estado do onboarding, política do Docker, componentes, última validação |

A aba **Geral** começa com o bloco **Atualizações do PodStack**: o checkbox “Verificar
atualizações ao iniciar” grava `updates.mode` (`check`/`off`), **Verificar atualizações** chama
`updates.check` com `force=true` e **Instalar atualização** aparece quando há versão nova. O
install grava `gui-was-open`, inicia `podstack update --install --runner` e fecha a GUI; o runner
relança `podstack-gui --relaunch` ao final e a GUI lê `state.json` para mostrar o resultado. Não
existe aba **Updates**: canal, feed e chave pública são internos do app (schema/CLI), conforme
`docs/engineering/settings.md` §2.9.

### 7.1 Logs do app

`SystemLogsDialog.qml` (atalho na sidebar **Logs**) lê os 7 dias via `Backend::loadSystemLogs` com
filtro de nível/componente, **Atualizar**, **Exportar** (`0600`), **Abrir pasta** e **Limpar** com
confirmação; mostra erro/truncamento e “Exportar diagnóstico” (report JSON). A leitura roda em
worker (`QtConcurrent`), com follow em tempo real, e o CLI equivalente é `podstack system logs`;
`qmllint`/i18n final permanecem pendentes (T-LOG-03).

O rodapé mantém **Executar configuração** (reabre o setup) e **Fechar**. Reset por chave usa o
botão da linha; o reset total fica na CLI (`podstack config reset --all --yes`) e preserva
`setup.*`. O visual usa `Theme.qml` (superfícies, tipografia e espaçamento padrão).

---

## 8. Onboarding / setup

Janela separada, aberta no primeiro uso, por `podstack setup` ou Settings → “Executar configuração novamente”.

1. **Boas-vindas**: o que é o PodStack, o que será feito; nada é alterado.
2. **Diagnóstico**: checks read-only de Docker, Podman, QEMU/KVM, `/dev/kvm`, virtiofsd, systemd de usuário, SQLite, Caddy e k3s.
3. **Podman**: instalar/atualizar e ativar `podman.socket` rootless; **o Docker não é removido por padrão**. A remoção é uma ação separada, opt-in, com confirmação e aviso de perda.
4. **QEMU/KVM**: instalar QEMU, OVMF, virtiofsd e libvirt opcional; sem `/dev/kvm`, avisar e permitir TCG.
5. **Componentes**: apenas Podman, systemd de usuário e SQLite são obrigatórios para abrir o app; QEMU/OVMF/virtiofsd são avisos (necessários só para machines), Caddy e k3s opcionais (k3s desmarcado).
6. **Validação**: checklist final; obrigatórios vs. avisos; "Continuar mesmo assim" grava `showOnboarding=false` e abre a Main com o aviso de configuração pendente.
7. **Pronto**: resumo e abertura do app.

- Pode ser pulado; reexecutável em Settings → Setup.
- O setup nunca executa `sudo`/shell na GUI; ações privilegiadas passam pelo helper allowlisted.
- Detecção é read-only; toda alteração exige consentimento.
- Docker e Podman coexistem (sockets diferentes); o PodStack usa Podman.

**Implementação:** `SetupWindow.qml` é um **overlay modal dentro da MainWindow** (painel
1020×680 limitado à janela), com `SetupRail.qml` (rail das 7 etapas) e `SetupCheckRow.qml`.
Enquanto `setup.completed=false`, o overlay cobre o app e o conteúdo fica desabilitado; não há
“abrir mesmo assim”. O X só aparece ao reconfigurar um setup já concluído, e o botão
**Executar configuração novamente** em Settings reabre o overlay. A conclusão só é liberada
quando os checks obrigatórios estão `ok`. O painel de progresso/log desaparece no sucesso;
em falha, permanece para diagnóstico com um X no canto superior direito, e o X não aparece
enquanto o job está rodando.

---

## 9. Tray / menu bar

- Ícone com status (normal/atenção/erro).
- Menu:
  - Abrir PodStack
  - Containers → submenu por projeto (start/stop/restart/logs)
  - Machines → submenu (start/stop/ssh)
  - Kubernetes → contexto/start/stop
  - Activity Monitor
  - Settings
  - Sair
- Clique simples abre a janela; clique do meio abre Activity Monitor.
- "Manter rodando ao fechar" configurável.

**Implementação (2026-11-08):** `TrayController` usa `QSystemTrayIcon` + `QMenu` (SNI via
DBusMenu no Wayland/Noctalia). O menu entrega **Abrir PodStack**, **Containers** (agrupado por
projeto Compose, com iniciar/parar/reiniciar/logs — abre o modal na aba Logs — e abrir),
**Activity Monitor**, **Configurações**
e **Sair**. O ícone reflete normal/atenção (setup pendente ou container unhealthy)/erro (daemon
indisponível); fechar a janela esconde para a bandeja; a segunda instância foca a primeira; e o
`SetupWindow` nunca é escondido para o tray. Pendentes: submenus de Machines/Kubernetes (M4/M5) e
“Verificar atualizações” (T7-06).

---

## 10. Design tokens

Fonte da verdade: `src/gui/qml/ds/Theme.qml`. `src/gui/app/AppPalette.{h,cpp}` espelha os
mesmos valores em `QPalette` para as superfícies desenhadas pelo Qt — decoração da janela,
dock do terminal, menus, diálogos nativos e o *clear color* do `QQuickWidget`. Sem essa
paleta o Qt seguia o tema do desktop e a decoração aparecia como moldura clara em volta de
uma janela escura. O estilo do app é `Fusion` (widgets) e `Basic` (Qt Quick Controls), para
não depender do estilo do desktop.

### 10.1 Cores (dark)

| Token | Valor | Uso |
|---|---|---|
| `bg.base` | `#0F1115` | fundo da janela |
| `bg.surface` | `#161A21` | cards/painéis |
| `bg.elevated` | `#1D232C` | diálogos/hover |
| `border.subtle` | `#2A313C` | divisórias |
| `text.primary` | `#E6EAF0` | texto |
| `text.secondary` | `#9AA4B2` | metadados |
| `accent` | `#6366F1` | ações primárias, links, foco |
| `accent.strong` | `#3730A3` | marca, botões preenchidos, seleção |
| `accent.soft` | `#A5B4FC` | hover suave, detalhes |
| `accent.cyan` | `#22D3EE` | "ativo/rodando", destaque de marca |
| `success` | `#3FB950` | running/ok |
| `warning` | `#D29922` | atenção |
| `danger` | `#F85149` | erro/parado |
| `info` | `#58A6FF` | links |

> Paleta de marca, logo e regras de uso: [`branding.md`](branding.md). O ciano não deve ser usado como texto pequeno sobre fundo claro.

- **Seleção:** fundo `accent.soft` + texto normal; sem barra vertical ou outline de acento.

### 10.2 Cores (light)

`bg.base #F6F8FA`, `bg.surface #FFFFFF`, `border #D0D7DE`, `text.primary #1F2328`, `text.secondary #57606A`. Acento `#3730A3` (texto/botão) e `#6366F1` (hover); sucesso/atenção/erro com contraste AA. Cyan `#22D3EE` apenas como indicador gráfico, nunca texto.

### 10.3 Tipografia

- UI: `Inter`/`Noto Sans` (fallback system-ui), 13 px base, 1.45 line-height.
- Monoespaçada: `JetBrains Mono`/`Noto Sans Mono`, 11 px (terminal/logs).
- Escala: 10.5, 11, 12, 13, 15, 19, 23, 24 px.
- **Piso de legibilidade:** 11 px para metadados; 10.5 px só para rótulos decorativos; nunca usar 9–10 px para informação necessária.
- Títulos: 650–700 com letter-spacing -0.02 a -0.03em; labels em caixa alta com +0.08em.
- Respeitar escala do sistema (não fixar px absolutos no QML; usar `pointSize`/`fontMetrics`).

### 10.4 Espaçamento e raio

- Grid 4 px: 4, 8, 12, 16, 24, 32.
- Raio: 6 px (controles), 10 px (cards), 14 px (diálogos).
- Sombras discretas; sem glassmorphism.

### 10.5 Ícones

- Conjunto próprio (SVG 16/20/24 px), traço 1.5.
- Ícones de distro originais/simples (círculo + letra) para evitar marcas.
- Status sempre com forma + cor.
- Marca: **cápsula** (principal) e **camadas** (secundária); em 16–24 px usar a cápsula compacta; **não** usar o monograma P. Ver [`branding.md`](branding.md).

---

## 11. Componentes QML

## 11. Componentes QML

```
src/gui/qml/
├── Main.qml                 # shell, atalhos, overlays; módulo PodStack
├── ds/                      # PodStack.Design (não importa Pages/Features)
│   ├── Theme.qml            # singleton de tokens
│   ├── primitives/          # AppButton, AppMenu, FocusRing, AppModal, AppInput,
│   │                        # AppCheck, AppSelect, AppTabs, AppConfirmDialog,
│   │                        # AppToast, AppSpinner, AppSearchField...
│   └── patterns/            # AppViewHeader, AppFooter, AppNavItem, AppSettingsRow,
│                            # AppCatalogList, AppInspector, AppLogView, AppFileList,
│                            # AppErrorBanner, AppScreenState, SelectionState
├── pages/                   # PodStack.Pages (consome só PodStack.Design)
│   ├── containers/          # ContainersPage + detail/ContainerDetail
│   ├── images/ volumes/ networks/ pods/
│   ├── machines/            # MachinesPage, MachineInspector, MachineFilesView
│   ├── compose/ builds/ kubernetes/
├── features/                # PodStack.Features
│   ├── setup/               # SetupWindow, SetupRail, SetupCheckRow
│   ├── system-logs/         # SystemLogsDialog
│   ├── activity/            # ActivityMonitorWindow
│   └── palette/             # CommandPalette (Ctrl+K)
└── shell/                   # reservado ao shell do app
```

- Módulos: `PodStack.Design`, `PodStack.Pages`, `PodStack.Features`; o módulo
  `PodStack` reexporta os três (`IMPORTS` no CMake).
- `ds/` é agnóstico de domínio; páginas não usam `Button`/`Dialog`/
  `ComboBox`/`TextField` nativos (verificado por
  `scripts/check-qml-boundaries.sh --strict`).
- Tokens só via `Theme.*`; todo controle expõe `Accessible.name`; textos em
  `qsTr()`.
- `qt_add_qml_module` por módulo; `qmllint` e `tests/qml` (QUICK_TEST_MAIN)
  no contrato do design system.


- `qt_add_qml_module`; `qmllint` no CI.
- Modelos C++ expostos via `Q_PROPERTY`/`Q_INVOKABLE`; QML só apresentação.
- `QQmlApplicationEngine` com `setDesktopFileName("dev.podstack.PodStack")`.

---

## 12. Atalhos

| Atalho | Ação | Status |
|---|---|---|
| `Ctrl+N` | novo (contexto da seção) | ✅ implementado (novo container) |
| `Ctrl+Shift+N` | nova janela | não aplicável (janela única) |
| `Ctrl+T` | nova aba | não aplicável (abas de terminal abertas por ação) |
| `Ctrl+W` | fechar aba | não aplicável (conflita com o shell nos terminais) |
| `Ctrl+,` | Settings | ✅ implementado |
| `Ctrl+B` | alternar sidebar | ✅ implementado |
| `Ctrl+Shift+B` | alternar inspector | não aplicável (inspector é por página) |
| `Ctrl+F` | buscar na seção | ✅ implementado (Containers) |
| `Ctrl+K` | paleta de comandos | ✅ implementado (todos os comandos e seções) |
| `Ctrl+Shift+F` | busca global | substituído pela paleta (`Ctrl+K`) |
| `F5` | atualizar | ✅ implementado |
| `Delete` | remover com confirmação | planejado (exige diálogo consistente) |
| `Ctrl+Delete` | remover sem confirmação (se permitido) | planejado |
| `Ctrl+Enter` | iniciar/parar selecionado | ✅ implementado (Containers) |
| `Ctrl+Shift+L` | abrir logs | ✅ implementado (Containers) |
| `Ctrl+Shift+T` | abrir terminal | ✅ implementado (Containers) |
| `Esc` | desselecionar/fechar | ✅ lista do catálogo/Containers; overlays já fecham |
| `Ctrl+Q` | sair | ✅ implementado |

Atalhos configuráveis (P2); conflitos com o desktop são resolvidos pelo usuário.

### 12.1 Acessibilidade e teclado

- As listas do catálogo (`CatalogList.qml`) e de Containers participam do Tab (`activeFocusOnTab`) e respondem a setas, Enter e Esc; o clique devolve o foco ao `ListView`.
- Controles principais expõem `Accessible.name`/`Accessible.role` (busca, itens, listas e cabeçalhos); o detalhe/props seguem como pendência da auditoria WCAG (TX-14).
- Foco por teclado é visível em todos os controles: `AppButton`, `AppNavItem`, `AppTabs`,
  `AppCheck` desenham o anel de `FocusRing` (2 px accent), com o mesmo tratamento de `AppInput`.
- Botões só de ícone usam a ação como nome acessível (`tooltip`), nunca o nome do arquivo do
  ícone; segmentos de `AppTabs` expõem `Accessible.checked`.

---

## 13. Acessibilidade

- Todos os controles com `Accessible.name`/`description`.
- Ordem de tab lógica; foco visível (outline 2 px accent).
- Contraste AA em ambos os temas.
- Suporte a leitor de tela (AT-SPI); status anunciado.
- `prefers-reduced-motion` respeitado (sem animações longas).
- Zoom 100–200% sem quebra; layout reflui.
