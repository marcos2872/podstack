# 11 — Machines (QEMU/KVM) em Rust

> **Branch:** `port/machines` · crate `crates/podstack-machines` · interface congelada
> `MachinesService::new()`, `MachinesService::with_data_dir()`, `RpcService` e `METHODS`.
> Domínio 100% rootless; nenhum método usa helper, polkit ou `sudo`.

## 1. Arquitetura da crate

| Módulo | Responsabilidade |
|---|---|
| `lib.rs` | `MachinesService` + dispatch JSON-RPC dos 40 métodos `machines.*`, jobs assíncronos em memória e subscriptions |
| `manager.rs` | Orquestração de ciclo de vida, portas, snapshots, clone, export/import, default, rename, USB/serial/áudio e reconciliação |
| `store.rs` | Persistência em `data_dir` (`machines.json` + `<id>/meta.json` + `<id>/config.json`), permissões `0700`/`0600` e descoberta tolerante de metadados legados do app C++ (D12) |
| `model.rs` | `MachineMeta`, `MachinePort`, `MachineMount`, `MachineUsbDevice`, `MachineSnapshot`, `DistroImage` (schema compatível com o C++) |
| `distro.rs` | Catálogo cloud pinado (amd64 e arm64, todos com checksum SHA-256/SHA-512 e tamanho), cache em `cache/images` com sidecar, lock `.lock` com PID/timestamp (lock órfão de PID morto/antigo é recuperado), `.part`, verificação obrigatória de tamanho+checksum (rejeita pin ausente/adulterado) e download via `curl` |
| `cloudinit.rs` | `user-data`/`meta-data`/`network-config` e escritor ISO9660 próprio (`cidata`, Rock Ridge `SP`/`RR`/`PX`/`NM`), sem `genisoimage`/`libarchive`; senha vira hash `$6$` via `libcrypt` e nunca vai para argv/log |
| `qemu.rs` | Builder de argv QEMU, firmware OVMF/AAVMF, spawn direto (scope systemd opcional), pidfile, validação por `/proc`, QMP de start/stop e helpers `qemu-img` |
| `qmp.rs` | Cliente QMP JSON-lines sobre Unix socket (`qmp_capabilities`, `query-status`, `system_powerdown`, `system_reset`, `quit`, eventos ignorados) |
| `virtiofs.rs` | Um `virtiofsd` por mount, socket no diretório da VM (limite 108 bytes), pidfile, cleanup/rollback e fallback 9p quando o binário falta |
| `ssh.rs` | Chave ed25519 (`ssh-keygen`), bloco gerenciado idempotente em `~/.ssh/config`, `files.*` via SSH/SCP com `BatchMode=yes`, `exec` one-shot sem shell local, parsing/coleta de stats |
| `archive.rs` | Export/import `.tar.zst` (`podstack.machine/1`) com tar mínimo próprio + `zstd`, checksums SHA-256, extração segura (sem `..`/links/entradas desconhecidas) e arquivo `0600` |

## 2. Diretório de dados e migração (D12)

- Default: `paths::data_dir().join("machines")` (`MachinesService::with_data_dir` sobrescreve).
- Índice: `<data_dir>/machines.json` (`{version:1, machines:[...]}`). Cada VM tem
  `<data_dir>/<id>/{meta.json,config.json,disk.qcow2,seed.iso,id_ed25519,id_ed25519.pub,OVMF_VARS.fd}`.
- `meta.json`/`config.json` usam o schema camelCase do C++ (`distroVersion`, `memoryBytes`,
  `sshKeyPath`, `ports`, `mounts`, `serialPorts`, `usbDevices`, `audioEnabled`, ...).
- `load_all` lê o índice e também varre diretórios com `meta.json` (ou `config.json`), ignorando
  entradas inválidas. Metadados legados sem `ports` sintetizam a porta SSH (22/tcp) e caminhos
  relativos/ausentes são resolvidos para `disk.qcow2`/`seed.iso`/`id_ed25519` no diretório da VM.
- A reconciliação (`reconcile`, no start do serviço e em `list`/`get`) adota processos
  `podstack:<id>` vivos como `running`, corrige `running/starting/stopping` sem processo para
  `stopped` e encerra órfãos desta instalação; sockets/processos remanescentes de `virtiofsd`
  são limpos.
- Falhas ao reiniciar/redimensionar (update, set_ports, snapshots, clone/export) nunca deixam
  `state:"starting"`: o estado e a mensagem de erro são persistidos como `state:"error"` e o
  erro é propagado com remediação; `update` com falha de resize religa a VM anterior. Quando
  `persist` falha (ex.: `config.json` indisponível), o estado é gravado no índice via
  `commit_index`, mantendo `machines.json` coerente com o processo real (nunca `running`
  stale após falha de restart).

## 3. Métodos RPC

Shapes preservados de `docs/engineering/api-rpc.md` §4.6. Todos os 40 métodos de `METHODS`
estão implementados (não restam stubs `NOT_IMPLEMENTED`).

| Método | Result | Observações |
|---|---|---|
| `machines.distros` | `{items: DistroImage[]}` | Catálogo estático (ubuntu 24.04, debian 12, fedora 44 em amd64 e arm64) com checksum/tamanho pinados + `cached` (arquivo + sidecar válidos; revalida mtime/tamanho e re-hasheia o checksum quando os metadados mudam) |
| `machines.list` / `get` | `{items: Machine[]}` / `Machine` | `get` aceita ID ou nome; se `id` for um `jobId` conhecido devolve o `JobRecord` de polling |
| `machines.create` | `{jobId, subscriptionId, operationId, status}` | Validação síncrona (nome RFC1123, CPUs 1..256, memória/disco ≥1 GiB, arch/distro, isolated × mounts/agent) e job em thread; `progress` atualiza o `JobRecord` |
| `machines.cancel` | `{jobId, cancelled:true}` | Sinaliza o job ativo; checkpoints em download/disco/seed/start/export/import/clone; job inexistente → `PODSTACK_NOT_FOUND` |
| `machines.start/stop/restart` | `Machine` | `restart` aceita `force`; stop em cascata QMP (`system_powerdown` → `quit` → SIGTERM → SIGKILL) |
| `machines.delete` | `{deleted:true}` | Valida symlink/confinamento ao `data_dir`, remove disco/chaves/SSH config/default |
| `machines.update` | `Machine` | CPUs/memória/disco (disco só cresce, `qemu-img resize` offline com rollback/restart em falha) e `forwardSshAgent` (sem restart quando isolado) |
| `machines.rename` | `Machine` | Atualiza `meta.json`/SSH config com rollback e `machines.default` |
| `machines.default` | `{name}` | Lê/grava `machines.default` em `config.json` (`0600`); aceita ID/nome e persiste nome canônico |
| `machines.clone` | Job | Novo ID/porta/chave/MAC (`-uuid`), disco achatado (`qemu-img convert`), novo seed com a chave nova, só porta SSH, sem mounts; origem reiniciada ao final; rollback em falha/cancelamento |
| `machines.export` | Job | `.tar.zst` atômico (`<path>.part` 0600) com manifesto `podstack.machine/1`, disco achatado, seed e chaves; estágios `stopping/disk/archive/starting/done` |
| `machines.import` | Job | Extração segura em staging, valida formato/limites/checksums, novo ID/porta, preserva chave SSH do pacote, `force` substitui homônima; estágios `verify/metadata/done` |
| `machines.ports.list/set` | `{items}` / `Machine` | SSH sempre preservada; reenvio sem ids preserva ids/spec e lista idêntica é no-op (sem restart); validações de protocolo/label/ID e unicidade global hostPort/protocolo; `set` reinicia se rodando e mudou; isolado recusa `exposeLan` |
| `machines.logs` | `{lines: string[]}` | Lê só `console.log` regular/sem symlink/confinado; últimos 512 KiB, `tail` 1..2000 (default 200) |
| `machines.console.read` | `{id, data}` | Mesmo arquivo, UTF-8 lossy, `tailBytes` default 64 KiB/máx 512 KiB |
| `machines.console` | `{id, data}` | Leitura one-shot limitada (igual a `machines.console.read`) ou follow limitado por `followSeconds` ≤ 30 s; sem subscription/`unsubscribe` no transporte atual |
| `machines.ssh` | `{host, port, user, identityFile, forwardAgent}` | Repara chave `0600`, garante bloco SSH, nunca devolve conteúdo da chave |
| `machines.exec` | `{exitCode, stdout, stderr, truncated}` | `argv` sem shell local, cada argumento escapado para o shell remoto, `user?`, `workDir?`, `timeoutSeconds` 1..120 (default 30), cap 1 MiB por stream |
| `machines.files.list/download/upload` | shapes do contrato | `ssh`/`scp` com `IdentitiesOnly=yes`, `StrictHostKeyChecking=accept-new`, `BatchMode=yes`, `UserKnownHostsFile` próprio; timeouts 15 s / 600 s |
| `machines.snapshots.list/create/restore/remove` | shapes do contrato | `qemu-img info -U --output=json` / `snapshot -c/-a/-d`; nomes `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$`; VM parada antes e reiniciada depois |
| `machines.serial.list/attach/detach` | shapes do contrato | Enumera `/dev/ttyUSB*`, `ttyACM*`, UARTs `ttyS*` reais via sysfs; unicidade global; restart se rodando |
| `machines.usb.list/attach/detach` | shapes do contrato | Enumera `PODSTACK_SYSFS_USB` ou `/sys/bus/usb/devices` (sem hubs); unicidade global; restart |
| `machines.audio.set` | `Machine` | Persiste `audioEnabled` e reinicia se rodando (`-audiodev pipewire` etc.) |
| `machines.stats` | `MachineStats` | SSH one-shot fixo (`/proc/stat`, `meminfo`, `net/dev`, `diskstats`, `df`), timeout 6 s, machine precisa `running` |
| `machines.stats` | `MachineStats` | Coleta one-shot via SSH (sem thread de polling; `machine stats --interval` é rejeitado como flag desconhecida) |

### Jobs e polling

Como o `RpcService`/daemon atuais não expõem um canal de notificações, os jobs
`create/export/import/clone` retornam `{jobId, subscriptionId, operationId, status}` e mantêm um
`JobRecord` em memória consultável por `machines.get {id: jobId}`:

```json
{
  "jobId": "machine-create-...",
  "operationId": "op-...",
  "kind": "create|export|import|clone",
  "status": "queued|running|succeeded|failed|cancelled",
  "stage": "image|disk|seed|starting|running|...",
  "progress": 0,
  "result": { "machine": { ... }, "path": "...", "name": "..." },
  "machine": { ... },
  "error": { "code": "PODSTACK_CONFLICT", "message": "...", "data": { ... } }
}
```

`machines.cancel` só aceita jobs ainda ativos (`PODSTACK_NOT_FOUND` depois de terminar).
Sem canal de notificações no transporte NDJSON atual, `machines.console` (one-shot ou follow
limitado) e `machines.stats` são coletas síncronas; não há `machines.console.delta`/`machines.stats.delta`.
Handlers síncronos de máquina rodam em thread dedicada (`spawn_machine_blocking`) para não bloquear
workers Tokio do daemon.
Operações mutáveis são serializadas por `MachineLocks` (por VM) + `state_lock` (nome/porta/
persistência) e `reconcile` é throttled (5 s) e ignora VMs em transição/`LockGuard`.

## 4. Erros e redaction

- Códigos estáveis: `PODSTACK_INVALID_PARAMS` (`-32602`), `PODSTACK_NOT_FOUND`,
  `PODSTACK_CONFLICT`, `PODSTACK_PERMISSION_DENIED`, `PODSTACK_TIMEOUT`,
  `PODSTACK_CANCELLED`, `PODSTACK_UNSUPPORTED`, `PODSTACK_ENGINE_UNAVAILABLE`,
  `PODSTACK_INTERNAL` (também usado para E/S porque `podstack-protocol` ainda não tem código
  numérico próprio para `PODSTACK_IO_ERROR`).
- `data` carrega `{detail, remediation}` quando aplicável.
- Senha nunca é persistida/logada (apenas hash `$6$` no seed); chaves nunca saem em respostas
  (só caminho em `machines.ssh`/`Machine`), e segredos não entram em `JobRecord`.

## 5. Overrides de ambiente (dev/testes)

- Binários: `PODSTACK_QEMU_BIN`, `PODSTACK_QEMU_IMG_BIN`, `PODSTACK_SSH_BIN` (legado
  `PODSTACK_SSH_BINARY`), `PODSTACK_SCP_BIN` (`PODSTACK_SCP_BINARY`),
  `PODSTACK_SSH_KEYGEN_BIN` (`PODSTACK_SSH_KEYGEN_BINARY`), `PODSTACK_VIRTIOFSD_BIN`
  (`PODSTACK_VIRTIOFSD_BINARY`), `PODSTACK_ZSTD_BIN`, `PODSTACK_CURL_BIN`.
- Firmware: `PODSTACK_OVMF_CODE`, `PODSTACK_OVMF_VARS`.
- Caminhos/limites: `PODSTACK_SSH_CONFIG`, `PODSTACK_MACHINE_IMAGE_CACHE`,
  `PODSTACK_MACHINE_IMAGE_FIXTURE`, `PODSTACK_SYSFS_USB`,
  `PODSTACK_MACHINE_SSH_PORT_START`, `PODSTACK_MACHINE_START_TIMEOUT_MS`,
  `PODSTACK_MACHINE_POWERDOWN_TIMEOUT_MS`, `PODSTACK_MACHINE_QUIT_TIMEOUT_MS`,
  `PODSTACK_MACHINE_TERM_TIMEOUT_MS`, `PODSTACK_MACHINE_KILL_TIMEOUT_MS`,
  `PODSTACK_VIRTIOFSD_TIMEOUT_MS`, `PODSTACK_USE_SCOPE`, `PODSTACK_DISABLE_SCOPE`.
- `PODSTACK_USE_SCOPE=1` (ou `PODSTACK_SYSTEMD_RUN_BINARY` definido) tenta
  `systemd-run --user --scope --collect --quiet --unit=...` antes do spawn direto do QEMU.

## 6. Limitações conhecidas

- Notificações de delta/done/console/stats dependem do daemon/MCP plugar um canal de eventos;
  hoje jobs são polláveis por `machines.get {id: jobId}` e subscriptions ficam sem deltas.
- `machines.exec` usa o shell remoto do OpenSSH (cada argumento é citado com single quotes);
  não é um exec direto sem shell no guest.
- Clone gera nova chave SSH e novo seed padrão (não preserva `userData`/senha personalizados da
  origem); mounts e snapshots internos não são copiados (disco é achatado).
- Import preserva a chave SSH do pacote (credencial), mas não recria snapshots internos nem
  mounts; `force` remove a machine homônima.
- Fallback de mounts sem `virtiofsd` usa `-virtfs` (9p) no QEMU; mounts continuam restritos a
  8, tags únicas e diretórios host existentes/canonicalizados.
- Modo isolado não é sandbox contra malware/QEMU: usa `-netdev user,...,restrict=on`, sem
  `exposeLan`, sem mounts e sem SSH agent forwarding; porta SSH continua em `127.0.0.1`.
- `serial.list`/`usb.list` dependem de `/dev` e sysfs reais (ou `PODSTACK_SYSFS_USB`); sem
  permissão nos devices o attach falha com `PODSTACK_INVALID_PARAMS`/erro de QEMU.
- Firmware UEFI é obrigatório no create/start (OVMF/AAVMF ou overrides de teste); sem KVM o
  QEMU cai para TCG automaticamente.

## 7. Testes herméticos

`cargo test -p podstack-machines` cobre, sem KVM/root:

- ISO cloud-init (estrutura `cidata`, conteúdo, permissões 0600, senha hash `$6$`, rejeições);
- store/migração de `meta.json` legado + tolerância a JSON corrompido;
- builder de argv QEMU, OVMF, 9p/virtiofs, USB/áudio/serial, qcow2 via `qemu-img` fake;
- QMP com servidor Unix mock (handshake, eventos, erro, `system_powerdown`);
- ciclo de vida completo com QEMU/QMP/ssh-keygen/ssh/scp/qemu-img fakes (create/start/stop/
  restart/update/ports/rename/default/delete), logs/console e proteção contra symlink;
- snapshots, export/import `.tar.zst` (roundtrip, `0600`, path traversal, symlink, checksum),
  clone com nova chave/porta e rollback;
- virtiofsd fake (socket/pid/cleanup);
- parsing de listagem `ls`, métricas `/proc`, validações de nome/caminho/porta e erros.
