# Changelog

Todas as mudanças relevantes deste projeto são documentadas neste arquivo.

O formato segue [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/) e o
versionamento segue [SemVer](https://semver.org/lang/pt-BR/).

## [0.1.8] - 2026-12-05

### Adicionado

- **Containers agrupados por projeto:** a lista mostra um cabeçalho por projeto Compose (recolhível
  por clique ou pelas setas esquerda/direita) e um filtro **Projeto** com os projetos disponíveis,
  inclusive os que estão parados; containers sem projeto ficam no grupo “Sem projeto”. O cabeçalho
  concentra as ações do grupo — iniciar/parar, reiniciar e remover o projeto inteiro (com
  confirmação, mostrando progresso no cabeçalho e em cada container enquanto o lote roda) —, que
  substituem os botões de lote da seleção no topo da lista.
- **Logs e Stats no inspetor:** o card lateral do container ganhou os botões **Logs** e **Stats**,
  que abrem o detalhe expandido já na aba certa. A aba **Stats** (nova) empilha os quatro gráficos
  de CPU, RAM, rede ↓/↑ e disco R/W, um abaixo do outro.
- **Idioma único e acessibilidade:** as strings visíveis passam a ser só pt-BR (Iniciar/Parar/
  Reiniciar, Imagens/Redes/Máquinas/Configurações, rótulos de campo em caixa de frase), os estados
  do engine são traduzidos com o valor cru no tooltip e no Inspect, o contraste dos dois temas chega
  a AA (`textTertiary` 4.75:1; índigo do botão primário com texto branco 4.99:1), botões, abas e
  checks ganham anel de foco visível e o nome acessível de um botão de ícone vem da ação. Em
  Machines, iniciar/parar, SSH e expandir ficam expostos e o resto vai para um menu; o
  **CommandPalette** (`Ctrl+K`) nomeia comandos, atalhos e seções.
- **Catálogo en-US completo:** o `.ts` tinha 22% das strings traduzidas e o `.qm` commitado estava
  defasado; agora são 1044 entradas, sem pendências, com pt-BR como língua-fonte.

### Alterado

- **Containers: as ações saíram da linha.** Iniciar/parar e reiniciar por container ficam no
  cabeçalho do inspetor (além das ações do projeto, no cabeçalho do grupo); a linha mostra só
  estado, imagem, portas e idade, com o spinner quando há ação do grupo em andamento.
- **Site:** a landing troca o kit de cards por uma ficha técnica (recursos em lista com fio, uma
  ação primária por viewport) e o comando de download passa a quebrar linha em vez de rolar na
  horizontal.
- **Logs do helper só sob demanda:** `GetLogs` é `auth_admin` no polkit, então `system logs` (CLI e
  GUI) busca os logs root apenas com o componente `helper`/`package` selecionado. Antes a leitura
  padrão podia abrir um prompt de admin — ou esperar o timeout, sem agente — só para juntar logs.

### Corrigido

- **Superfícies do Qt seguem o tema do app:** decoração da janela, dock do terminal, menus e
  diálogos nativos usavam a paleta clara do desktop, e o `QQuickWidget` aparecia com moldura branca
  numa janela escura. A `QPalette` passa a espelhar os tokens (claro e escuro), o tema é resolvido
  antes do `show()` e o estilo é Fusion.
- **Logs do helper não apareciam em `podstack system logs` nem em `podstack report
  --include-logs`:** GUI, CLI e o relatório chamavam `GetLogs` sem o `jobId`, e o D-Bus casa a
  assinatura exata — a chamada não chegava ao método. Pior, o daemon anexa o PID do cliente no fim
  da lista, então o relatório mandava o PID no lugar do `jobId`, pedia autorização de admin no
  polkit e falhava com "jobId inválido". Agora a chamada passa `jobId` vazio (todos os jobs do uid),
  como descrito em `docs/engineering/security.md`, e os logs do helper voltam a aparecer.

## [0.1.7] - 2026-11-18

### Corrigido

- **Setup não instalava componentes por "Autorização negada pelo polkit":** o helper pedia
  autorização para o PID do `podstackd`, que roda em `user@<uid>.service`, fora da sessão
  gráfica. O polkit não encontra agente de autenticação a partir de um processo sem sessão, então
  a primeira tentativa voltava "negada" e as seguintes "cancelada" — sem nunca abrir o diálogo de
  senha. Instalar o Caddy (ou Podman/QEMU) pelo assistente falhava sempre, inclusive no desktop.
  Agora o daemon repassa ao helper o **PID do cliente** (GUI/CLI), obtido por `SO_PEERCRED` no
  socket de controle, e o polkit autoriza a sessão de quem pediu a ação. O helper só aceita o PID
  informado se o UID real em `/proc/<pid>/status` for o do remetente D-Bus, e **falha fechada**
  quando é de outro usuário (não tenta autorizar a sessão alheia). Corrige de uma vez setup,
  firewall (`OpenPorts`/`ClosePorts`), CA, DNS e logs de update, que sofriam do mesmo problema.
  A assinatura D-Bus dos métodos que autorizam ganhou um `callerPid` opcional no fim, então
  chamadas de dentro da sessão (GUI/CLI lendo logs) continuam válidas sem alteração.
- **Painel de progresso do setup não mostrava o estado do job:** `SetupJobPanel.qml` chamava
  `control.statusLabel(...)`, mas o id do componente é `root`. O `ReferenceError` se repetia a
  cada atualização (59 vezes em 12 s no relatório de diagnóstico) e o texto ficava vazio.

## [0.1.6] - 2026-11-18

### Corrigido

- **Instalação do DEB falhava no `postinst` (0.1.5):** todos os scriptlets usavam
  `systemctl --machine user@UID.service --user`, sintaxe que o systemd não aceita — `--machine`
  só entende `[usuário]@[.host|container]`, então o comando saía com código 1 sempre. O
  `postinst` interpretava isso como máscara persistente e terminava em erro, deixando o pacote
  meio-configurado e **sem iniciar o `podstack.socket`** (a GUI abria com "podstackd
  desconectado"). Agora os scriptlets do DEB e do RPM usam `--machine UID@.host`, e um `unmask`
  inacessível vira aviso em vez de erro do gerenciador de pacotes — só o helper pode derrubar a
  transação.
- **Teste de scriptlets aceitava a sintaxe inválida:** o `systemctl` falso do teste parseava
  `user@UID.service`, por isso o CI ficou verde com o bug. O fake agora rejeita qualquer
  `--machine` fora do formato real, e há caso de regressão para o `unmask` inacessível.
- **Recuperação da máscara runtime no cliente:** se o upgrade deixar o `podstack.socket`
  mascarado, `DaemonBootstrap` remove a máscara (`--runtime`, sem tocar na máscara persistente
  do usuário) antes de desistir, tanto no `ensureRunning` quanto no botão **Reiniciar daemon**.

### Incluído da branch de correções

- **Engine e setup:** `engine.autoStart` passou a ter efeito (o daemon ativa o `podman.socket`
  rootless), o daemon aceita RPC antes do ping/reconcile, o helper é distro-aware
  (`dpkg-query`/`apt-get` no Debian), o setup deixa de exigir QEMU/Caddy para concluir e o
  Compose detecta o provider instalado.
- **Concorrência:** pools de threads isolados (`rpcPool`/`backgroundPool`), `buildId` sob lock,
  `Config::fileMutex`, port-forward de k8s cancelado no disconnect e backpressure nos refreshes.
- **Machines e firewall:** unit do daemon sem `ProtectHome`/`PrivateTmp` (corrige a escrita em
  `~/.ssh` e os shares do virtiofsd), regras de firewall persistentes e fechadas na remoção do
  container, CA local nos dois anchors (`/etc/pki` e `/usr/local/share`).

## [0.1.5] - 2026-11-15

### Corrigido

- **Lista de containers vazia:** a página não recebia os itens porque o
  `containersChanged` do `Backend` foi perdido no refactor dos controllers. Agora a
  lista é entregue, mantém o último retrato em falha transitória e distingue
  *carregando*, *vazio* e *daemon inacessível*.
- **Daemon zumbi:** as subscriptions (eventos, logs, stats) são canceladas quando o
  cliente desconecta e no shutdown. Antes, cada GUI fechada deixava um thread preso no
  stream do Podman, o `SIGTERM` ficava pendurado e o socket continuava aceitando
  conexões sem responder.
- **Diagnóstico do socket:** o bootstrap e o `podstack doctor` exigem resposta real do
  daemon (`system.hello`), não apenas conexão; o remédio passa a ser
  `systemctl --user restart podstack.service` (o `start` não resolve um processo travado).
- **Aviso de versão:** a GUI compara `system.hello` com a própria versão e avisa quando
  GUI e daemon divergem (antes a lista ficava vazia sem explicação).

### Adicionado

- **Criação conforme a spec:** validação de nome (RFC 1123 + conflito com sugestão),
  portas 1–65535 e sem repetição, mounts existentes/sem `..` e imagem obrigatoriamente
  local — com oferta de **Baixar imagem** e nova tentativa automática no diálogo.
- **Campos novos no "Novo container":** `read-only`, restart policy, CPUs, memória (MB),
  rede, labels, além de `remover ao parar`, init e privileged. O diálogo não fecha em
  erro, mostra a causa nele e seleciona o container criado ao concluir.
- **Volumes por vírgula** no diálogo (antes só quebra de linha) e `[:ro]`.
- **Métodos documentados que faltavam:** `containers.get`, `containers.top`,
  `containers.changes`, `containers.export` e `containers.commit`; `containers.list`
  passa a honrar `filter`, `limit` e `offset`.
- **Listagem:** ID curto, idade e projeto Compose na linha e no inspector; busca por ID.
- **Remoção em lote** com confirmação e `force` (antes removia sem perguntar e falhava
  em containers em execução).
- **Site: landing page na raiz.** `web/index.html` deixou de ser a visão geral da
  documentação e passou a apresentar o produto, com capturas reais da GUI, aviso de que
  o app está em desenvolvimento e botões de download do RPM/DEB da última release
  (resolvidos pela API do GitHub, com fallback para `/releases/latest`). A documentação
  passou a entrar por `web/docs.html`, e o gerador do site ficou responsável apenas pelas
  páginas de documentação.

## [0.1.4] - 2026-11-13

### Adicionado

- **Update assistido:** `podstack update --install` com manifesto assinado, cache, staging
  root-owned, helper allowlisted, unidade transiente e estado retomável (`--resume`/`--clear-state`);
  scripts Debian/RPM que encerram GUI/daemon/helper antigos antes do unpack e reiniciam o helper.
- **Logs de debug:** logs JSON Lines por processo em `~/.local/state/podstack/logs/` com rotação
  diária/por tamanho, retenção de 7 dias, `advanced.logLevel` em runtime e redaction incondicional.
- **Logs root e diagnóstico:** `/var/log/podstack/jobs/<uid>/<jobId>.jsonl`, `GetLogs` escopado ao
  uid, `podstack system logs` e página **Logs** na GUI; `system.report --include-logs` com caps de
  10.000 linhas/componente e 5 MB.
- **Machines fora do cgroup:** QEMU/virtiofsd em scopes `systemd-run --user --scope`.
- **Ativação automática do daemon:** a instalação habilita **e inicia** o `podstack.socket` para os
  usuários com sessão aberta; `RpcClient`, `RpcStream` e `StreamClient` reativam o socket na
  primeira conexão (`DaemonBootstrap`), `podstack doctor` checa o socket no cliente e a GUI oferece
  o botão **Ativar serviço** no banner de erro.

### Corrigido

- Instalação e upgrade deixam de exigir `systemctl --user daemon-reload` + `start` manual: o socket
  volta ativo ao fim do `%post`/`%posttrans`/`postinst` (e nos abortos do DEB), e a instalação sem
  sessão detectável não falha — o socket ativa no próximo login.
- Upgrade com o app aberto não deixa GUI/daemon/helper antigos ativos; o socket não reativa o
  daemon antigo durante o unpack.
- `KillMode=process` e `ProtectHome=read-only` no helper mantêm machines/artefatos acessíveis sem
  criar uma segunda fronteira root.

### Alterado

- **Portas padrão do proxy:** `network.httpPort`/`network.httpsPort` passam de `8080`/`8443` para
  `18080`/`18443`, fora da faixa efêmera do kernel, evitando colisões com serviços comuns de
  desenvolvimento. Configs do schema 1 com os valores antigos são migradas automaticamente para os
  novos defaults (`schemaVersion` 2); valores customizados são preservados.

## [0.1.3] - 2026-11-12

Release de correção do setup no Ubuntu.

### Corrigido

- **OVMF no Ubuntu:** o check do setup e a criação de machines reconhecem
  `/usr/share/OVMF/OVMF_CODE_4M.fd` e `OVMF_VARS_4M.fd`, além dos caminhos do
  Fedora; instalar `ovmf` manualmente deixa de ser ignorado.
- **Instalação de QEMU/OVMF:** o setup escolhe os nomes de pacote pelo
  gerenciador da distro — `ovmf`, `qemu-system-x86`, `qemu-system-arm`,
  `qemu-utils` e `qemu-efi-aarch64` no apt; `edk2-ovmf` etc. no dnf — e a
  allowlist do helper cobre os dois conjuntos.
- **Feedback de erro:** quando o helper falha ao instalar um pacote, a mensagem
  retornada (por exemplo, `Unable to locate package`) aparece no painel de log e
  no rodapé do setup, em vez de o job parecer ter terminado sem efeito.
- **`MachineManager`:** a auto-detecção de OVMF usa a primeira combinação
  code/vars existente, em vez de assumir apenas o caminho do Fedora.

### Alterado

- Site (`web/`) e documentação atualizados para a 0.1.3 e para os caminhos e
  pacotes do Ubuntu.

## [0.1.2] - 2026-11-12

Release de compatibilidade do pacote `.deb` com Ubuntu 24.04 LTS e versões
posteriores.

### Corrigido

- **Qt 6.4 (Ubuntu 24.04):** removido o requisito de Qt 6.10; o código usa
  fallbacks para APIs introduzidas no Qt 6.5 (`Qt.styleHints.colorScheme`,
  `QQuickWidget::loadFromModule`, `QTimeZone::UTC`) e o QML deixou de usar
  `MultiEffect` e cantos individuais de `Rectangle`.
- **QTermWidget:** o Ubuntu 24.04/25.10 não empacota `qtermwidget6`; a versão
  2.0.0 foi vendorizada em `third_party/qtermwidget`, compilada como
  biblioteca estática e vinculada ao `podstack-gui` (sem dependência de
  `libqtermwidget6.so.2` em runtime).
- **Pacote `.deb`:** dependências corrigidas para os nomes `t64` do Ubuntu
  24.04, inclusão dos módulos QML e do plugin de plataforma Qt, `strip` dos
  binários (30 MB → 2,5 MB) e `libcurl3t64-gnutls` declarada para CLI/helper.
- **Pipeline:** o DEB passou a ser construído em Ubuntu 24.04 (Qt 6.4) e o RPM
  continua em Fedora 44; a publicação baixa os dois artefatos antes de gerar
  `SHA256SUMS`, SBOM e manifesto.
- **Podman:** o `.deb` aceita Podman ≥ 4.9 (o do Ubuntu 24.04); Podman ≥ 5.8
  segue recomendado e é o requisito do RPM/Fedora.

## [0.1.1] - 2026-11-12

Release de correção da instalação e do daemon.

### Corrigido

- RPM: o `podstack-helper` deixa de ser um subpacote e passa a fazer parte do
  `podstack`; o pacote antigo é obsoleto no upgrade e o serviço é habilitado e
  iniciado no `%post`. O `.deb` também habilita/desabilita o helper no
  `postinst`/`prerm` e declara `polkitd`.
- systemd: o `podstackd` usa o fd entregue pelo socket unit (`LISTEN_FDS`) em
  vez de remover e recriar o socket; a unit cria os diretórios com
  `StateDirectory`/`CacheDirectory`/`ConfigurationDirectory`, evitando
  `226/NAMESPACE` no primeiro start.
- Sandbox do daemon: removidos `NoNewPrivileges` e `SystemCallFilter`, que
  impediam a transição SELinux para `container_runtime_t` e bloqueavam
  `fsopen` no Podman filho (gerava avisos do setroubleshoot). As famílias de
  socket incluem `AF_NETLINK`/`AF_PACKET`.
- Cliente: ao falhar a primeira conexão, tenta `systemctl --user
  daemon-reload` + `start podstack.socket` antes de mostrar o erro.

## [0.1.0] - 2026-11-11

Primeira release do PodStack, alternativa Linux ao OrbStack sobre o Podman Engine
nativo, com GUI Qt 6/QML, CLI `podstack` e daemon de usuário `podstackd`.

### Adicionado

**Containers**

- Ciclo de vida completo (create, start, stop, restart, pause, kill, rename,
  duplicate, remove), ações em lote, confirmações e filtros.
- Logs com follow, busca, timestamps e reconexão; terminal integrado com
  QTermWidget e sessão externa opcional; estatísticas de CPU, memória, rede e
  disco; navegação e transferência de arquivos; inspect; healthcheck; rootful
  opt-in; checkpoint/restore via CRIU quando o runtime suporta.

**Imagens, volumes, redes e pods**

- Pull/push/tag/untag, remove/prune, histórico e digest de imagens, inclusive
  pull por plataforma.
- CRUD de volumes e redes, clone, export/import `.tar.zst` e import do host.
- Pods do Podman no grupo Engine e resumo de uso em `system.df`.

**Compose, builds e eventos**

- Agrupamento de projetos Compose, up/down/restart, logs por serviço e abertura
  do YAML/diretório.
- Builds via Libpod com steps, cache, histórico em SQLite e manifest list
  multi-plataforma.
- Eventos globais do Podman refletidos na UI e em notificações.

**Machines (QEMU/KVM)**

- Criação com cloud-init para Ubuntu, Debian, Fedora, Arch, Alpine e outras,
  cache de imagens com checksum e ciclo de vida com reconciliação de órfãos.
- SSH com chave por machine, bloco gerenciado em `~/.ssh/config`, arquivos
  (list/download/upload), virtiofs, CPU/memória/disco com restart, port
  forwarding, agent forwarding e modo isolado.
- Export/import `.tar.zst`, clone, rename e machine default; snapshots;
  console serial; USB passthrough; portas seriais; áudio PipeWire; X11
  forwarding.

**Kubernetes (k3s)**

- Cluster k3s em VM dedicada com instalação, enable/disable/reset idempotentes.
- Kubeconfig isolado e contexto explícito; Pods/Services com refresh, logs por
  container, delete e port-forward de Pod/Service; TLS SANs e exposição LAN.

**Domínios e HTTPS**

- Proxy `*.localhost` em loopback com detecção automática de porta e página de
  índice; labels `dev.podstack.domains`, `http-port`, `https-port` e opt-out da
  CA.
- DNS userspace em `127.0.0.1:5353` para `*.podstack.local`, socket activation
  de :80/:443 e Caddy com CA interna e HTTPS on-demand.
- Confiança/remoção da CA local via helper com fingerprint SHA-256 e exposição
  LAN opt-in.

**Desktop**

- Bandeja SNI com menu de containers por projeto, submenus de Machines e
  Kubernetes, Activity Monitor e fechar-para-bandeja.
- Settings com 86 chaves, validação central, tema claro/escuro reativo, escala
  de fonte e reinício sinalizado quando necessário.
- Notificações de falha, OOM, unhealthy, update e disco baixo com cooldown;
  restauração de geometria, seção e abas; atalhos de teclado e navegação.
- Updates assinados (Ed25519/minisign), canais `stable`/`beta`,
  `podstack update --check` (exit 3 quando há versão nova) e report redigido.

**Setup e onboarding**

- Janela de setup em 7 etapas, reexecutável, com diagnóstico read-only,
  instalação/atualização de Podman, coexistência com Docker e remoção opt-in
  confirmada.
- `podstack-helper` com polkit e API allowlisted, sem shell nem `Exec`.

**CLI e empacotamento**

- CLI para containers (listagem, inspect, exec, pause/kill e checkpoint/restore),
  catálogo, Compose, builds, machines, kube, proxy, settings, report, update e setup;
  saída humana/JSON e exit codes estáveis cobertos por golden tests.
- Pacotes RPM (primário) e DEB, Flatpak como cliente do daemon/helper no host,
  AppStream/metainfo, ícones e units systemd.
- Módulo SELinux mínimo para o helper e o diretório de runtime.

**Internacionalização**

- UI principal traduzida para en-US (158 strings), com pt-BR como padrão e
  troca por `app.language` com reinício.

### Alterado

- Versão 0.1.0 unificada em `CMakeLists.txt`, spec RPM e metainfo AppStream.
- `scripts/build-deb.sh` passou a gerar o controle binário próprio, sem
  `${shlibs:Depends}`, com alvo Debian 12/Ubuntu 24.04 validado por
  `dpkg-deb`.
- O build RPM compila o módulo SELinux e, quando o secret existe, embute
  `PODSTACK_UPDATE_PUBLIC_KEY` via define.
- CI ganhou `appstreamcli validate`; release ganhou pipelines de RPM/DEB,
  checksums, SBOM e manifesto de updates.

### Corrigido

- Settings: carregamento das chaves com a categoria traduzida, select que
  perdia o valor ao reabrir, aplicação de terminal/logs/machines e chaves sem
  efeito ocultadas.
- Machines: restart de áudio/serial/USB sem esperar ACPI e shutdown seguro.
- Machines: criação prepara áudio e X11 nas distros Debian, Fedora e Ubuntu
  (kernel genérico no Debian, `kernel-modules`/módulos de som no Fedora,
  `xauth`/`x11-apps`/`xdg-utils`, grupo `audio`, linger e PipeWire/PulseAudio).
- Machines/Ubuntu: `~/.ssh/environment` com `XAUTHORITY` +
  `PermitUserEnvironment yes`, necessário para o Firefox snap enxergar o
  cookie X11 fora do `HOME` redirecionado.
- SSH: `known_hosts` isolado por machine, evitando falha de host key quando a
  porta SSH é reutilizada por outra VM.
- Terminal: copiar/colar e menu de contexto.
- Setup: texto esclarece que o k3s roda em VM, não no host.
- Correções acumuladas de inicialização do daemon, inspector e virtiofsd.

### Segurança

- Socket de controle com diretório `0700`, socket `0600` e validação por
  `SO_PEERCRED`.
- Helper privilegiado apenas com métodos allowlisted e autorização polkit;
  nenhum shell ou comando arbitrário.
- Redaction de tokens, senhas, chaves e `Authorization` em logs e reports;
  proteção contra path traversal em arquivos e archives.
- Instalação/remoção idempotente de CA e DNS; assinatura de update inválida é
  rejeitada.
- Release com `SHA256SUMS`, assinatura GPG opcional de RPM/checksums, SBOM
  CycloneDX e assinatura minisign opcional do manifesto de updates.

### Limitações conhecidas

- O stack Supabase (T3-09) não foi entregue.
- Mounts de host em machines (T4-07) existem na GUI e no RPC, mas
  `machine create` não tem flags de mount no CLI.
- O roteamento de domínios customizados via Compose (T6-08) não está
  disponível; labels e montagem da CA em containers de Compose ficam
  pendentes.
- T5-07 e T5-08 são parciais: não há NodePort/LoadBalancer nativos nem
  `k8s.podstack.local`; a troca de contexto é explícita, não automática por
  projeto.
- Portas não publicadas não podem ser encaminhadas no modo rootless (T6-10).
- O console serial das machines é somente texto; não há VNC nem console
  gráfico.
- `machine export`/`import` e `machine clone` não preservam snapshots internos
  do qcow2.
- No Flatpak, o aplicativo é apenas cliente: `podstackd` e `podstack-helper`
  precisam estar instalados no host.
- A ativação das portas 80/443 via helper existe na API privilegiada, mas não
  é acionada pela GUI/CLI em 0.1.0; o proxy usa `network.httpPort` e
  `network.httpsPort` (8080/8443 por padrão).
- A confiança na CA local e a instalação do drop-in de `*.podstack.local` ainda
  não têm um fluxo pronto na GUI/CLI; use `*.localhost` ou os passos manuais de
  `docs/user/troubleshooting.md`.
- A instalação limpa tem smoke automatizado em container Fedora 44; a validação
  da GUI, do KVM e do polkit reais em máquina limpa ainda é manual.
- A assinatura GPG dos RPMs e a assinatura minisign do manifesto dependem dos
  secrets do repositório; sem eles, a release é publicada sem assinatura e o
  updater retorna `unconfigured`.
- O módulo SELinux é mínimo e não foi validado em modo enforcing.
- A auditoria externa de segurança e a revisão de CVEs do SBOM ainda não foram
  concluídas.
