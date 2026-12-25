# 10 — Engine (crate `podstack-podman`)

> Implementação do domínio ENGINE (containers, imagens, volumes, redes, pods, Compose, builds,
> logs/stats/exec/arquivos/eventos) sobre a API **Libpod REST** do Podman, em conformidade com as
> decisões D2 (Podman-only), D7 (Compose básico, build single-plataforma, pods, prune com prévia +
> export/import de volumes, LAN sem helper) e D8 (sem privilégio/helper).
>
> Interfaces congeladas mantidas: `EngineService::new(socket)`, `RpcService` e `METHODS`
> (`docs/port/09-workspace.md`). O daemon continua respondendo **uma** resposta por requisição;
> não há notificações de servidor nesta fase.

## 1. Arquitetura

- `crates/podstack-podman/src/client.rs`: cliente HTTP/1.1 via **reqwest com Unix socket**
  (`ClientBuilder::unix_socket`), sem TCP. Descobre a versão da API em `GET /_ping`
  (`libpod-api-version`/`api-version`) e prefixa os caminhos em `/{vN}/libpod/...` (ou `/libpod`
  quando o header não vem). Timeout de conexão 2 s, timeout padrão 30 s (por requisição), teto de
  corpo JSON 32 MiB.
- `containers.rs`, `images.rs`, `volumes.rs`, `networks.rs`, `pods.rs`, `compose.rs`, `builds.rs`,
  `logs.rs`, `events.rs`, `exec.rs`, `files.rs`, `archive.rs`, `util.rs`: handlers por domínio.
- `archive.rs`: tar de contexto de build, tar.zst de volumes e cópia host (bloqueantes via
  `spawn_blocking`).
- Redaction: mensagens/detalhes vindos do engine passam por `podstack_core::redact_str`; nada de
  logs de tokens/senhas. `inspect`/`env` continuam retornando o JSON bruto do Libpod (a redaction
  de perfil agente é responsabilidade da camada de política/MCP).

### 1.1 Mapeamento de erros

| Origem | `RpcError` | `error.data` |
|---|---|---|
| HTTP 400/422 | `PODSTACK_INVALID_PARAMS` (-32602) | `detail` (mensagem/cause do Libpod) |
| HTTP 401/403 | `PODSTACK_PERMISSION_DENIED` (-32004) | `detail` |
| HTTP 404 | `PODSTACK_NOT_FOUND` (-32002) | `detail` |
| HTTP 409 | `PODSTACK_CONFLICT` (-32003) | `detail`; `remediation` quando há sugestão |
| HTTP 408/504, timeout local | `PODSTACK_TIMEOUT` (-32005) | `detail`; `retryable:true` |
| HTTP 500 | `PODSTACK_INTERNAL` (-32603) | `detail` |
| HTTP 502/503, socket ausente/recusa, falha de transporte | `PODSTACK_ENGINE_UNAVAILABLE` (-32001) | `detail` com socket; `retryable:true` |
| JSON inválido na resposta | `PODSTACK_INTERNAL` (-32603) | `detail` |

Códigos de domínio customizados vão em `data.code` (o código numérico continua na faixa PodStack):

| `data.code` | Onde |
|---|---|
| `PODSTACK_IMAGE_NOT_FOUND` | `containers.create`/`duplicate` com imagem ausente (`error_code()` numérico = `PODSTACK_NOT_FOUND`; `data.detail` = referência) |
| `PODSTACK_COMPOSE_PROVIDER_MISSING` | Compose sem provider (`error_code()` numérico = `PODSTACK_NOT_IMPLEMENTED`/UNSUPPORTED) |
| `PODSTACK_COMPOSE_ERROR` | falha do processo provider Compose (exit != 0/início) |
| `PODSTACK_MULTI_PLATFORM_UNSUPPORTED` | `builds.start` com 2+ plataformas (D7) |
| `PODSTACK_CONTEXT_TOO_LARGE` | contexto de build > 512 MB |
| `PODSTACK_IO_ERROR` / `PODSTACK_ARCHIVE_ERROR` | filesystem/tar/zstd no host |

Observação: `PODSTACK_UNSUPPORTED` (-32010) é mapeado para o nome simbólico
`PODSTACK_NOT_IMPLEMENTED` por `podstack_protocol::error::code_name`; por isso
`containers.exec` com `tty:true` e builds multi-plataforma retornam `error_code()` ==
`PODSTACK_NOT_IMPLEMENTED` e `data.code` específico quando aplicável.

## 2. Métodos implementados

Todos os nomes de `METHODS` são tratados (nenhum stub `NOT_IMPLEMENTED`). `system.df`,
`system.stats.subscribe/unsubscribe` e `builds.prune` vivem no `EngineService`; os demais
`system.*` (doctor/report/disk/emulation/logs/engineStart) no `BuiltinService`. Não há método
`docker.*` no contrato congelado.

### 2.1 Containers

| Método | Comportamento / resultado |
|---|---|
| `containers.list` | `{all?, state?, filter?, labels?, limit?, offset?}` → `{items, total}`; item `{id,name,image,state,status,created,health,ports,labels}` normalizado do Libpod. `state=stopped` inclui tudo que não é `running`; `labels` filtra por igualdade de todas as chaves; `limit` 0 = sem limite (máx. 1000); `total` é o total filtrado antes da página. |
| `containers.get` | `{id}` (aceita nome/prefixo de ID) → item do list; 404 → `PODSTACK_NOT_FOUND`. |
| `containers.inspect` | `{id}` → `{id, json}` (JSON bruto `/containers/{id}/json`). |
| `containers.create` | Opções do diálogo (ver abaixo) → `{id, started, exposeLan, warnings, firewallInstructions}`. Valida imagem local, nome, portas 1–65535 sem duplicar `hostPort/proto`, mounts absolutos existentes sem `..`, CPUs ≤1024, memória ≤1 TiB; conflito de nome → `PODSTACK_CONFLICT` com sugestão `nome-2` em `remediation`. |
| `containers.duplicate` | `{id, name?}` → `{id, source, started}`; copia imagem, comando (`Config.Cmd`), workdir, user, env, port bindings, mounts e labels (não copia restart/limites/privileged/readOnly/init, igual ao daemon C++). |
| `containers.exposeLan` | `{id, expose}` → `{id, expose, ports, applied:false, warnings, firewallInstructions}`. **Modo sem helper**: valida portas publicadas em `0.0.0.0` (tcp/udp), não executa firewall/root. Binds em loopback/IP fixo → `UNSUPPORTED` com remediação de recriar. |
| `containers.start/stop/restart/pause/unpause/kill` | `{id,...}` → `{id, ok:true}`. `stop/restart` aceitam `timeoutSeconds` (default 10, 0–3600 → query `t`); `kill` aceita `signal`. |
| `containers.remove` | `{id, force?, volumes?}` → `{id, ok:true}` (sem fechamento de firewall: nada foi aberto). |
| `containers.rename` | `{id, name}` → `{id, ok:true}`. |
| `containers.checkpoint` / `restore` | Best-effort nos endpoints Libpod (`/checkpoint?keep=false&leaveRunning=&tcpEstablished=`, `/restore?tcpEstablished=`); depende de CRIU no host. |
| `containers.top` / `changes` | `{id}` → `{id, titles, processes}` / `{id, changes:[{path, kind}]}`. |
| `containers.export` | `{id, path}` → `{id, path, size}`; stream direto para arquivo (timeout 600 s, teto 8 GiB). |
| `containers.commit` | `{id, repo, tag?, message?}` → `{id, imageId}`. |
| `containers.files.list` | `{id, path?}` → `{path, entries:[{name,size,directory,mode,modified}]}` via `/archive` (teto 256 MiB). |
| `containers.files.download` | `{id, path, destination}` → `{path, destination, size}`; valida tar e grava só o arquivo pedido. |
| `containers.files.upload` | `{id, path, sourcePath}` → `{path, sourcePath, ok:true}`; monta tar com o basename (≤512 MB) e envia `PUT /archive`. |
| `containers.logs.subscribe` | Coleta limitada (ver §3). |
| `containers.stats.subscribe` | Coleta N amostras (default 1) de `/containers/stats?stream=false&containers=id` (JSON bruto do Libpod). |
| `containers.exec` | One-shot não-TTY (ver §3.4). |

Payload de `containers.create` (chaves Libpod): `image`, `name`, `command[]`, `env{}`,
`portmappings[{host_ip,host_port,container_port,protocol}]` (`hostIp` explícito ou `127.0.0.1`;
`exposeLan` força `0.0.0.0`), `mounts[{type:"bind",source,destination,options:["rbind","ro"|"rw"]}]`,
`labels{}`, `work_dir`, `user`, `restart_policy`/`restart_tries` (só `on-failure`),
`netns:{nsmode:"bridge"}` + `networks:{<rede>:{}}`, `resource_limits.cpu.{quota,period}` (1.5 CPU →
quota 150000/period 100000), `resource_limits.memory.limit` (MB → bytes),
`read_only_filesystem`, `remove`, `init`, `privileged`. Aceita aliases camelCase/snake_case
(`workDir`/`work_dir`, `memoryMb`/`memory_mb`, `exposeLan`/`expose_lan`, `target` em mounts,
`env` como objeto ou lista `K=V`). Não injeta proxy/CA (CA/domínios fora do V1 por D3; sem helper).
`exposeLan:true` exige ≥1 porta tcp/udp (≤32), publica em `0.0.0.0` e devolve
`warnings` + `firewallInstructions` (firewalld/ufw) para execução manual; nunca executa root.

### 2.2 Imagens

| Método | Resultado |
|---|---|
| `images.list` | `{all?}` → `{items,total}`; item `{id,repoTags,digest,size,created,containers,dangling,labels}` (`dangling` = sem tags). |
| `images.get` / `inspect` | `{id}` → `{id, json}`. |
| `images.history` | `{id}` → `{id, items:[{id,created,createdBy,comment,size}]}`. |
| `images.tag` / `untag` | `{id, repo, tag?}` → `{id, repo, tag?, ok:true}`. |
| `images.remove` | `{id, force?}` → `{id, removed:true}`. |
| `images.prune` | `{all?, dryRun?}` → execução real `{reclaimedBytes, dryRun:false}`; com `dryRun`/`dry_run`/`preview`: **sem POST**, calcula prévia sobre `/images/json?all=true` → `{dryRun:true, all, reclaimedBytes(estimativa), items:[{id,repoTags,size,uniqueSize,dangling,unused}], count, total}`. `all=false` só imagens dangling sem containers; `all=true` todas sem containers. |
| `images.pull` | `{reference, platform?, maxLines?, timeoutSeconds?}` → coleta §3.3. |
| `images.push` | `{id, destination}` → coleta §3.3. |
| `images.export` | `{id, path}` → `{id, path, size}` (stream para arquivo). |
| `images.load` | `{path}` → `{path, ok:true}` (`multipart/form-data`, arquivo ≤2 GB). |
| `images.pull.unsubscribe` / `push.unsubscribe` | `{subscriptionId}` → `{subscriptionId, cancelled:false, note}`. |

### 2.3 Volumes

| Método | Resultado |
|---|---|
| `volumes.list` | `{items,total}` com `{name,driver,mountpoint,created,size,reclaimable,links,usageKnown,labels}`; tamanho/reclaimable/links vêm de `GET /system/df`; se o df falhar, campos vêm `null` e `usageKnown:false` (não inventa zero). |
| `volumes.create` | `{name?, driver?, options?, labels?}` → JSON bruto do Libpod (`Name`, `Mountpoint`, ...). |
| `volumes.remove` | `{name, force?}` → `{name, removed:true}`. |
| `volumes.prune` | `{}` → `{reclaimedBytes, dryRun:false}`; `{dryRun:true}` → prévia `{dryRun:true, reclaimedBytes(estimativa), items:[{name,size,reclaimable,links,inUse:false}], count, total, unknown}` (só volumes com `links == 0` e presentes no df; falha no `/system/df` retorna erro estável em vez de marcar tudo como livre). |
| `volumes.clone` | `{source, destination}` → `{source, destination, ok:true}`; destino existente → conflito; copia o conteúdo do mountpoint no host (preserva dirs/arquivos/symlinks). |
| `volumes.export` | `{name, path}` → `{name, path}`; tar+zstd (nível 3) do mountpoint, dirs 0755/arquivos 0644, ignora symlinks; rejeita `..` no destino. |
| `volumes.import` | `{name, path, force?}` → `{name, path, ok:true}`; cria o volume se não existir; volume existente sem `force` → `PODSTACK_CONFLICT`; rejeita caminhos absolutos, `..`, symlinks/hardlinks e aplica tetos de 100.000 entradas / 2 GiB descompactados (`PODSTACK_INVALID_PARAMS`). |
| `volumes.importHostPath` | `{name, sourcePath}` → `{name, sourcePath, ok:true}`; origem precisa ser diretório existente (sem `..`), copia aditivo para o volume (cria se faltar). |

### 2.4 Redes e pods

- `networks.list` → `{items,total}` com `{name,id,driver,interface,subnet,gateway,created,ipv6,dnsEnabled,internal,containers,labels}` (contagem de containers via `GET /networks/{nome}/json`, tolerante a falha).
- `networks.create` `{name,driver?,subnet?,gateway?,ipv6?,labels?}` → JSON bruto do Libpod; `networks.remove` `{name,force?}` → `{name,removed:true}`; `networks.connect` `{name|network, containerId, aliases?}` → `{name,containerId,ok:true}`; `networks.disconnect` idem sem aliases.
- `pods.list` → `{items,total}` `{id,name,status,created,infraId,containers,labels}`; `pods.create` `{name,labels?}` → JSON bruto; `pods.start/stop/restart` `{id}` → `{id,action,ok:true}`; `pods.remove` `{id,force?}` → `{id,removed:true}`.

### 2.5 Compose

- `compose.projects.list` → `{items,total}` agrupando containers pelos labels
  `com.docker.compose.{project,service,project.working_dir,project.config_files}`:
  `{name, workingDir, configFiles[], services:[{name, containerIds[], status}], status}`;
  `configFiles` tem fallback `compose.yaml|compose.yml|docker-compose.yaml|docker-compose.yml` no
  `workingDir`.
- `compose.up {projectPath, file?, detach?=true, service?|services?}`, `compose.down {projectPath, volumes?}`,
  `compose.restart|stop|start {projectPath, service?}` → `{projectPath, service, services, action, ok:true}`.
  `file` (absoluto ou relativo ao `projectPath`) precisa existir e é passado ao provider via `-f`.
  Timeout 600 s (`timeoutSeconds` opcional), lock por diretório (`CONFLICT` se já houver operação),
  `DOCKER_HOST=unix://<socket>`, `COMPOSE_ANSI=never`, sem shell.
- Provider resolvido e cacheado na ordem: `PODSTACK_COMPOSE_PROVIDER` (override) →
  `docker-compose` no PATH → `podman-compose` no PATH → `podman compose version` →
  `docker compose version` → plugin (`PODSTACK_DOCKER_COMPOSE_PLUGIN` ou
  `/usr/libexec|/usr/lib|/usr/local/lib/docker/cli-plugins/docker-compose`). Ausente →
  `PODSTACK_UNSUPPORTED` + `data.code=PODSTACK_COMPOSE_PROVIDER_MISSING` com remediação.
- `compose.logs.subscribe {project, service?, tail?=200, follow?, followSeconds?, maxLines?}` →
  coleta paralela por container (ver §3.2).

### 2.6 Builds (single-plataforma, D7)

- `builds.start {contextPath, dockerfile?=Dockerfile, tag, buildArgs?, platform?, platforms?,
  trigger?, maxLines?, timeoutSeconds?}` → executa **sincronamente** `POST /libpod/build?t=&dockerfile=&cache=true`
  com tar do contexto (≤512 MB, ignora `.git`/symlinks, perms 0755/0644) e devolve:
  `{buildId, subscriptionId, logPath, status:"success"|"failed"|"cancelled", imageId, error,
  durationMs, steps:<contagem>, lines:[texto extraído], events:[JSONs do stream], dropped,
  truncated}`.
  - `platforms` (array ou string) tem 1..8 entradas `os/arch[/variant]`; **2+** →
    `PODSTACK_UNSUPPORTED` com `data.code=PODSTACK_MULTI_PLATFORM_UNSUPPORTED` (D7).
  - Linhas `STEP n/m: nome` viram `steps` no registro; `aux.ID` captura `imageId`;
    `error`/`errorDetail.message` marcam `status:"failed"` (o resultado continua `Ok`, como o
    antigo `builds.done`; erros de validação/contexto continuam `Err`).
  - `builds.cancel {id}` cancela build em execução (cooperativo: fecha o stream/aborta; registro
    `cancelled`); build inexistente/inativo → `PODSTACK_NOT_FOUND`.
  - `builds.list {limit?=50, offset?}` → `{items,total}` (mais recentes primeiro; `total` é o total
    real do histórico); `builds.get {id}` → registro `{id, imageRef, status, startedAt, finishedAt,
    durationMs, trigger, contextPath, dockerfile, logPath, error, platforms[], steps:[{id,buildId,
    index,name,status,startedAt,finishedAt,logPath}]}`; `builds.remove {id}` → `{id,removed:true}`
    (cancela se ativo e apaga o log); `builds.unsubscribe {subscriptionId|id}` → cancela build ativo
    `{subscriptionId, cancelled:true|false}`.
  - Histórico é **em memória** por instância do daemon; o log é gravado best-effort em
    `$XDG_STATE_HOME/podstack/builds/<buildId>.log` (com `Paths::from_env`).

### 2.7 Eventos

- `events.subscribe {types?, since?, followSeconds?|durationSeconds?, maxLines?|limit?}` → coleta §3.2.
- `events.unsubscribe {subscriptionId}` → `{subscriptionId, cancelled:false, note}`.

## 3. Streams no modelo requisição/resposta

O daemon atual (fundação) responde **uma linha JSON-RPC por requisição**; não há como emitir
notificações `*.delta`/`event` durante a chamada. Para não inventar frames de servidor, todos os
métodos de stream fazem **coleta limitada** e devolvem o resultado numa única resposta. Os campos
`subscriptionId` são informativos (prefixo + timestamp + contador); `*.unsubscribe` é idempotente e
não há assinatura persistente (exceto `builds.unsubscribe`, que cancela um build ativo).

### 3.1 `containers.logs.subscribe`

- Params: `{id, tail?=200 (0..100000), follow?, followSeconds?≤10, maxLines?=1000 (máx. 10000),
  since?, timestamps?=true}`. `follow` default **false** se ausente; `follow=true` ou a presença de
  `followSeconds` habilita follow com janela (default 1 s, clamp 0–10 s). `followSeconds:0` desliga
  follow.
- Result: `{subscriptionId, id, lines: [{stream:"stdout"|"stderr", ts: string|null, line}], events: [],
  dropped, truncated, follow}`.
- Demux do framing Docker/Libpod de 8 bytes (`[stream,0,0,0,len_be32]`); resposta TTY/cru cai para
  texto em `stdout`. `timestamps=true` do Libpod tem o timestamp separado em `ts` e removido de
  `line`; blocos sem newline no fim da janela são emitidos como linha. Linhas acima de `maxLines`
  contam em `dropped` e marcam `truncated:true`; cada linha é limitada a 64 KiB.

### 3.2 `events.subscribe` e `compose.logs.subscribe`

- `events.subscribe`: janela `followSeconds`/`durationSeconds` default 1 s (clamp 0–10), `since`
  repassado ao Libpod, `maxLines`/`limit` default 200 (máx. 1000). Filtro local por `types`
  (`["container"]` casa `Type`; `["container.start"]` casa `Type.Action`). Result:
  `{subscriptionId, events:[objetos crus do Podman], lines:[linhas JSON cruas], dropped, truncated,
  windowSeconds}`. A janela encerrar sem EOF **não** marca `truncated`; `truncated` indica corte por
  `maxLines`/buffer.
- `compose.logs.subscribe`: params `{project, service?, tail?=200, follow?, followSeconds?≤10,
  maxLines?=500}`; busca logs dos containers do projeto em paralelo (JoinSet) e devolve
  `{subscriptionId, project, lines:[{project,service,containerId,stream,ts,line}], events:[],
  dropped, truncated}`. Sem containers do projeto → `PODSTACK_NOT_FOUND`. Ordenação determinística
  por `(service, containerId)`.

### 3.3 `images.pull` / `images.push` / `builds.start`

- `images.pull {reference, platform?, maxLines?=1000, timeoutSeconds?=600}` e
  `images.push {id, destination}` leem JSON-lines do Libpod e devolvem:
  `{subscriptionId, reference|id+destination, status:"done"|"error", error:string|null,
  lines:[linhas cruas], events:[objetos JSON parseados], dropped, truncated}`. Erros relatados pelo
  engine no stream (`{"error":"..."}`) viram `status:"error"` + `error` (não `RpcError`); falhas
  HTTP/transporte continuam `RpcError`.
- `builds.start` foi descrito em §2.6 (mesmo modelo: `lines` = texto extraído de
  `stream`/`error`/`status`, `events` = objetos JSON do stream).

### 3.4 `containers.exec` one-shot

- Params: `{id, cmd|command (string[] ou string), timeoutSeconds?=30 (1..300),
  maxOutputBytes?=1 MiB (1 KiB..16 MiB)}`. Cria exec com `Tty:false`, executa `POST /exec/{id}/start`
  (resposta HTTP multiplexada de 8 bytes) e lê `ExitCode` em `GET /exec/{id}/json`.
- Result: `{id, execId, exitCode, stdout, stderr, truncated, durationMs}`.
- Timeout → `PODSTACK_TIMEOUT` com `data` contendo `{stdout, stderr, truncated, durationMs}`.
- **Não suportado:** TTY interativo (`tty:true` → `UNSUPPORTED`, use terminal externo) e `stdin`
  (`stdin` não vazio → `UNSUPPORTED`). O fluxo usa a resposta HTTP normal (sem `Upgrade: tcp`);
  engines que exigem hijack explícito para `/exec/.../start` não são atendidos — use terminal
  externo nesse caso.
- `containers.exec` não é exposto como sessão; `containers.exec.create/write/resize/close` e
  `containers.exec.data/exit` continuam fora do contrato (§9 de `api-rpc.md`).

### 3.5 Stats

- `containers.stats.subscribe {id, intervalSeconds?=1 (1..60), samples?=1 (1..60),
  followSeconds?}` → `{subscriptionId, id, samples:[JSON bruto], samplesCount, dropped:0,
  truncated:false}`. Se `samples` não vier e `followSeconds` vier, `samples = ceil(followSeconds /
  intervalSeconds)` (clamp 1..60). Cada amostra é um `GET /containers/stats?stream=false&containers=id`.
  A formatação para strings do daemon C++ **não** é feita aqui; CLI/MCP devem interpretar o JSON
  bruto do Libpod.

## 4. Limitações e decisões conhecidas

- Streams não são persistentes nem canceláveis por `unsubscribe` (exceto build ativo); follow é
  limitado por `followSeconds` (≤10 s) e `maxLines`.
- Sem notificações de servidor: CLI/MCP devem consumir o array coletado e, para "seguir" de verdade,
  repetir a chamada (logs com `since`/tail apropriado) ou aceitar a janela curta.
- Exec interativo/TTY e stdin não existem no modelo atual; terminal externo é o caminho.
- Builds são single-plataforma (D7); multi-plataforma retorna `UNSUPPORTED`.
- Histórico de builds é em memória (perde no restart); logs ficam no state dir quando possível.
- Sem helper/polkit: `containers.create(exposeLan)` e `containers.exposeLan` apenas validam e
  orientam o firewall; `applied:false`. `containers.remove` não fecha firewall.
- Sem injeção de proxy/CA nos containers (CA/domínios fora do V1 por D3). `system.df` é
  implementado no `EngineService`; `builds.prune` remove builds finalizados e seus logs.
- `checkpoint`/`restore` são best-effort e dependem de CRIU; não há teste hermético para CRIU.
- Volumes clone/export/import/importHostPath acessam o mountpoint diretamente no host (rootless
  costuma funcionar; rootful pode falhar por permissão). Export/import usam tar+zstd em Rust
  (`tar` + `zstd`), com validação contra path traversal/symlink na importação.
- Coleta de logs/pull/build limita o total serializado a 4 MiB (`MAX_COLLECTED_BYTES`), marcando
  `dropped:true`/`truncated:true`; respostas acima do frame NDJSON de 8 MiB viram erro compacto
  `PODSTACK_RESPONSE_TOO_LARGE` no daemon sem derrubar a conexão.
- `images.load` e `containers.files.*` carregam o tar em memória com tetos (2 GB/512 MB/256 MiB);
  exports e downloads grandes usam stream direto para arquivo.
- Locks Compose são por processo (não entre daemons); o provider externo herda o ambiente do daemon
  apenas com `DOCKER_HOST`/`COMPOSE_ANSI` adicionados.

## 5. Testes

`cargo test -p podstack-podman` roda 11 testes herméticos em `tests/engine.rs` com um servidor
HTTP/1.1 mock sobre Unix socket (`tests/common/mod.rs`, `tempfile` + `tokio::net::UnixListener`):

- containers: list/filtros/paginação, get/inspect, ciclo de vida/rename/checkpoint/restore, top,
  changes, export, commit, create (payload completo + validações de imagem/nome + LAN sem helper),
  duplicate e exposeLan;
- logs: demux de 8 bytes (stdout/stderr/timestamps), limites `maxLines`, stats e unsubscribe;
- imagens: list/inspect/history, prune dry-run (sem POST) vs real, tag/untag, remove,
  pull/push (sucesso/erro), export/load multipart;
- erros: 404/409/403/500, redaction de `password`/`token`, socket ausente →
  `PODSTACK_ENGINE_UNAVAILABLE`;
- volumes: list com `/system/df`, prune dry-run/real, create, export/import `.tar.zst` roundtrip,
  import criando volume/conflito sem force, rejeição de tar com `..`, clone, importHostPath,
  rejeição de path traversal;
- redes/pods: CRUD e lifecycle; eventos com filtro/limite; arquivos (`/archive`) list/download/upload;
  exec one-shot com stdout/stderr demux e TTY rejeitado;
- compose: provider fake em PATH (args, `DOCKER_HOST`, `COMPOSE_ANSI`), projects.list por labels com
  fallback de config file, logs agregados/ordenação, provider ausente;
- builds: start via `/libpod/build` fake (tar do contexto, query `t`/`dockerfile`/`cache`/
  `platform`/`buildargs`, steps/aux/linhas/log em disco), list/get/remove/unsubscribe, falha do
  stream (`status:failed`), multi-plataforma rejeitado e cancel inativo.

Nenhum teste exige Podman/QEMU reais.
