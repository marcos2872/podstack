# Inventário de funcionalidades — Machines (QEMU/KVM)

**Escopo:** máquinas virtuais Linux via QEMU/KVM, incluindo a VM dedicada do Kubernetes (k3s) na medida em que usa a infraestrutura de machines.  
**Método:** leitura combinada de documentação (`ui-map.md`, `api-rpc.md`, `cli-parity.md`, `architecture.md`, `data-model.md`, `security.md`, `ADR-0003`, `CHANGELOG.md`) e do código em `src/machines`, `src/daemon`, `src/gui`, `src/cli`, `src/k8s` e `tests`.  
**Data de referência:** 2026-12-24.  
**Legenda de complexidade de porte (Qt/C++ → Rust + GPUI):** Baixo (mapeamento direto), Médio (orquestração/processos/parsing/UI), Alto (muitas partes móveis, estado assíncrono, integração com dispositivos/processos externos ou widget complexo).

## 1. Visão geral

### 1.1 Arquitetura das machines

- **Hipervisor:** QEMU/KVM direto, sem libvirt, sem `podman machine` e sem helper privilegiado. Binários `qemu-system-x86_64` ou `qemu-system-aarch64`; aceeleração `kvm` quando `/dev/kvm` é legível/gravável, com fallback `tcg` (lento).
- **Comando QEMU:** montado em `QemuCommand::arguments` (`src/machines/runtime/QemuCommand.cpp`): `-M q35` (amd64) ou `virt` (arm64), `-cpu host` (KVM) ou `max` (TCG), `-smp`, `-m`, `-name podstack:<id>`, `-uuid <id>`, disco `virtio` qcow2 (`cache=writeback,discard=unmap`), seed cloud-init como disco raw somente leitura, `-netdev user,id=net0` com `hostfwd`, `virtio-net-pci`, mounts via `vhost-user-fs-pci`, QMP via Unix socket, console serial em arquivo, `-serial` extras, xHCI + `usb-host`, áudio PipeWire, `-daemonize`, `-pidfile` e pflash OVMF/AAVMF.
- **Controle por QMP:** `QmpClient` (`src/machines/runtime/QmpClient.cpp`) fala JSON NDJSON sobre socket Unix (`qmp.sock`), com handshake `qmp_capabilities`, `query-status`, `system_powerdown` e `quit` (eventos assíncronos são ignorados). O start também é validado pelo QMP antes de a machine ser considerada `running`.
- **Runtime de processos:** `QemuProcessRuntime` inicia o QEMU via `systemd-run --user --scope` (`ProcessScope`), com fallback para `QProcess::startDetached`. Vivo = pidfile válido + `/proc/<pid>/cmdline` contendo exatamente `podstack:<machineId>`; se o pidfile sumir, há varredura de `/proc` do mesmo uid. Stop: `system_powerdown` (60 s), `quit` (5 s), `SIGTERM` (2 s), `SIGKILL` (2 s).
- **virtiofsd:** um processo `virtiofsd` por mount (`VirtiofsdProcess`), iniciado antes do QEMU em scope próprio, com socket `virtiofs-<tag>.sock` no diretório da machine; `--sandbox namespace` para usuário comum, `chroot` se root; `--cache=auto`, `--xattr`, `--readonly` opcional. Falha em qualquer mount desfaz os anteriores.
- **Discos e imagens base:** disco `qcow2` esparso criado por `qemu-img create` com backing file apontando para a imagem cloud em cache. Imagens cloud pinadas por distro (`ubuntu:24.04`, `debian:12`, `fedora:44`), verificadas por checksum SHA-256/SHA-512 e cacheadas em `~/.cache/podstack/images/` com sidecar JSON, lock e `.part`. Apenas `amd64` tem imagens pinadas (o código prevê `arm64`/AAVMF, mas o registry rejeita).
- **cloud-init:** seed ISO9660 `cidata` gerada com libarchive (`CloudInit::writeSeedIso`) contendo `meta-data`, `user-data` e `network-config`; senha opcional vira hash SHA-512 crypt (`crypt_r`); chave SSH pública da machine entra em `ssh_authorized_keys`; script de convidado instala/ajusta X11, áudio e SSH por distro; `user-data` próprio pode substituir o gerado; variáveis de proxy do host entram em `/etc/environment` quando o user-data é padrão.
- **SSH:** chave `ed25519` por machine gerada por `ssh-keygen` (`id_ed25519` 0600), bloco gerenciado idempotente em `~/.ssh/config` com marcadores, `known_hosts` próprio por machine; `machines.ssh` devolve host/porta/usuário/chave/forwardAgent; CLI e GUI abrem `ssh` externo ou embutido (QTermWidget).
- **Firmware:** OVMF (amd64) ou AAVMF (arm64), com candidatos de caminho fixos; `OVMF_VARS.fd` é copiado para o diretório da machine em 0600 e é o pflash gravável.
- **Rede e port forwarding:** rede user-mode do QEMU (slirp) + `hostfwd` por porta (`tcp`/`udp`), bind `127.0.0.1` por padrão ou `0.0.0.0` com `exposeLan`; porta SSH (22/tcp) é gerenciada e preservada; modo isolado usa `restrict=on` e proíbe `exposeLan`. Não há bridge/tap/passt nem abertura automática de firewall.
- **Estado e persistência:** estados `provisioning`, `starting`, `running`, `stopping`, `stopped`, `error`, `deleting`, `deleted`. Cada transição grava `meta.json` (0600, dir 0700) e o índice SQLite (`machines`, `machine_ports`, `machine_mounts`, `machine_serial_ports`, `machine_usb_devices`, `machine_settings`). Na prática o SQLite é a fonte de leitura (ver §5).
- **Camadas:** `MachineManager` concentra o domínio no daemon (`podstackd`); o daemon expõe `machines.*` via JSON-RPC e gera notificações (`machines.delta`, `machines.done`, `machines.console.delta`, `machines.stats.delta`); a GUI usa `MachineController`/`MachineDetailController`/`Backend` e páginas QML; o CLI usa `src/cli/commands/machines.cpp`.
- **Requisitos de sistema:** `/dev/kvm` (opcional, cai para TCG), `qemu-system-x86_64`/`aarch64`, `qemu-img`, `ssh-keygen`, `ssh`, `scp`, `virtiofsd` (só para mounts), OVMF/AAVMF, `systemd --user` (opcional, fallback sem scope), PipeWire (só para áudio), permissão nos devices para USB/serial. Nada exige root; o setup trata QEMU/OVMF/virtiofsd como avisos não bloqueantes.

### 1.2 Telas e componentes de UI
- **Página Machines:** `src/gui/qml/pages/machines/MachinesPage.qml` + `MachineCatalog.qml` (catálogo NOME/DISTRO/ESTADO/SSH, seleção múltipla, lote, split com inspetor).
- **Inspetor lateral:** `MachineInspector.qml` com `InfoTab.qml`, `LogsTab.qml`, `StatsTab.qml`, `InspectorMetricCard.qml`, `InspectorChartBox.qml`.
- **Overlay de detalhe:** `src/gui/windows/MachineDetailDialog.cpp` hospeda o mesmo `MachineInspector` em `QQuickWidget` e habilita abas `Terminal` (`TerminalTab.qml`) e `Files` (`FilesTab.qml` → `MachineFilesView.qml`).
- **Diálogos:** `MachineCreateDialog`, `MachineResourcesDialog`, `MachinePortsDialog`, `MachineSerialDialog`, `MachineUsbDialog`, `MachineSnapshotsDialog`, `MachineCloneDialog`, `MachineRenameDialog`, `MachineExportDialog`, `MachineImportDialog`, `MachineDeleteDialog`.
- **Controladores:** `MachineController` (lista, distros, ciclo de vida, update, portas, serial, USB, áudio, snapshots, create/export/import/clone, ssh, batch) e `MachineDetailController` (logs, console, stats, arquivos).
- **Integrações:** bandeja (`Tray.cpp`, submenu Machines), barra de status (contagem de machines), `SetupWindow`/`SetupManager` (checks e instalação de QEMU), `KubernetesPage` (usa a VM do cluster, sem tela própria de machine), `UiState` (persiste aba escolhida no detalhe).

### 1.3 Arquivos principais

- **Domínio/orquestração:** `src/machines/MachineManager.{h,cpp}`, `src/machines/manager/*`, `src/machines/model/{MachineMeta,MachineStore}.{h,cpp}`.
- **Runtime/operações:** `src/machines/runtime/*`, `src/machines/operations/*`.
- **Provisionamento:** `src/machines/provision/{DistroRegistry,HttpDownloader,CloudImageCache,CloudInit,SshConfig}.{h,cpp}`.
- **Daemon/RPC:** `src/daemon/rpc/handlers/machines.cpp`, `src/daemon/rpc/Internal.cpp` (console), `src/daemon/Daemon.cpp` (dispatch/reconciliação).
- **K8s/GUI/CLI:** `src/k8s/K8sManager.{h,cpp}`, `src/gui/controllers/Machine{Controller,DetailController}.{h,cpp}`, `src/gui/windows/MachineDetailDialog.{h,cpp}`, `src/gui/qml/pages/machines/*.qml`, `src/cli/commands/machines.cpp`.
- **Testes:** `tests/test_machines.cpp` (maior suíte), `test_gui.cpp`, `test_terminal.cpp`, `test_cli.cpp`, `test_rpc.cpp`, `test_tray.cpp`.

### 1.4 Requisitos e dependências externas

- `/dev/kvm` gravável (opcional, fallback TCG); `qemu-system-x86_64`/`aarch64`, `qemu-img` e OVMF/AAVMF (ausência falha create com `PODSTACK_UNSUPPORTED`).
- `virtiofsd` apenas para mounts; OpenSSH (`ssh`, `scp`, `ssh-keygen`) para chave, acesso, arquivos, métricas e k3s.
- `systemd --user` para scopes (fallback direto), PipeWire para áudio, permissões do usuário para USB/serial.
- Acesso HTTPS às imagens cloud e ao instalador k3s (`https://get.k3s.io`).
- Nenhuma dependência de root, polkit ou helper: todas as operações de machines são backend rootless; apenas checks de setup/instalação de pacotes usam o fluxo privilegiado do setup.

## 2. Inventário detalhado por categoria

### 2.1 Ciclo de vida e criação/provisionamento

#### 1. Criação assíncrona de machine (provisionamento)
**O que faz / onde vive:** `machines.create` no daemon valida de forma síncrona e roda o job em `QtConcurrent` (worker pool); emite `machines.delta` (estágios `image`, `disk`, `seed`, `starting`, `running`) e `machines.done`; `machines.cancel` sinaliza cancelamento observado nos checkpoints. GUI: `MachineController::create` + `MachineCreateDialog`; CLI: `machine create DISTRO[:VER] NOME`.
**Camada / complexidade:** Backend (daemon, rootless) · **Alto** — orquestra download, disco, seed, firmware, chave, config SSH, QEMU e progresso/cancelamento em thread de fundo.
**Dependências/riscos:** `qemu-img`, `ssh-keygen`, OVMF, imagem cloud em cache, QEMU, locks e notificações; o job continua mesmo se o cliente desconectar (`cancelOnDisconnect=false`).
**UX:** diálogo modal bloqueia durante a criação, mostra progresso, estágio e erro inline com remediação; permite cancelar.

#### 2. Validação de criação, nomes e limites
**O que faz / onde vive:** `MachineManager::validate` e `normalizeMounts`/`normalizePorts`: nome RFC 1123 (`^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$`, 1..63), CPUs 1..256, memória/disco ≥ 1 GiB, arquitetura `amd64`/`arm64`, distro obrigatória, modo isolado incompatível com mounts/`forwardSshAgent`; validações síncronas no RPC, na GUI e no CLI.
**Camada / complexidade:** Backend · **Baixo** — regras puras e mensagens de erro estáveis.
**Dependências/riscos:** defaults de Config (`machines.*`) aplicados no handler quando o parâmetro é omitido; divergência com validação de Settings (cpus até 1024).
**UX:** erros retornam código `PODSTACK_INVALID_PARAMS` com detalhe e remediação; campo/data inválidos nunca iniciam job.

#### 3. Criação de disco qcow2, firmware e alocação da porta SSH
**O que faz / onde vive:** `createDisk` (`qemu-img create -f qcow2 -F qcow2 -b <cache> <disk> <bytes>`), `resolveFirmware` (localiza OVMF/AAVMF, copia `OVMF_VARS.fd` para o diretório da machine em 0600), `findFreePort` (faixa inicial 32222, até 20 tentativas, ignora portas TCP já usadas por todas as machines e testa bind em `127.0.0.1`); tudo em `src/machines/manager/{provision,lifecycle}.cpp`.
**Camada / complexidade:** Backend · **Médio** — manipula `qemu-img`, firmware e socket probe; portas precisam ser únicas globalmente.
**Dependências/riscos:** `qemu-img` 60 s timeout; OVMF ausente falha o create; `machines.sshPortStart` não é lido de Config (ver §5).
**UX:** porta SSH escolhida automaticamente e exibida no catálogo/Info; erro de firmware traz remediação de pacote.

#### 4. Start / stop / restart
**O que faz / onde vive:** `machines.start|stop|restart` (handler `machineAction`); `MachineManager::start/stop/restart` fazem lock, validam estado, sincronizam SSH config, iniciam virtiofsd/QEMU e persistem estado; stop aceita `force` (vai direto a `quit`/sinal); restart = stop não forçado + start. RPC + CLI `machine start|stop|restart` + GUI/tray.
**Camada / complexidade:** Backend · **Médio** — máquina de estados + QMP/sinais + restart de virtiofsd; coordenar com locks e jobs.
**Dependências/riscos:** QMP, `/proc`, systemd scopes, qualidade do shutdown ACPI (timeout de 60 s); erro persiste `error` e mensagem.
**UX:** botão primário alterna Iniciar/Parar; spinner de ação; estado refletido por badge; erros inline.

#### 5. Remoção de machine e cascata
**O que faz / onde vive:** `machines.delete` → `MachineManager::remove`: para (forçado se pedido), encerra virtiofsd/sockets, valida que o diretório canônico está dentro de `machinesRoot` e não é symlink, remove diretório recursivamente, apaga linha SQLite, remove bloco SSH e limpa `machines.default` se apontava para ela. GUI `MachineDeleteDialog`/confirmação nativa; CLI `machine delete [--force]`.
**Camada / complexidade:** Backend · **Médio** — remoção destrutiva com validação de caminho, falhas parciais e efeitos colaterais em config global.
**Dependências/riscos:** disco/snapshots são perdidos; falha de `stop` sem `force` aborta; erro ao limpar SSH/config apenas vira warning.
**UX:** confirmação explícita informando perda do disco; botão danger no menu.

#### 6. Montagem da linha de comando QEMU
**O que faz / onde vive:** `QemuCommand::arguments` (`src/machines/runtime/QemuCommand.cpp`) valida `QemuSpec` e monta a linha completa (máquina, aceleração, CPU, RAM, discos, rede/hostfwd, virtiofs, QMP, serial, USB, áudio, UEFI, pidfile). Usado pelo runtime e testado isoladamente.
**Camada / complexidade:** Backend · **Médio** — regras de validação extensas e opções dependentes de dispositivo/arquitetura.
**Dependências/riscos:** flags específicas de versão do QEMU; sem shell (vetor de argumentos); qualquer opção nova exige validação correspondente.
**UX:** sem UI direta; erros de montagem aparecem no create/start.

#### 7. Runtime QEMU, cliente QMP e escopos systemd
**O que faz / onde vive:** `QemuProcessRuntime` + `QmpClient` + `ProcessScope` + `VirtiofsdProcess`: lança processos destacados (`systemd-run --user --scope --collect`, fallback direto), valida pidfile/cmdline, espera QMP (5 s), consulta `query-status`, executa stop em cascata e limpa processos/arquivos; cliente QMP NDJSON com timeout e tratamento de eventos/erros.
**Camada / complexidade:** Backend · **Alto** — gerência de processos, sockets Unix, `/proc`, sinais, scopes transientes e timeouts.
**Dependências/riscos:** race conditions de PID/socket, plataforma Linux/systemd, QMP bloqueante em worker thread; erros mapeados para `PODSTACK_TIMEOUT`/`IO_ERROR`.
**UX:** falha de boot indica “verifique o console.log”; startup retorna estado `error` com mensagem.

#### 8. Reconciliação no start do daemon e recuperação de órfaos
**O que faz / onde vive:** `MachineManager::reconcile`, chamado no `Daemon::startBackground`: compara SQLite com processos encontrados em `/proc` (marcador `podstack:<id>`), adota como `running`, corrige `running/starting/stopping` sem processo para `stopped` e encerra órfãos somente do mesmo uid e dentro de `machinesRoot`; também limpa virtiofsd remanescente gerenciado pelo daemon.
**Camada / complexidade:** Backend · **Médio** — varredura de processos e decisões de adoção/limpeza por identidade.
**Dependências/riscos:** processos de outra instalação/teste não podem ser mortos; PID reciclado é descartado por verificação de cmdline; logs de adoção/limpeza.
**UX:** invisível; após reiniciar o daemon as VMs continuam rodando e refletem estado real.

### 2.2 Imagens base e download

#### 9. Registry de distros pinadas (`machines.distros`)
**O que faz / onde vive:** `DistroRegistry` (`src/machines/provision/DistroRegistry.cpp`) lista ubuntu 24.04, debian 12 e fedora 44 com URL HTTPS, checksum SHA-256/SHA-512, tamanho e `cached`; resolve `distro[:versão]`; RPC `machines.distros`; CLI `machine distros [--json]`; GUI carrega via `MachineController::refreshDistros` para o seletor.
**Camada / complexidade:** Backend · **Baixo** — tabela estática + resolução e erros.
**Dependências/riscos:** versões/URLs/checksums fixos no código; só `amd64`; qualquer mudança exige release; cache verificado por sidecar.
**UX:** diálogo de criação popula distro; CLI mostra colunas DISTRO/VERSÃO/ARCH/PADRÃO/CACHE/URL.

#### 10. Download HTTP(S) de imagens cloud
**O que faz / onde vive:** `HttpDownloader::download` com libcurl (`src/machines/provision/HttpDownloader.cpp`): só HTTP/HTTPS, até 5 redirecionamentos, TLS verificado, timeout de conexão 15 s, limite de baixa velocidade, user-agent, callback de progresso/cancelamento, gravação em `.part` com `fsync` e rename atômico, permissão 0600.
**Camada / complexidade:** Backend · **Médio** — integração libcurl com streaming, cancelamento e atomicidade.
**Dependências/riscos:** libcurl e rede externa; falhas de rede/HTTP/checksum viram `PODSTACK_DOWNLOAD_FAILED`; cancelamento remove `.part`.
**UX:** progresso mapeado para 0–70% do estágio `image`.

#### 11. Cache e verificação de imagens cloud
**O que faz / onde vive:** `CloudImageCache` (`src/machines/provision/CloudImageCache.cpp`): nome determinístico por distro/versão/arch/checksum, sidecar `.json` com URL/checksum/algoritmo/tamanho/data, `QLockFile` de 30 s por imagem, validação de tamanho e checksum, hash de imagem existente sem sidecar, reutilização e download condicional; cache em diretório 0700 e arquivos 0600.
**Camada / complexidade:** Backend · **Médio** — verificação criptográfica, lock entre processos e recuperação de cache inconsistente.
**Dependências/riscos:** disco/IO de imagens grandes; locks presos/velhos; sidecar ausente força rehash; checksum divergente descarta imagem.
**UX:** `cached` aparece no seletor/CLI; primeira criação aguarda download.

#### 12. Firmware UEFI e suporte de arquitetura
**O que faz / onde vive:** `resolveOvmfPaths`/`resolveFirmware` com candidatos OVMF (amd64) e AAVMF (arm64 `/usr/share/AAVMF/...`), cópia do `OVMF_VARS.fd` para o diretório da machine; `QemuCommand::binary` seleciona `qemu-system-x86_64`/`aarch64`; `normalizeArch` aceita x86_64/x64/aarch64.
**Camada / complexidade:** Backend · **Baixo** — caminhos e checagens de existência; porém `arm64` não tem imagem pinada.
**Dependências/riscos:** firmware ausente falha create com `PODSTACK_UNSUPPORTED` e remediação; OVMF_VARS é por machine (pflash).
**UX:** erro de criação explica o pacote a instalar; sem seletor de arquitetura na GUI/CLI.

### 2.3 CPU, memória, disco e cloud-init

#### 13. Atualização de recursos (CPUs, memória, disco)
**O que faz / onde vive:** `machines.update` → `MachineManager::update`: aceita `cpus`, `memoryBytes`, `diskBytes` (e `forwardSshAgent`); valida 1..256 CPUs, ≥ 1 GiB, disco nunca encolhe; para a machine se rodando, faz `qemu-img resize` offline do qcow2 e persiste metadados, reiniciando ao final inclusive em falha; GUI `MachineResourcesDialog`; CLI `machine update --cpus --memory --disk`.
**Camada / complexidade:** Backend · **Médio** — operação offline com stop/restart, resize de disco e rollback de metadados.
**Dependências/riscos:** `qemu-img` timeout 60 s; persistência após resize pode falhar avisando que disco já cresceu; growpart/filesystem dentro do guest é manual.
**UX:** diálogo avisa que disco só cresce e CPU/memória exigem restart; timeout de RPC de 180 s.

#### 14. Defaults de criação em Configurações
**O que faz / onde vive:** handler `machineCreate` lê `machines.cpus`, `machines.memoryBytes`, `machines.diskBytes`, `machines.forwardSshAgent` e `machines.isolated` quando o cliente omite campos; `MachinesPage.qml` usa esses valores como defaults do diálogo; CLI envia valores fixos 2/4 GiB/20 GiB.
**Camada / complexidade:** Backend + UI · **Baixo** — leitura de Config e preenchimento de formulário.
**Dependências/riscos:** `machines.sshPortStart` documentado como setting não é aplicado; validação do schema permite CPUs até 1024, backend limita a 256.
**UX:** usuário configura defaults uma vez em Configurações e o diálogo nasce preenchido.

#### 15. Geração do seed cloud-init (ISO NoCloud)
**O que faz / onde vive:** `CloudInit::writeSeedIso` (`src/machines/provision/CloudInit.cpp`): via libarchive cria ISO9660 volume `cidata` com `meta-data` (instance-id/hostname), `user-data` e `network-config` na raiz, modo 0600, escrita em `.tmp` e rename atômico; valida ids/hostname/usuário/chaves/variáveis; converte senha em hash SHA-512 crypt (`crypt_r`, libxcrypt); gera YAML com quoting.
**Camada / complexidade:** Backend · **Alto** — montagem de ISO9660 sem ferramentas externas, hash de senha, YAML e script de convidado.
**Dependências/riscos:** libarchive com suporte a ISO9660 e libxcrypt; formatação YAML precisa escapar entradas; seed é credencial (0600).
**UX:** sem tela; criação falha com erro claro se entrada inválida.

#### 16. User-data padrão/personalizado, usuário, senha e proxy
**O que faz / onde vive:** `CloudInit` + `MachineManager::create`: usuário padrão (ou do host), `sudo` NOPASSWD, `ssh_pwauth false`, pacote `xauth`, script `/usr/local/sbin/podstack-guest-setup` (Debian/Ubuntu/Fedora: X11, áudio, kernel genérico Debian, `X11Forwarding yes`, `PermitUserEnvironment` no Ubuntu), `network-config` DHCP v2; `userData` não vazio é usado verbatim; variáveis de `network.proxy` do Config vão para `/etc/environment` quando user-data é padrão. GUI: campo user-data e senha mascarada; CLI: `--user`, `--user-data` (arquivo), sem senha.
**Camada / complexidade:** Backend · **Médio** — geração de cloud-config e ajustes por distro.
**Dependências/riscos:** cloud-init/imagem da distro precisa suportar NoCloud; senha só existe no corpo do RPC e nunca é devolvida/logada; script de convidado pode falhar silenciosamente em distros não previstas.
**UX:** senha com `echoMode: Password` e placeholder explicando hash; user-data avançado em área monoespaçada.

### 2.4 SSH: chaves, agente e configuração

#### 17. Chave SSH ed25519 por machine
**O que faz / onde vive:** `MachineManager::ensureSshKey`: executa `ssh-keygen -q -t ed25519 -N "" -C "podstack:<nome>" -f <dir>/id_ed25519`, ajusta privada 0600 e pública 0644, repara permissões de chave existente, rejeita symlink/par incompleto.
**Camada / complexidade:** Backend · **Baixo** — chamada a processo externo com validação de permissões.
**Dependências/riscos:** `ssh-keygen` ausente retorna `PODSTACK_UNSUPPORTED`; chave é credencial e nunca é exposta em RPC/log.
**UX:** transitivo; o usuário vê apenas `usuario@127.0.0.1:porta` e usa o SSH.

#### 18. Bloco gerenciado em `~/.ssh/config`
**O que faz / onde vive:** `SshConfig::sync/remove` (`src/machines/provision/SshConfig.cpp`): bloco `# >>> podstack: <nome>` / `# <<<`, `Host <nome>.podstack <nome>`, `HostName 127.0.0.1`, `Port`, `User`, `IdentityFile`, `IdentitiesOnly yes`, `UserKnownHostsFile <dir>/known_hosts`, `ForwardAgent yes` condicional; escrita atômica `QSaveFile` 0600, `~/.ssh` 0700, preserva blocos de terceiros, lida com prefixos de nome e caminho sobrescrito por `PODSTACK_SSH_CONFIG`.
**Camada / complexidade:** Backend · **Médio** — parser/editor de arquivo de terceiros com atomicidade e rollback.
**Dependências/riscos:** formato de `~/.ssh/config` pode ser editado pelo usuário; falha de permissão vira `PODSTACK_PERMISSION_DENIED`; sync é chamado em create/start/ssh/rename/update.
**UX:** usuário pode usar `ssh nome.podstack`; erros de SSH config aparecem no create/start.

#### 19. `machines.ssh` e CLI `machine ssh` (inclui X11 e `-A`)
**O que faz / onde vive:** RPC `machines.ssh` valida chave não-symlink/regular, repara 0600, sincroniza config e devolve `{host, port, user, identityFile, forwardAgent}`; CLI `machine ssh [M] [--x11|-X] [--x11-trusted|-Y] [-- cmd]` usa default quando M ausente, monta `ssh -i ... -p ... -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile=... [-A] [-X|-Y] user@127.0.0.1` e faz `execvp("ssh")`; GUI `openSsh` gera a mesma linha e abre terminal.
**Camada / complexidade:** Backend + CLI/UI · **Médio** — processo externo, opções de segurança e fallback de default.
**Dependências/riscos:** `ssh` no PATH; X11 depende de `xauth` no host/guest; `-Y` é explicitamente mais perigoso.
**UX:** sem id usa a machine default; `--` repassa comando; erros claros se não há default.

#### 20. Terminal SSH embutido e sessão externa
**O que faz / onde vive:** `MachineDetailDialog` instancia `TerminalView` (QTermWidget) sobre o placeholder da aba Terminal, com `-i/-p` (e `-A` se agent ativo), redimensiona junto ao layout, encerra ao fechar/sair da aba; botão “Nova sessão em janela” usa `ExternalTerminal::launch`; `MachineController::openSsh` também abre terminal. `TerminalTab.qml`.
**Camada / complexidade:** Backend GUI (widget nativo QTermWidget) · **Alto** — embutir e posicionar terminal nativo sobre QML, gerir ciclo de vida/sessão e teclado.
**Dependências/riscos:** QTermWidget/Qt Widgets; no porte Rust+GPUI não há widget equivalente pronto; processo `ssh` interativo; sem chave mostra erro no placeholder.
**UX:** aba dedicada no overlay; ao sair da aba a sessão é encerrada (não fica em segundo plano).

#### 21. Encaminhamento do SSH agent
**O que faz / onde vive:** `machines.update {forwardSshAgent}`; quando é o único campo, apenas persiste e sincroniza `~/.ssh/config` sem parar a machine; com recursos, entra no mesmo stop/restart; falha de sync restaura valor anterior em `meta.json`/SQLite. Reflete em `machines.ssh.forwardAgent`, CLI `--forward-agent/--no-forward-agent` gera `-A`, GUI checkbox na Info com aviso.
**Camada / complexidade:** Backend + UI · **Baixo** — booleano persistido e propagado para config/SSH.
**Dependências/riscos:** segurança: guest passa a usar chaves do agent do host; sync de config pode falhar e exige rollback.
**UX:** aviso explícito em vermelho/amarelo na Info; checkbox desabilitado em estados transitórios.

### 2.5 Transferência de arquivos

#### 22. Listagem, download e upload via SSH/SCP
**O que faz / onde vive:** `MachineFiles` (`src/machines/operations/MachineFiles.cpp`): `list` executa `ssh ... ls -la --time-style=long-iso -- '<path>'` com escape de shell e devolve `{name, path, directory, size, modified}`; `download`/`upload` usam `scp -r -P <porta> -i <chave>` com `BatchMode=yes`, `ConnectTimeout=5`, `UserKnownHostsFile` próprio e validação de caminhos locais/remotos. RPC `machines.files.list|download|upload` (síncronos).
**Camada / complexidade:** Backend · **Médio** — processos `ssh`/`scp`, parsing de saída e validação de path/timeout.
**Dependências/riscos:** OpenSSH no host; limites de saída 2 MiB (list) e timeouts 15 s/10 min; sem progresso/cancelamento; binários sobrescrevíveis por `PODSTACK_SSH_BINARY`/`PODSTACK_SCP_BINARY`.
**UX:** operações síncronas no diálogo (indicador “operação em andamento”); erros inline no painel de arquivos.

#### 23. CLI de arquivos (`files ls`, `pull`, `push`)
**O que faz / onde vive:** `machine files ls <id> [--path] [--json]`, `machine pull <id> <remoto> <local>`, `machine push <id> <local> <remoto>` em `src/cli/commands/machines.cpp`, chamando os RPCs de arquivos com timeout de 600 s; `pull` em diretório local existente acrescenta o nome do arquivo remoto.
**Camada / complexidade:** CLI/backend · **Baixo** — mapeamento de argumentos e saída tabular/JSON.
**Dependências/riscos:** mesmos limites do backend; o CLI não valida permissões além do daemon.
**UX:** saída humana ou JSON; caminhos locais convertidos para absolutos.

#### 24. Aba Files (file manager) no overlay
**O que faz / onde vive:** `MachineFilesView.qml` + `MachineDetailController`: campo de caminho, Ir, subir diretório, atualizar, lista com ícone/tamanho/modificado; clique em diretório navega, clique em arquivo baixa para `~/Downloads/<nome>`; campo `AppPathField` + Enviar envia arquivo local para o diretório atual; erros/busy inline; aba só habilitada no overlay (`showFilesTab`).
**Camada / complexidade:** UI + controller · **Médio** — estados assíncronos, navegação remota e integração com `QFileDialog`.
**Dependências/riscos:** depende de SSH responder e de `scp`; download sobrescreve arquivo de mesmo nome em `~/Downloads` sem confirmação; sem progresso de transferência.
**UX:** simples e direto; diretório vazio/sem permissão ou machine sem seleção têm mensagens próprias.

### 2.6 virtiofs e mounts

#### 25. Validação e normalização de mounts do host
**O que faz / onde vive:** `MachineManager::normalizeMounts` (`manager/config.cpp`): até 8 mounts `{source, target, readOnly?, tag?}`; `source` absoluto, existente, diretório e canonicalizado; `target` absoluto, sem `..`, limpo; `readOnly` default falso; `tag` default `host<N>` única e `[a-z0-9-]{1,32}`; usado no create e no RPC; modo isolado proíbe mounts.
**Camada / complexidade:** Backend · **Médio** — validação de segurança de caminhos e unicidade de tags.
**Dependências/riscos:** `source` precisa existir no host no momento do create/start; diretório removido depois pode falhar o start; paths longos de socket (>108 bytes) falham no virtiofsd.
**UX:** GUI aceita uma linha por mount `origem:destino[:ro]`; Info exibe `source → target` e `(somente leitura)`.

#### 26. Ciclo de vida do `virtiofsd`
**O que faz / onde vive:** `VirtiofsdProcess` (`runtime/VirtiofsdProcess.cpp`) + `MachineManager::startVirtiofs/stopVirtiofs`: um processo por mount, valida tag/socket/source, remove socket antigo, inicia via `ProcessScope` com `--shared-dir`, `--socket-path`, `--tag`, `--cache=auto`, `--sandbox=namespace|chroot`, `--xattr`, `--readonly`; aguarda socket (5 s) confirmando PID por cmdline; stop SIGTERM→SIGKILL e remove socket; falha em um mount desfaz todos; reconcile encerra remnants.
**Camada / complexidade:** Backend · **Alto** — gerência de processos/sockets, permissões, sandbox e rollback.
**Dependências/riscos:** binário `virtiofsd` (PATH ou `/usr/libexec/virtiofsd`, override `PODSTACK_VIRTIOFSD_BINARY`); SELinux/namespace podem afetar; socket Unix limite 108 bytes.
**UX:** erro de mount no create/start aponta mount/tag; mounts não aparecem em export/clone.

#### 27. Integração dos mounts no QEMU e superfície de UI/CLI
**O que faz / onde vive:** `specFor` gera `virtiofs-<tag>.sock` e `QemuCommand` emite `-chardev socket,id=vfsN,path=...` + `-device vhost-user-fs-pci,chardev=...,tag=...`; GUI lê mounts no diálogo de criação e exibe na Info; CLI `machine create` não possui flags de mount (limitação documentada); `machines.create`/GUI usam objetos completos.
**Camada / complexidade:** Backend + UI · **Médio** — alinhar processo, QEMU e validação; CLI incompleto.
**Dependências/riscos:** mounts exigem `virtiofsd`; QEMU precisa suportar `vhost-user-fs-pci`; mounts não são exportados.
**UX:** montagem configurada só na criação (não há edição posterior); erro de mount falha a criação inteira.

### 2.7 Snapshots

#### 28. Listar e criar snapshots internos do qcow2
**O que faz / onde vive:** `MachineManager::snapshots/parseSnapshots/createSnapshot` (`manager/snapshots.cpp`): listagem com `qemu-img info -U --output=json` (funciona com a machine rodando), parseia nome/id/vm-state-size/data; criação valida `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$`, unicidade, para a machine se rodando, executa `qemu-img snapshot -c`, relista e reinicia (inclusive em falha); lock por machine; RPC `machines.snapshots.list|create`.
**Camada / complexidade:** Backend · **Médio** — qemu-img + stop/restart + parsing JSON/erros.
**Dependências/riscos:** snapshot é sempre offline; `qemu-img` 60 s; sem tabela SQLite (metadados só no qcow2); `vm-state-size` é 0 para snapshot offline.
**UX:** diálogo lista nome/data/tamanho e campo de criação com validação inline.

#### 29. Restaurar e remover snapshots
**O que faz / onde vive:** `restoreSnapshot` (`qemu-img snapshot -a`) e `removeSnapshot` (`qemu-img snapshot -d`): validam existência/nome, lock, param machine se rodando, executam e reiniciam; em falha tentam restaurar estado da machine; devolvem `Machine` ou `{removed:true}`; RPC `snapshots.restore|remove`.
**Camada / complexidade:** Backend · **Médio** — operações destrutivas com parada/reinício e tratamento de falha de restart.
**Dependências/riscos:** restore substitui o disco atual (perda de dados desde o snapshot); remove é irreversível; erro de restart retorna `PODSTACK_CONFLICT` indicando que o disco já foi alterado.
**UX:** confirmação inline na GUI; aviso explícito no CLI antes do restore.

#### 30. Interface e limitações de snapshots
**O que faz / onde vive:** `MachineSnapshotsDialog.qml` (lista, criar, restaurar/remover com confirmação inline, erros inline); CLI `machine snapshot ls|create|restore|rm [--json]`; operações não preservam snapshots (`qemu-img convert` de export/clone achata o disco; import não recria).
**Camada / complexidade:** UI + CLI · **Médio** — diálogo com confirmação e recarga após ações.
**Dependências/riscos:** depende de `qemu-img`; snapshots são perdidos em export/import/clone; não há snapshot com a machine rodando (não é live snapshot).
**UX:** texto no diálogo explica que restaurar substitui o disco atual e que exportar/clonar não preserva snapshots.

### 2.8 Clone, rename e machine default

#### 31. Clonar machine
**O que faz / onde vive:** `machines.clone` → `MachineManager::clone`: para a origem se rodando, gera novo UUID/porta, achata o disco com `qemu-img convert -O qcow2`, copia `seed.iso` e chaves (0600/0644), grava novo `meta.json`/SQLite (estado `stopped`, só porta SSH, sem mounts, preserva `isolated`/`isolateNetwork`/`forwardSshAgent`), sincroniza bloco SSH e reinicia a origem ao final; job com estágios `stopping/disk/copy/metadata/starting/done`, cancelável com limpeza; RPC + CLI `machine clone` + `MachineCloneDialog`.
**Camada / complexidade:** Backend · **Alto** — operação longa com flatten, cópia de credenciais, job/cancelamento, lock e restauração da origem.
**Dependências/riscos:** `qemu-img convert` 30 min timeout; espaço em disco; cancelamento remove diretório/store/SSH parciais; snapshots internos não são preservados.
**UX:** diálogo pede só nome e acompanha progresso/erro no mesmo bloco de job.

#### 32. Renomear machine
**O que faz / onde vive:** `machines.rename` → `MachineManager::rename`: valida nome RFC1123 e unicidade, recusa estados `provisioning/deleting/deleted`, lock, remove bloco SSH antigo, persiste novo nome em `meta.json`+SQLite, recria bloco SSH, atualiza `machines.default` se apontava para o nome antigo, com rollback em falha; CLI `machine rename`; GUI `MachineRenameDialog`.
**Camada / complexidade:** Backend · **Médio** — efeitos em config SSH e Config global com rollback.
**Dependências/riscos:** nome do hostname cloud-init não muda (só nome de exibição/SSH); falha de config SSH restaura o nome.
**UX:** diálogo simples com campo “Novo nome” e validação inline.

#### 33. Machine default do CLI
**O que faz / onde vive:** `machines.default` lê/grava `machines.default` no Config (aceita ID/nome, persiste nome canônico); `machine default [M]`; `machine ssh` sem argumento usa a default; rename atualiza e remove limpa; erro `PODSTACK_NOT_FOUND` para machine inexistente.
**Camada / complexidade:** Backend + CLI · **Baixo** — chave de configuração e resolução de nome.
**Dependências/riscos:** não há superfície na GUI (só CLI/RPC); Config pode falhar por permissão.
**UX:** mensagem clara quando não há default definida.

### 2.9 Port forwarding

#### 34. Modelo e validação de portas
**O que faz / onde vive:** `MachineManager::setPorts` + `normalizePorts` (`manager/config.cpp`): lista completa de portas não-SSH; SSH (22/tcp) é sempre sintetizada/preservada e não pode ser alterada/removida; valida `hostPort`/`guestPort` 1..65535, `protocol` tcp/udp, `label` ≤ 64 sem controles, `id` único (UUIDv7 se ausente), `hostPort` único por protocolo entre todas as machines (incluindo SSH), `exposeLan` bool; em modo isolado recusa `exposeLan`; persiste em `meta.json`+SQLite; metadados antigos sem `ports` sintetizam SSH.
**Camada / complexidade:** Backend · **Médio** — validações cruzadas globais e persistência condicional.
**Dependências/riscos:** conflito de porta com outra machine retorna `PODSTACK_CONFLICT`; mudança exige restart se rodando.
**UX:** diálogo lista portas extras (ocioza SSH), campos com validação e aviso de LAN.

#### 35. Aplicação das portas no QEMU e restart
**O que faz / onde vive:** `specFor` converte cada porta em `QemuPort` com bind `127.0.0.1` ou `0.0.0.0`; `QemuCommand` monta `hostfwd=<proto>:<addr>:<host>-:<guest>`; `setPorts` para a machine se rodando antes de persistir e reinicia depois; falha de restart devolve `PODSTACK_CONFLICT` avisando que as portas já foram salvas; `machines.ports.list|set` RPC.
**Camada / complexidade:** Backend · **Médio** — como a linha do QEMU é imutável, exige stop/restart e tratamento de erro pós-persistência.
**Dependências/riscos:** porta do host ocupada detectada no bind do QEMU ou em conflito lógico; exposição LAN não abre firewall.
**UX:** mudança aplicada com aviso de restart; se falhar, mensagem orienta iniciar manualmente.

#### 36. Diálogo de portas e CLI `machine port`
**O que faz / onde vive:** `MachinePortsDialog.qml` (adicionar/remover, host/guest/protocolo/LAN/rótulo, aviso de segurança LAN, erro inline, fecha só no sucesso) e CLI `machine port ls|add|rm` (por ID ou hostPort; recusa SSH; `--udp`, `--lan`, `--label`, `--json`); ambos chamam `machines.ports.set` com timeout 180 s.
**Camada / complexidade:** UI + CLI · **Médio** — formulário de lista dinâmica e resolução de IDs no CLI.
**Dependências/riscos:** lista exclui SSH no envio; ambiguidade de hostPort no `rm` exige ID.
**UX:** aviso textual de que `0.0.0.0` expõe a rede e firewall precisa ser liberado à parte.

### 2.10 Console serial e portas seriais

#### 37. Leitura one-shot do console (`console.log`)
**O que faz / onde vive:** `machines.logs` (e `machines.console.read`): resolve ID/nome, valida que `machines/<id>/console.log` é arquivo regular, não symlink, confinado ao diretório e legível; lê os últimos até 512 KiB e devolve últimas `tail` linhas (default 200, 1..2000) ou bytes (default 64 KiB); arquivo ausente → lista/dados vazios. CLI `machine logs [--tail] [--json]`; GUI `loadLogs`.
**Camada / complexidade:** Backend · **Baixo** — leitura de arquivo com validações de segurança e fatiamento.
**Dependências/riscos:** conteúdo do guest é não confiável e convertido como UTF-8 aproximado; sem follow neste endpoint; não expõe path.
**UX:** aba Logs mostra console com seleção de texto, botão Copiar e horário da captura.

#### 38. Stream do console serial
**O que faz / onde vive:** `machines.console` cria subscription e envia `machines.console.delta {subscriptionId, id, data, reset}`: primeiro delta com tail inicial (`reset:true`), depois polling de 300 ms com apenas bytes novos; detecta truncate/recriação (reset), arquivo ausente (delta vazio), symlink/não-regular (erro e encerra); decoder UTF-8 com estado entre chunks; `machines.console.unsubscribe`.
**Camada / complexidade:** Backend · **Médio** — loop de polling por subscription, offsets e conversão incremental.
**Dependências/riscos:** visão textual aproximada (bytes inválidos viram U+FFFD); polling custa CPU; segurança de arquivo revalidada a cada ciclo.
**UX:** aba Logs alterna “Seguir console”/“Parar console”; erro aparece no cabeçalho sem apagar o texto.

#### 39. UI de Logs e CLI `machine console`
**O que faz / onde vive:** `LogsTab.qml` (Atualizar, Copiar, Seguir/Parar console, scroll automático, estados vazios) + `MachineDetailController` (`loadLogs`, `followConsole`, `stopConsole`, limite de 512 KiB no texto); CLI `machine console <id> [--tail BYTES] [--no-follow] [--json]`: follow por padrão até Ctrl+C/erro, `--no-follow` usa `machines.console.read`, `--json` só com `--no-follow`.
**Camada / complexidade:** UI + CLI · **Médio** — streaming de texto, cancelamento e estados de UI.
**Dependências/riscos:** sem VNC/console gráfico; teclado não envia entrada ao guest (console é somente leitura).
**UX:** operação simples; erro de stream fica local na aba sem substituir o texto.

#### 40. Portas seriais do host (attach/detach)
**O que faz / onde vive:** `SerialPorts` (`src/machines/operations/SerialPorts.cpp`) lista `/dev/ttyUSB*`, `ttyACM*`, `ttyS*` (UART real com `type>0` em `/sys/class/tty`), descrição via sysfs e `readable`; `machines.serial.list|attach|detach` e `MachineManager::setSerialPorts` validam caminho absoluto/legível, unicidade entre machines, persistem e reiniciam se rodando; QEMU recebe `-serial <path>` adicional após o `console.log`; GUI `MachineSerialDialog`; CLI `machine serial list|attach|detach`.
**Camada / complexidade:** Backend + UI/CLI · **Médio** — enumeração sysfs/dev, validação e restart com alteração de cmdline.
**Dependências/riscos:** permissões do device (`dialout`/udev) e dispositivo presente no host; path pode desaparecer; primeira serial continua sendo o log.
**UX:** diálogo lista anexadas com Desanexar e disponíveis com Anexar, com aviso de restart.

### 2.11 Export e import

#### 41. Exportar machine para `.tar.zst`
**O que faz / onde vive:** `machines.export` → `MachineManager::exportMachine` + `MachineArchive::write`: para a machine se rodando, achata o disco com `qemu-img convert`, cria manifesto `podstack.machine/1` e empacota `disk.qcow2`, `seed.iso`, `id_ed25519`, `id_ed25519.pub` e `manifest.json` em `.tar.zst` (libarchive, pax + zstd, SHA-256 por artefato); grava `<path>.part` 0600 e renomeia no sucesso; progresso `stopping/disk/archive/starting/done`; cancelamento remove `.part`; serializado com import por mutex; reinicia a origem.
**Camada / complexidade:** Backend · **Alto** — operação longa, compressão, checksums, atomicidade, stop/restart e cancelamento.
**Dependências/riscos:** libarchive com zstd; espaço/tempo; `qemu-img convert` 30 min; arquivo contém chave SSH privada (0600); snapshots não são preservados; mounts não são exportados.
**UX:** diálogo escolhe caminho (default `~/Downloads/<nome>.tar.zst`), checkbox sobrescrever, progresso e botão cancelar.

#### 42. Importar machine de `.tar.zst`
**O que faz / onde vive:** `machines.import` → `MachineManager::importMachine`: valida arquivo absoluto/regular/não-symlink, extrai em diretório temporário sob `machinesRoot`, valida entradas/tamanhos/checksums/manifesto, nome RFC1123, força substituição de machine homônima apenas após reservar porta, gera novo UUID/porta, move staging para `machines/<id>`, ajusta permissões, grava `meta.json`/SQLite (estado `stopped`, só porta SSH, sem mounts, preserva `isolated`/`isolateNetwork`/`forwardSshAgent`) e bloco SSH; progresso `verify/metadata/done`; cancelável.
**Camada / complexidade:** Backend · **Alto** — validação de arquivo hostil, extração segura, transação com `force`, identidade nova e limpeza.
**Dependências/riscos:** arquivo é credencial (contém chave privada); import não valida assinatura; `--force` remove machine existente; nome do manifesto é usado se `name` vazio; snapshots não são recriados.
**UX:** diálogo com caminho, nome opcional, checkbox “Substituir…” e progresso/erro inline.

#### 43. Formato de arquivo e validação de arquivo de machine
**O que faz / onde vive:** `MachineArchiveManifest`/`MachineArchive` (`src/machines/operations/MachineArchive.cpp`): manifesto JSON com `format: podstack.machine/1`, data, nome, distro/versão, arch, cpus, memória, disco, `sshUser`, flags de isolamento/agent e artefatos com tamanho/SHA-256; leitura rejeita entradas desconhecidas/duplicadas/links/não-regulares, limites de 8 entradas, 1 TiB por artefato, 2 TiB total e 1 MiB de manifesto.
**Camada / complexidade:** Backend · **Alto** — formato binário próprio com validações de segurança e integridade.
**Dependências/riscos:** compatibilidade de versão do formato; zstd; erros de integridade precisam ser inequívocos.
**UX:** sem tela; falhas de import explicam formato/checksum inválido.

#### 44. UI e CLI de export/import
**O que faz / onde vive:** `MachineExportDialog.qml`/`MachineImportDialog.qml` + `MachineController.exportTo/importFrom` via `StreamClient.startMachineExport/Import` (progresso, cancelamento, fechamento no sucesso); CLI `machine export`/`machine import` com barras de estágio, `--force`, `--name`, `--json`; `MachinesPage` expõe botão Importar e menu Exportar.
**Camada / complexidade:** UI + CLI + backend · **Médio** — streaming de job e estados de progresso/cancelamento em dois clientes.
**Dependências/riscos:** cancelamento só é observado nos checkpoints; após cancelar o estado do job é limpo; timeout de cliente precisa ser longo.
**UX:** diálogos bloqueiam fechamento durante job (`Popup.NoAutoClose`), mostram estágio, barra e erro.

### 2.12 Modo isolado

#### 45. Modo isolado: regras de backend e QEMU
**O que faz / onde vive:** `machines.create {isolated:true}` força `isolateNetwork=true`, `forwardSshAgent=false` e `mounts=[]`; validação rejeita mounts/`forwardSshAgent` junto com `isolated`; `setPorts` recusa `exposeLan`; `QemuCommand` adiciona `restrict=on` ao `-netdev user`; `isolated` é persistido, exportado no manifesto e preservado em import/clone; porta SSH continua publicada em `127.0.0.1`.
**Camada / complexidade:** Backend · **Médio** — regra transversal a create, ports, QEMU, export/import/clone.
**Dependências/riscos:** não é sandbox contra malware/falhas do QEMU/kernel; imagem base compartilhada e canais laterais não isolados; firewall não é alterado.
**UX:** escolha no diálogo de criação; CLI `--isolated`; aviso textual de escopo no checkbox.

#### 46. UI/CLI do modo isolado
**O que faz / onde vive:** `MachineCreateDialog.qml`: checkbox “Modo isolado (sem mounts, agent SSH nem rede para o host)” desabilita/limpa mounts, desmarca agent e marca/desabilita “Isolar a rede”; `MachineController.create` envia `isolated`, `isolateNetwork` e `forwardSshAgent:false`; CLI `machine create ... --isolated`; backend revalida.
**Camada / complexidade:** UI + CLI · **Baixo** — estado de formulário e flags.
**Dependências/riscos:** validação cliente pode divergir do backend se novos campos surgirem; não há edição de `isolated` depois de criada.
**UX:** feedback imediato no formulário; impossibilita combinações inválidas antes de enviar.

### 2.13 Rede

#### 47. Rede user-mode e placa virtio-net
**O que faz / onde vive:** `QemuCommand::arguments`: `-netdev user,id=net0[,hostfwd=...][,restrict=on]` + `-device virtio-net-pci,netdev=net0`; sem bridge/tap/passt; portas `hostfwd` vêm de `MachineSpec.ports`; `isolateNetwork` usa `restrict=on`; `sshPort`/`ports` são sempre publicados via hostfwd (bind loopback ou LAN).
**Camada / complexidade:** Backend · **Médio** — rede slirp do QEMU e encadeamento de `hostfwd`/restrições.
**Dependências/riscos:** rede slirp tem limitações de performance/ICMP; `exposeLan` exige firewall manual; sem DNS customizado por machine; firewall/helper não é usado.
**UX:** usuário configura portas na criação/edição e vê bind/rótulo; tráfego de saída padrão é permitido salvo `isolateNetwork`.

### 2.14 Kubernetes (k3s) sobre VM dedicada

#### 48. Provisionamento da VM do cluster k3s
**O que faz / onde vive:** `K8sManager::enable` (`src/k8s/K8sManager.cpp`): cria via `MachineManager::create` machine `podstack-k8s` (ou `-2`, …), distro `ubuntu`, versão `24.04`, usuário `podstack`, CPUs/memória/disco de `kubernetes.*` ou request; se já existe, inicia; aguarda SSH (timeout 120 s), instala k3s por SSH (`curl -sfL https://get.k3s.io` com `INSTALL_K3S_EXEC` e SANs TLS), aguarda nó `Ready` (130 s), garante porta `k8s-api` (6443 → porta livre, label `k8s-api`), lê `/etc/rancher/k3s/k3s.yaml` via `sudo cat`, reescreve kubeconfig para `127.0.0.1:<apiPort>` em arquivo 0600/dir 0700, persiste cluster e `kubernetes.enabled`; progresso por estágio.
**Camada / complexidade:** Backend + K8s · **Alto** — encadeia criação de VM, SSH, instalador externo, espera de estado e reescrita de kubeconfig.
**Dependências/riscos:** download do instalador k3s na VM (internet), `sudo` dentro do guest, porta API precisa ser livre, SSH/cloud-init prontos; falha para a VM e persiste `error`; cancelamento tenta parar a VM.
**UX:** página/CLI de Kubernetes mostra estágios do job; a VM aparece em Machines como uma machine comum (sem marca visual especial).

#### 49. Ciclo de vida e status do cluster
**O que faz / onde vive:** `K8sManager::status` reconcilia estado com a VM (provisionamento interrompido → `error`; VM removida → `error`; cluster `ready` com VM parada → reflete estado); `disable` para/remove a VM (`MachineManager::stop/remove`), limpa kubeconfig e registro em `K8sStore`; `checkClusterReady`, `useContext`; RPC/handlers K8s, CLI `kube`, UI `KubernetesPage`.
**Camada / complexidade:** Backend + K8s · **Médio** — estado do cluster acoplado a machine/kubeconfig/SQLite.
**Dependências/riscos:** remover a VM por fora deixa cluster inconsistente (status aponta erro); disable com `force` segue mesmo se remoção falhar; kubeconfig fora de `~/.kube/config`.
**UX:** tela de Kubernetes mostra estado/erro do cluster e liga/desliga; sem tela de VM separada.

#### 50. Operações kubectl sobre SSH na VM
**O que faz / onde vive:** `K8sManager` executa `sudo k3s kubectl ...` via SSH na VM usando `MachineManager::sshInfo` (chave/porta/known_hosts da machine): `get pods/services -o json`, `logs -f`, `delete`, `port-forward`, além de `cloud-init status --wait` e instalação; UI/CLI de Kubernetes (pods, services, logs, port-forward).
**Camada / complexidade:** Backend + UI/CLI K8s · **Médio** — execução remota de comandos fixos via SSH e streaming de saída.
**Dependências/riscos:** depende de SSH e k3s saudáveis na VM; comandos montados com parâmetros validados; timeout e cancelamento propagados; não usa kubeconfig local para kubectl (usa SSH).
**UX:** logs/port-forward no painel Kubernetes; erros de SSH aparecem nesse fluxo.

### 2.15 Outras funcionalidades

#### 51. Métricas da machine via SSH
**O que faz / onde vive:** `MachineStatsCollector` (`src/machines/operations/MachineStats.cpp`): SSH one-shot com comando remoto fixo lendo `/proc/stat`, `/proc/meminfo`, `/proc/net/dev`, `/proc/diskstats` e `df -B1 -P /`; calcula CPU%, RAM, taxas de rede/disco e uso de disco; `machines.stats` one-shot e `machines.stats.subscribe` com `intervalSeconds` 1..10 (default 2), eventos `machines.stats.delta`/`error`, unsubscribe; GUI `MachineDetailController.startStats` (2 s, histórico de 60 amostras); sem CLI dedicado.
**Camada / complexidade:** Backend · **Médio** — comando remoto fixo, parsing `/proc`, cálculo por delta e stream periódico.
**Dependências/riscos:** exige machine `running`, chave regular, `ssh` e `/proc`/`df` no guest; timeouts 3 s conexão/6 s total; os dados são do guest (não do host).
**UX:** aba Stats com cards (CPU, RAM, disco, rede, I/O) e sparklines (CPU/RAM/rede↓↑); mensagens para machine parada e erro de SSH; coleta para ao sair da aba/fechar.

#### 52. Áudio PipeWire
**O que faz / onde vive:** `machines.audio.set` → `MachineManager::setAudioEnabled`: persiste `audioEnabled` em `machine_settings`/`meta.json`, para/reinicia se rodando; `QemuCommand` adiciona `-audiodev pipewire,id=audio0`, `-device intel-hda`, `-device hda-duplex,audiodev=audio0`; GUI item de menu “Áudio” com estado; CLI `machine audio <id> on|off`; script cloud-init instala/ajusta áudio nas distros.
**Camada / complexidade:** Backend + UI/CLI · **Baixo** — flag persistida + opções QEMU + restart.
**Dependências/riscos:** PipeWire no host e suporte no guest; sem servidor PipeWire a inicialização com áudio falha; restart obrigatório.
**UX:** toggle no menu de ações (marcado quando ativo), sem diálogo dedicado.

#### 53. Passagem de dispositivos USB
**O que faz / onde vive:** `UsbDevices` (`src/machines/operations/UsbDevices.cpp`) enumera `/sys/bus/usb/devices` (exclui hubs `bDeviceClass=09`), extrai bus/address/vendorId/productId/manufacturer/product/serial/description; `machines.usb.list|attach|detach` + `setUsbDevices` validam dispositivo presente, unicidade entre machines, persistem e reiniciam se rodando; QEMU adiciona `qemu-xhci` (uma vez) + `usb-host,hostbus=…,hostaddr=…`; GUI `MachineUsbDialog`; CLI `machine usb list|attach|detach BUS:ADDR`.
**Camada / complexidade:** Backend + UI/CLI · **Médio** — enumeração sysfs, validação global e reconfiguração do QEMU com restart.
**Dependências/riscos:** permissões/udev para abrir o device; dispositivo pode sumir entre lista e attach; `PODSTACK_SYSFS_USB` sobrescreve raiz em teste.
**UX:** diálogo lista anexados e disponíveis com Anexar/Desanexar e aviso de impacto.

#### 54. Checks de setup e instalação de QEMU/OVMF/virtiofsd
**O que faz / onde vive:** `SetupManager` (`src/daemon/setup/SetupManager.cpp`): checks `kvm` (existência/permissão, aviso TCG), `qemu` (x86_64 ou aarch64, versão), `ovmf` (candidatos), `virtiofsd` (PATH ou `/usr/libexec`); status `ok/warn/missing` com remediação; ação `install-qemu` escolhe pacotes por gerenciador (apt/dnf/pacman); política de setup trata esses checks como avisos não bloqueantes; UI `SetupWindow`.
**Camada / complexidade:** Backend + UI setup · **Baixo** — checagens de ambiente e mapeamento de pacotes.
**Dependências/riscos:** instalação depende de gerenciador de pacotes/root (outro fluxo do setup); caminhos de OVMF variam por distro.
**UX:** onboarding mostra pendências e permite seguir sem QEMU; texto explica que são necessários só para machines.

#### 55. Bandeja e barra de status
**O que faz / onde vive:** `Tray.cpp`: assinatura de máquinas para evitar rebuild; submenu “Machines” com “Abrir Machines”, ações start/stop/restart/SSH/abrir por machine; `Main.qml`/`MainWindow` exibem contagem de machines na barra de status; cliques em tray abrem a página/detalhe.
**Camada / complexidade:** UI nativa (Qt) · **Baixo** — menu dinâmico e sinais.
**Dependências/riscos:** status notifier/SNI no desktop; menu precisa acompanhar atualizações de estado (assinatura).
**UX:** atalho rápido sem abrir a janela; menu vazio informa “Nenhuma machine”.

#### 56. Settings de machines (schema e defaults)
**O que faz / onde vive:** `Settings.cpp` define `machines.default`, `machines.cpus` (1..1024), `machines.memoryBytes`/`diskBytes` (≥1 GiB até 1 TiB), `machines.sshPortStart` (1..65535, marcado reinício), `machines.forwardSshAgent`, `machines.isolated`, `machines.forwardPorts`, `machines.exposePortsToLan`, `machines.autoSuspend`; `SettingsDialog` genérico exibe/edita; `MachinesPage` lê cpus/memória/disco/isolated/agent para defaults; handler `machines.create` lê cpus/memória/disco/agent/isolated.
**Camada / complexidade:** Backend + UI genérica · **Baixo** — schema e leitura de valores.
**Dependências/riscos:** vários campos são apenas declarados e não têm efeito no código (ver §5); reinício de `sshPortStart` não é aplicado.
**UX:** settings genéricas dirigidas por schema, com busca e validade inline.

### 2.16 Interface de machines

#### 57. Página Machines e catálogo
**O que faz / onde vive:** `MachinesPage.qml` + `MachineCatalog.qml`: cabeçalho “Máquinas” com contagem em execução/total, botões Nova machine, Importar, seleção múltipla (contagem, Iniciar, Parar, Remover), atualizar; banner de erro dispensável; SplitView redimensionável com catálogo (NOME, DISTRO, ESTADO, SSH; estados vazio/erro/ready; seleção Ctrl/Shift) e inspetor; `MachineController.refresh/loadInfo/refreshDistros`; refresh ao montar e a cada evento global `machines.*`.
**Camada / complexidade:** UI + controller · **Médio** — lista com seleção múltipla, coesão de estado e atualização por eventos.
**Dependências/riscos:** coalescing de refresh no controller; estado da lista mesclado com `machines.get`; lote dispara RPCs individuais e agrega resultado.
**UX:** seleção inicial escolhe primeira machine running; título/linha de estado em português; erros no banner global.

#### 58. Inspetor lateral, cabeçalho e menu de ações
**O que faz / onde vive:** `MachineInspector.qml`: mostra nome/id, badge de estado traduzido, spinner quando ação em andamento, botões primários Iniciar/Parar, SSH (abre overlay na aba Terminal), Expandir; menu `⋯` com Reiniciar, Portas, Porta serial, Dispositivos USB, Áudio, Recursos, Snapshots, Clonar, Exportar, Renomear, Excluir; ações desabilitadas durante busy/provisioning/deleting/createActive; abas Info/Logs/Stats (e Terminal/Files só no overlay); Esc fecha overlay; aba persiste em `UiState`.
**Camada / complexidade:** UI + controller · **Médio** — muitos estados/ações e coordenação com diálogos da página.
**Dependências/riscos:** no overlay algumas ações são filtradas (`showPageActions`); estado da lista prevalece sobre info para botões; busy por `runningTargets`.
**UX:** hierarquia clara (ações frequentes expostas, resto no menu); tooltip/Accessible nos botões.

#### 59. Overlay de detalhe da machine
**O que faz / onde vive:** `MachineDetailDialog` (`src/gui/windows/MachineDetailDialog.cpp`, QWidget filho da `MainWindow`): scrim + card, embute `MachineInspector` em `QQuickWidget` com `showTerminalTab/showFilesTab`; abre por lista/Expandir/SSH com aba específica; carrega `machines.get`; atualiza com `machineInfoChanged`/`machinesChanged`; event filter de resize; x/Esc fecha; ao fechar encerra stats, console e terminal; exclusão pelo overlay usa confirmação nativa.
**Camada / complexidade:** UI nativa + QML · **Alto** — integração de widget nativo com QML, geometria do terminal, foco, teclado e ciclo de vida de sessões.
**Dependências/riscos:** QQuickWidget/QTermWidget; overlay não é janela do sistema; precisa reparentar/redimensionar o terminal conforme o placeholder.
**UX:** detalhe integrado sem trocar de janela; tab inicial configurável; botão “Nova sessão em janela” dentro da aba Terminal.

#### 60. Aba Info
**O que faz / onde vive:** `InfoTab.qml`: distro/versão, arquitetura, CPUs, memória (GiB), disco (GiB), SSH (`user@127.0.0.1:porta`), criada em, último boot, badge rede isolada/compartilhada, erro (se houver), checkbox “Encaminhar SSH agent” com aviso de segurança, listas de portas, serial, USB e mounts (`source → target [ro]`); chama `backend.machines.update` para o agent.
**Camada / complexidade:** UI · **Baixo** — apresentação de campos e um toggle.
**Dependências/riscos:** checkbox quebra binding ao clicar e é reaplicado em erro/mudança; campos são somente leitura.
**UX:** agrupamento por seções; aviso do agent muda de cor quando ativo.

#### 61. Aba Stats
**O que faz / onde vive:** `StatsTab.qml`: cards CPU (%), RAM (usado/total), Disco (usado/total), Rede (↓/↑), I/O de disco (L/E); sparklines de CPU, RAM, Rede↓ e Rede↑; timestamp da última amostra; mensagens para “Aguardando amostras…”, machine parada e erro de SSH; histórico de 60 amostras em `MachineDetailController`; coleta inicia ao entrar na aba e para ao sair/fechar.
**Camada / complexidade:** UI + controller · **Médio** — gráficos/sparklines e stream periódico com estados de erro.
**Dependências/riscos:** depende de SSH/metrics do guest; memória/histórico limitado a 60 pontos; não há gráfico de disco/I/O apesar do texto da ui-map.
**UX:** métricas atualizadas a cada 2 s; aviso quando machine não está rodando; erros não vazam para o erro global.

#### 62. Conjunto de diálogos de machine
**O que faz / onde vive:** `MachineCreateDialog` (nome, distro, CPUs, memória, disco, usuário, senha, user-data, isolado, mounts, isolar rede, agent, progresso/cancelar), `MachineResourcesDialog` (CPUs/memória/disco em GiB, aviso de disco só cresce/restart), `MachinePortsDialog`, `MachineSerialDialog`, `MachineUsbDialog`, `MachineSnapshotsDialog`, `MachineCloneDialog`, `MachineRenameDialog`, `MachineExportDialog`, `MachineImportDialog`, `MachineDeleteDialog` — todos em `src/gui/qml/pages/machines/`; validação cliente + chamadas via `MachineController`; erros inline e fechamento apenas no sucesso (quando aplicável).
**Camada / complexidade:** UI + controllers · **Médio** — muitos formulários/diálogos com validação espelhada e estados de job.
**Dependências/riscos:** duplicação de validações entre QML/controller/daemon pode divergir; diálogo de criação usa `AppSelect` de distros e campos texto; acessibilidade via `Accessible`.
**UX:** consistente com o design system (AppModal/AppFooter/AppPathField); foco/Enter/Esc; mensagens em pt-BR.

## 3. Matriz resumida

| Categoria | Funcionalidade | Complexidade | Dependência crítica | Observação |
|---|---|---|---|---|
| Ciclo de vida | Criação assíncrona (job/delta/cancel) | Alto | QEMU + cloud-init + cache + notificações | Orquestração central do domínio |
| Ciclo de vida | Validação de parâmetros/nomes/limites | Baixo | Regras próprias | Síncrona antes do job |
| Ciclo de vida | Disco qcow2, firmware e porta SSH | Médio | qemu-img + OVMF/AAVMF | Porta SSH única global |
| Ciclo de vida | Start/stop/restart | Médio | QMP + /proc + scopes | Stop em cascata com timeouts |
| Ciclo de vida | Remoção e cascata | Médio | Filesystem + SQLite + SSH config | Apaga disco/snapshots; valida path |
| Ciclo de vida | Linha de comando QEMU | Médio | Flags QEMU | Muitas opções/dispositivos |
| Ciclo de vida | Runtime QEMU/QMP/scopes | Alto | QMP, systemd-run, /proc | Base de todo o ciclo de vida |
| Ciclo de vida | Reconciliação e órfãos | Médio | /proc + SQLite | Executada no start do daemon |
| Imagens | Registry de distros pinadas | Baixo | URLs/checksums fixos | Só amd64 |
| Imagens | Download HTTP(S) libcurl | Médio | libcurl + rede | `.part` + rename, 0600 |
| Imagens | Cache/verificação de imagem | Médio | Disco + QLockFile | Verifica SHA-256/512 |
| Imagens | Firmware UEFI/arquitetura | Baixo | OVMF/AAVMF | arm64 sem imagem pinada |
| Recursos | Update CPUs/memória/disco | Médio | qemu-img resize | Offline; disco só cresce |
| Recursos | Defaults de criação (Config) | Baixo | Config `machines.*` | Nem todas as chaves têm efeito |
| Cloud-init | Seed ISO NoCloud | Alto | libarchive + crypt_r | Senha só como hash |
| Cloud-init | User-data/usuário/proxy | Médio | cloud-init do guest | Script de convidado por distro |
| SSH | Chave ed25519 por machine | Baixo | ssh-keygen | 0600/0644 reparados |
| SSH | Bloco em `~/.ssh/config` | Médio | Arquivo do usuário | Preserva terceiros; rollback |
| SSH | `machines.ssh` + CLI ssh/X11 | Médio | OpenSSH | Usa default se omitido |
| SSH | Terminal embutido/externo | Alto | QTermWidget + widget nativo | Sem equivalente pronto em GPUI |
| SSH | Agent forwarding | Baixo | SSH config + flag | Sem restart; aviso de segurança |
| Arquivos | Listar/baixar/enviar via SSH/SCP | Médio | ssh/scp | Síncrono, sem progresso |
| Arquivos | CLI files/pull/push | Baixo | RPC de arquivos | Timeout 600 s |
| Arquivos | Aba Files (file manager) | Médio | QML + controller + SCP | Download para `~/Downloads` |
| virtiofs | Validação de mounts | Médio | Filesystem host | Até 8; tags únicas |
| virtiofs | Ciclo do virtiofsd | Alto | virtiofsd + scopes | Processo/socket por mount |
| virtiofs | Wiring QEMU + UI (CLI sem flags) | Médio | QEMU vhost-user-fs | Editável só na criação |
| Snapshots | Listar/criar | Médio | qemu-img | Sempre offline; lock |
| Snapshots | Restaurar/remover | Médio | qemu-img | Destrutivo; restart |
| Snapshots | Diálogo + CLI + limitações | Médio | UI/RPC | Não vai em export/clone |
| Clone/rename | Clone | Alto | qemu-img convert | Job, cancelamento, nova identidade |
| Clone/rename | Rename | Médio | SSH config + Config | Atualiza default |
| Clone/rename | Machine default | Baixo | Config | Só CLI/RPC (sem GUI) |
| Portas | Modelo/validação global | Médio | Persistência + outras machines | SSH preservada; unicidade |
| Portas | hostfwd + restart | Médio | QEMU hostfwd | Linha QEMU imutável |
| Portas | Diálogo + CLI port | Médio | RPC ports | Aviso LAN; firewall manual |
| Console | Logs one-shot (console.log) | Baixo | Arquivo de log | Segurança de path |
| Console | Stream serial (polling) | Médio | Arquivo de log | Delta/reset; UTF-8 incremental |
| Console | UI Logs + CLI console | Médio | Streams + UI | Somente texto, sem VNC |
| Console | Portas seriais do host | Médio | sysfs/dev + QEMU | Restart; permissões do device |
| Export/import | Export `.tar.zst` | Alto | qemu-img + libarchive | Atomicidade, 0600, cancelamento |
| Export/import | Import `.tar.zst` | Alto | libarchive + validação | `force`, nova identidade |
| Export/import | Formato/manifesto/validação | Alto | Formato próprio | Limites e rejeição de links |
| Export/import | UI + CLI export/import | Médio | Streams de job | Fechamento/progresso |
| Isolado | Regras backend/QEMU | Médio | create/ports/QEMU/export | `restrict=on`, sem mounts/agent |
| Isolado | UI/CLI do modo isolado | Baixo | Formulário/flags | Backend revalida |
| Rede | Rede user-mode virtio-net | Médio | QEMU slirp | Sem bridge/tap/passt |
| K8s | Provisionamento da VM k3s | Alto | Criação de VM + SSH + instalador | Ubuntu 24.04; SANs TLS; kubeconfig |
| K8s | Ciclo de vida/status do cluster | Médio | Machine + SQLite + kubeconfig | Acoplado à VM |
| K8s | kubectl sobre SSH na VM | Médio | SSH + k3s | Logs/port-forward/delete |
| Outras | Métricas via SSH | Médio | `/proc` + `df` no guest | 2 s; histórico de 60 |
| Outras | Áudio PipeWire | Baixo | PipeWire + QEMU | Restart |
| Outras | Dispositivos USB | Médio | sysfs + permissões + QEMU | xHCI/usb-host; restart |
| Outras | Checks de setup/install-qemu | Baixo | Ambiente + gerenciador pacotes | Avisos não bloqueantes |
| Outras | Bandeja e barra de status | Baixo | SNI/Qt | Submenu Machines |
| Outras | Settings schema/defaults | Baixo | Config | Campos sem efeito (§5) |
| UI | Página Machines/catálogo/lote | Médio | Controller + QML | Seleção múltipla |
| UI | Inspetor lateral/cabeçalho/menu | Médio | QML + estados | Ações contextuais |
| UI | Overlay de detalhe | Alto | QWidget + QQuickWidget | Terminal embutido |
| UI | Aba Info | Baixo | Dados da machine | Toggle agent + listas |
| UI | Aba Stats | Médio | Stream + sparklines | 4 gráficos, 5 cards |
| UI | Diálogos de machine | Médio | QML + controllers | Validação espelhada |
| Suporte | S1 Persistência meta.json/SQLite | Médio | SQLite + arquivo | meta.json escrito e não lido (§5) |
| Suporte | S2 Locks/concorrência/cancelamento | Médio | Mutexes + subscriptions | `PODSTACK_CONFLICT` |
| Suporte | S3 Validações/limites/timeouts | Baixo | Regras + timeouts | Valores espalhados pelo domínio |
| Suporte | S4 Paths/permissões/symlinks | Médio | FS + SO | Sem helper/root |
| Suporte | S5 Segredos (senha/chaves/redaction) | Baixo | crypt + Config | Senha só no RPC |
| Suporte | S6 Eventos/estado/refresh GUI | Baixo | Notificações RPC | Refresh por prefixo `machines.` |
| Suporte | S7 Overrides de binários/env | Baixo | Variáveis de ambiente | Para dev/teste |
| Suporte | S8 Limpeza/rollback de falhas | Médio | FS + processos | Remove parciais |

## 4. Funcionalidades "invisíveis"/de suporte

#### S1. Persistência em `meta.json` e SQLite
- **O que faz / onde vive:** `MachineManager::persist` grava `machines/<id>/meta.json` atômico (0600, diretório 0700) e faz `upsert` em SQLite (`MachineStore`, WAL, foreign keys, 0600). Tabelas: `machines`, `machine_ports`, `machine_mounts`, `machine_serial_ports`, `machine_usb_devices`, `machine_settings`; banco compartilhado com builds/clusters/jobs/settings.
- **Camada / complexidade:** Backend · **Médio** — schema relacional + relatório de relações.
- **Dependências/riscos:** schema legado incompatível falha `open` (`PODSTACK_DB_ERROR`); `meta.json` é escrito mas não é lido em produção (ver §5); `machines.serialPorts`/`usbDevices` vêm das tabelas próprias.
- **UX:** invisível.

#### S2. Locks por machine, serialização e cancelamento
- **O que faz / onde vive:** `tryLockMachine` (recursive_mutex por ID) impede operações concorrentes na mesma machine (`PODSTACK_CONFLICT`); `m_archiveMutex` serializa export/import; `Subscription::cancel` é observado por download/qemu-img/create/export/import/clone; `QLockFile` por imagem no cache; mutex de stats e de virtiofs.
- **Camada / complexidade:** Backend · **Médio** — concorrência entre RPCs/GUI/CLI e limpeza.
- **Dependências/riscos:** locks em memória não protegem contra outro processo daemon (single instance); cancelamento não interrompe operações síncronas de update/snapshot.
- **UX:** erros de conflito orientam aguardar a operação atual.

#### S3. Validações, limites e timeouts
- **O que faz / onde vive:** limites espalhados em `MachineInternal`, `MachineFiles`, `MachineArchive`, `QemuRuntime`, `VirtiofsdProcess` e handlers: nomes RFC1123/63, snapshot `[A-Za-z0-9._-]{1,64}`, cpus 1..256, memória/disco ≥1 GiB, mounts ≤8, portas 1..65535/label ≤64, arquivo ≤1 TiB/2 TiB, entradas ≤8, listagem ≤2 MiB, console 512 KiB/2000 linhas, timeouts (qemu-img 60 s, flatten 30 min, listagem 15 s, transferência 10 min, stats 6 s, console 300 ms, SSH 3–5 s, stop 60/5/2/2 s).
- **Camada / complexidade:** Backend · **Baixo** — constantes e verificações locais.
- **Dependências/riscos:** limites duplicados em GUI/controller/daemon podem divergir; timeouts longos de RPC no cliente.
- **UX:** mensagens de erro com código e remediação.

#### S4. Segurança de caminhos, symlinks e permissões
- **O que faz / onde vive:** canonicalização e confinamento ao `machinesRoot` na remoção; rejeição de symlink para diretório da machine, `console.log` e chaves; validação de `..` em mounts/arquivos/arquivos de export; permissões 0600/0644/0700/0755; `XX` de arquivo em `.part`; nenhum uso de shell local; argumentos passados diretamente a processos.
- **Camada / complexidade:** Backend · **Médio** — superfície de segurança espalhada por arquivos, processos e archives.
- **Dependências/riscos:** path de socket virtiofsd limitado a 108 bytes; diretório de máquinas pode estar em caminho longo; check de symlink é baseado em `QFileInfo::isSymLink`.
- **UX:** erros de permissão/caminho aparecem no fluxo correspondente.

#### S5. Proteção de segredos
- **O que faz / onde vive:** senha só no corpo do `machines.create`, convertida para hash SHA-512 crypt (`crypt_r`) e nunca devolvida/logada; chave SSH privada nunca sai do daemon; `machines.ssh` expõe caminho, não conteúdo; detalhes de erro truncados (4 KiB); proxy do host não é logado; redaction global do core para tokens/senhas/chaves.
- **Camada / complexidade:** Backend · **Baixo** — regras de fluxo e formatação.
- **Dependências/riscos:** arquivo de export contém chave privada (0600); seed pode conter chave pública/hash; `QProcess` de ssh/scp expõe caminho da chave em argv do processo filho (não em logs).
- **UX:** campo de senha mascarado; avisos de segurança no agent e LAN.

#### S6. Eventos, estado e atualização da GUI
- **O faz / onde vive:** daemon notifica `machines.delta`, `machines.done`, `machines.stats.delta/error`, `machines.console.delta/error`; `Backend::onEvent` dispara refresh de máquinas para prefixo `machines.*`; `ControllerBase` mantém `actionActive`/`runningTargets`, emite `actionFinished`/erros e toasts; `MachineController` atualiza info/snapshots após ações; `MachineDetailController` limita consoles/históricos e limpa erros.
- **Camada / complexidade:** GUI/controller · **Baixo** — encanamento de eventos.
- **Dependências/riscos:** excesso de refresh pode gerar corrida (mitigado por coalescing/flag); eventos de stats/console podem chegar após fechamento e são descartados nos controllers.
- **UX:** feedback por toasts, spinners e banners; estado de lista prevalece sobre info desatualizada.

#### S7. Overrides de binários e ambiente
- **O que faz / onde vive:** resolução por `QStandardPaths::findExecutable` com overrides: `PODSTACK_VIRTIOFSD_BINARY`, `PODSTACK_SSH_CONFIG`, `PODSTACK_SSH_BINARY`, `PODSTACK_SCP_BINARY`, `PODSTACK_SYSTEMD_RUN_BINARY`, `PODSTACK_DISABLE_SCOPE`, `PODSTACK_SYSFS_USB`; `MachineManager::Options` injeta binários/root/porta/relógio em testes; `PODSTACK_CONTROL_SOCKET` isola daemon de dev.
- **Camada / complexidade:** Backend · **Baixo** — leitura de env/opções.
- **Dependências/riscos:** overrides são de dev/teste e não documentados ao usuário final; ausência de binário vira `PODSTACK_UNSUPPORTED` com remediação.
- **UX:** invisível (salvo em testes).

#### S8. Limpeza e rollback
- **O que faz / onde vive:** create remove diretório em falhas iniciais; start/stop falhos removem sockets e encerram virtiofsd; remove forçado limpa processos restantes; import usa staging e remove em falha; export usa `.part` e remove em cancelamento/erro; clone limpa diretório/store/SSH em falha/cancelamento; snapshots/update tentam reiniciar a machine mesmo em falha; reconcile limpa virtiofsd/remanescentes.
- **Camada / complexidade:** Backend · **Médio** — vários caminhos de falha assíncronos.
- **Dependências/riscos:** falhas de persistência após efeitos colaterais (resize/restart/SSH config) deixam estado divergente com aviso; `meta.json` e SQLite podem divergir se o processo morrer entre as duas escritas.
- **UX:** mensagens explicam o que já foi aplicado e recomendam ação manual.

## 5. Lacunas e ambiguidades encontradas

1. **`meta.json` documentado como fonte de verdade recuperável, mas não é lido em produção.** `MachineMetaFile::write` é chamado em `persist`, porém `MachineMetaFile::read` só aparece em testes. `list`/`get`/`getByName` leem exclusivamente o SQLite; não há reconstrução do índice a partir dos `meta.json` apesar do que dizem `architecture.md` e `data-model.md`.
2. **Settings sem efeito no código:** `machines.forwardPorts`, `machines.exposePortsToLan`, `machines.autoSuspend` e `machines.sshPortStart` existem no schema de `Settings.cpp` e em `settings.md`, mas nenhum código de machines os lê (o `MachineManager` usa `sshPortStart = 32222` default e o daemon o instancia sem `Options`). `machines.cpus` aceita 1..1024 no schema, mas o backend rejeita >256.
3. **Fluxo de criação divergente da documentação:** `architecture.md` §3.4 mostra o daemon aguardando SSH do guest (timeout 120 s) dentro de `machines.create`; no código, `MachineManager::create` retorna `running` assim que o QEMU publica pidfile/QMP, sem esperar cloud-init/SSH. A espera de SSH (120 s) existe apenas no `K8sManager`.
4. **QMP documentado com mais operações do que implementado:** o ADR-0003 fala em start/stop/reset/query; `QmpClient` implementa apenas `query-status`, `system_powerdown` e `quit` (não há `system_reset`); start é lançamento de processo, não comando QMP.
5. **arm64 parcial:** `QemuCommand`, `resolveFirmware`, AAVMF e `normalizeArch` aceitam `arm64`, mas `DistroRegistry` só tem imagens `amd64` e rejeita outras arquiteturas; não há flag `--arch` no CLI nem seletor na GUI. Testes (`qemuCommandArm64`) cobrem apenas a linha de comando.
6. **CLI de criação incompleto:** `machine create` não tem flags de mounts (limitação declarada no CHANGELOG), nem de senha (por design), nem de arquitetura; defaults de CLI (2 CPUs/4 GiB/20 GiB) são fixos em vez de ler Config, enquanto o RPC omite campos para herdar Config.
7. **Machine default sem representação na GUI:** `machines.default` é exposto só via RPC/CLI; não há indicador ou ação na página/inspetor.
8. **Console e stats sem correspondência completa na UI:** `machines.console.read` e `machines.stats` (one-shot) existem no RPC, mas a GUI usa apenas subscribe; não há CLI para `machines.stats`. O `ui-map.md` descreve sparklines de “disco e I/O”, mas `StatsTab.qml` só tem sparklines de CPU, RAM, Rede↓ e Rede↑ (disco e I/O ficam em cards).
9. **Tray documentado como pendente em `ui-map.md` (linha 463), mas implementado:** `Tray.cpp` já tem submenu Machines com start/stop/restart/SSH/abrir.
10. **Snapshot sem preservação em export/import/clone** (documentado no CHANGELOG e no diálogo) e **sem VNC/console gráfico** (documentado). O código confirma: `qemu-img convert` achata o qcow2 e não há opções gráficas na linha QEMU (`-display none`).
11. **Divergência de dados entre `meta.json` e SQLite:** `persist` grava primeiro o arquivo e depois o SQLite; se o segundo falhar após o primeiro, `meta.json` fica mais novo que o índice. Além disso, o schema SQLite não faz migração de banco legado (`CREATE TABLE IF NOT EXISTS` falha em tabelas incompatíveis; teste `machineStoreLegacySchema` cobre o erro).
12. **`machines.ports.set` em modo isolado:** a validação de `isolated` + `exposeLan` ocorre antes de lock/validação global; mensagem orienta desativar `exposeLan` ou recriar sem modo isolado. Não há edição do flag `isolated` após a criação.
13. **Porta SSH / `hostfwd` e metadados antigos:** `specFor` sintetiza a porta SSH quando `ports` está vazio, mas `setPorts` também sintetiza; a validação global considera portas SSH de todas as machines. Comportamento coberto por testes, porém sutil para reimplementação.
14. **`MachineFiles` valida caminhos remotos apenas quanto a controles/absolutos?** O código remoto usa `ls`/`scp` com escape de shell e o caminho remoto não é canonicalizado no guest; a validação de `..` local é do lado host. Vale revisar ao portar para não introduzir injeção.
15. **Serviços de rede do k3s:** `K8sManager` usa `sudo k3s kubectl` via SSH e lê `k3s.yaml` com `sudo cat`; o instalador k3s é baixado por `curl` na VM. Isso não é coberto por helper/assinatura e depende de rede/sudo no guest — risco de supply chain e de disponibilidade.
16. **Cobertura de testes:** `test_machines.cpp` cobre registry, cache/download, seed, QEMU, QMP, runtime, virtiofsd, ciclo de vida, portas, serial, USB, áudio, snapshots, export/import, clone, SSH/files/stats e reconciliação, com muitos testes de erro; `test_gui`, `test_terminal`, `test_cli`, `test_rpc`, `test_tray` cobrem controllers e diálogos. Não foi encontrada suíte para o `MachineDetailDialog` quanto ao terminal embutido em ambiente real (os testes usam mocks/estruturas).
