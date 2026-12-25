# 07 — Camada de CLI agêntica (CLI completo, MCP e skill)

> Base: commit `7cafae4` (0.1.8, 2026-12-05). Escopo: mapear o CLI e o contrato JSON-RPC atuais,
> separar o que é **spec reaproveitável** do que é dívida, e desenhar o novo CLI em Rust para o app
> portado (Docker + VMs) com contrato estável para agentes, servidor MCP que usa esse CLI e skill
> instalável. Onde código e documentação divergem, **o código prevalece**.
> Documentos relacionados: [`../port/06-scope-proposal.md`](06-scope-proposal.md),
> [`../engineering/api-rpc.md`](../engineering/api-rpc.md),
> [`../engineering/cli-parity.md`](../engineering/cli-parity.md),
> [`../user/cli.md`](../user/cli.md), [`../engineering/security.md`](../engineering/security.md).

Legenda de classes usada neste documento: **R** leitura; **M** mutação idempotente/segura; **D**
destrutiva; **P** privilegiada/helper/polkit; **T** interativa/TTY; **S** streaming/assinatura.

---

## 0. Sumário executivo

- O desenho atual já é **headless**: GUI e CLI são clientes finos de `podstackd` via JSON-RPC 2.0
  sobre Unix socket (`$XDG_RUNTIME_DIR/podstack/control.sock`, dir `0700`, socket `0600`,
  `SO_PEERCRED`). Isso é excelente base para CLI/MCP: o MCP não deve falar Podman/QEMU direto.
- **CLI 0.1.8 real:** 27 comandos top-level (17 folhas diretas + 10 grupos), **108 folhas** de
  comando (sem contar aliases), saída humana por padrão, `--json`/`--format` esporádicos, sem flags
  globais, sem envelope de erro, sem `--dry-run`, sem `--no-input`, sem contextos. `docs/user/cli.md`
  descreve bem o código; `docs/engineering/cli-parity.md` é **aspiracional** e cita comandos que não
  existem no binário (`completion`, `reset`, `domain`, `docker`, `debug`, `machine run`, `kube
  pods/services`, `start/stop` top-level etc.).
- **Contrato RPC atual:** 155 nomes de método em `Daemon::handle` (143 operações + 12
  `*.unsubscribe`; inclui o alias `images.get`/`images.inspect`), 14 namespaces, `apiVersion = 1`.
  É uma boa spec de domínio (erros estáveis, jobs por canal, subscriptions com backpressure), mas
  faltam primitivas agênticas: jobs genéricos, `dry-run`, idempotência, aprovação/consentimento,
  auditoria, capabilities/schema, exec TTY/stream, paginação uniforme e `system.logs` remoto.
- **Recomendação:** manter JSON-RPC NDJSON + `apiVersion` como fonte de verdade, adicionar uma
  camada Rust `podstack-cli` com gramática noun-first + aliases legados, envelope JSON estável
  `{api,ok,data|error}`, JSONL para streams, exit codes completos, descoberta
  (`podstack capabilities`/`schema`), e um daemon com política de operações, aprovação, jobs,
  idempotência e auditoria. `podstack mcp serve` é um adaptador fino que executa o CLI com
  `--output json --no-input` e deriva as tools do schema.
- **Segurança:** o MCP roda como o mesmo uid do usuário; flags do CLI (`--yes`) **não autorizam
  nada** no daemon. A autorização precisa viver no daemon (classe da operação + política do perfil
  MCP + aprovação explícita na GUI/polkit), com auditoria redigida. "Acesso total" deve ser
  capability atrás de política, não um bypass.

---

## 1. Mapa do CLI atual (código 0.1.8)

### 1.1 Transporte, ambiente, auth e saída

| Item | Comportamento verificado |
|---|---|
| Socket | `$XDG_RUNTIME_DIR/podstack/control.sock`; `PODSTACK_CONTROL_SOCKET` sobrescreve e desliga o bootstrap systemd; `PODSTACK_PODMAN_SOCKET` sobrescreve o socket do engine |
| Ativação | `DaemonBootstrap` tenta `systemctl --user start podstack.socket` com throttle de 5 s; `PODSTACK_SYSTEMCTL`/`PODSTACK_USER_UNIT_DIR` são overrides de dev/teste |
| Protocolo | JSON-RPC 2.0, uma linha JSON por mensagem (NDJSON), `\n`; máximo 8 MiB por mensagem; timeout RPC padrão 30 s (`RpcClient`), streams sem timeout por padrão |
| Auth | `SO_PEERCRED`: uid do cliente deve ser igual ao do daemon; sem token, TLS ou TCP. O PID do peer é repassado ao helper para polkit (`callerPid`) |
| Vars agent-relevantes | `PODSTACK_CONTROL_SOCKET`, `PODSTACK_PODMAN_SOCKET`, `PODSTACK_LOG_LEVEL`, `PODSTACK_LOG_DIR`; `PODSTACK_COMPOSE_PROVIDER`, `PODSTACK_PODMAN_CLI`, `PODSTACK_SSH_CONFIG`, `PODSTACK_SSH_BINARY`, `PODSTACK_SCP_BINARY`, `PODSTACK_VIRTIOFSD_BINARY` afetam daemon/operações |
| Saída | Humana em pt-BR no stdout; `--json` só em alguns comandos, às vezes `{api:1,...}`, às vezes objeto cru do RPC; `--format table\|json` só em `ps` e `config show`; `--quiet` só em `ps`; erros em texto no stderr, sem JSON |
| Streams | `images pull/push`, `build`, `compose logs`, `machine console`, `kube start/stop`, `top` e jobs de machine imprimem texto; `top --json` e `system logs --json` têm formatos próprios; não há JSONL padronizado |
| Interatividade | Sem `--yes` global; só `update --install` e `config reset` leem stdin quando há TTY; em não-TTY falham com exit 2 quando pedem confirmação. Sem `--dry-run`, `--no-input`, `--context`, `--socket`, `--timeout` global |
| Contextos/auth | Não existe `podstack context`, perfis, scopes nem autorização por comando; `-c/--context` do `cli-parity.md` não existe no código |

**Exit codes reais vs. documentados:** `0` ok; `1` erro genérico/doctor/validate/update falho;
`2` uso/flag/confirmacão ausente; `3` somente `update --check` desatualizado; `6` consentimento/
polkit negado no update; `7` daemon/engine indisponível (`PODSTACK_DAEMON_UNAVAILABLE`/
`PODSTACK_ENGINE_UNAVAILABLE`); `8` timeout no update; `9` update cancelado.
**Importante:** `fail()` em `src/cli/Internal.cpp` só mapeia para `7` ou `1`; os códigos `4
NOT_FOUND`, `5 CONFLICT` e `6 PERMISSION` documentados **não são emitidos** pelo CLI atual.
`podstack exec` devolve o exit code remoto 0–255, colidindo com a tabela do próprio CLI.

### 1.2 Tabela de comandos existentes

| Comando (folhas) | O que faz / flags principais | RPC usado | Existe? | Paridade com a UI |
|---|---|---|---|---|
| `version`, `help` | Versão / ajuda; `--version`, `--help`, `-h` | — | Sim | — |
| `status` | Estado daemon/Podman; exit 1 se `state=error` | `system.status` | Sim (texto) | Parcial; status bar tem mais campos, sem JSON |
| `doctor` | Socket do daemon no cliente + socket Podman; exit 7 se daemon mudo, 1 se check falha | `system.doctor` | Sim (texto) | Parcial; `cli-parity` cita `--fix`/`--quiet`, ausentes |
| `report [--include-logs] [--json]` | Gera relatório redigido 0600 e imprime resumo ou conteúdo JSON | `system.report` | Sim | Sim (JSON é o arquivo do report, não envelope) |
| `update --check\|--install [--yes] [--json] [--channel] [--resume\|--clear-state]` | Check assinado (exit 3 se novo); install local via `UpdateRunner` + helper | `updates.check`; install **não** é RPC | Sim | Parcial; instalação fora do daemon, sem `--dry-run` |
| `top [--once] [--interval S] [--json] [--plain]` | Activity Monitor; contínuo até Ctrl+C; `--once` espera 2 amostras | `system.stats.subscribe` | Sim | Sim; JSON é JSONL de amostras cruas |
| `ps [--all\|-a] [--running\|-r] [--stopped\|-s] [--format table\|json] [--quiet\|-q]` | Lista containers; `--quiet` só nomes | `containers.list` | Sim | Sim (abas Todos/Rodando/Parados); sem `--filter`/`--limit` |
| `pause`, `unpause`, `kill [--signal S]` | Ciclo de vida parcial | `containers.pause/unpause/kill` | Sim (texto) | Sim |
| `checkpoint [--leave-running] [--tcp-established] [--json]`, `restore [--tcp-established] [--json]` | Checkpoint/restore CRIU | `containers.checkpoint/restore` | Sim | Sem UI; só CLI/RPC |
| `inspect <id\|nome>` | Imprime JSON bruto do container | `containers.inspect` | Sim (JSON) | Sim (aba Inspect) |
| `exec <id> -- <cmd...>` | Exec one-shot via hijack; imprime stdout e devolve exit code remoto | `containers.exec` | Sim | Parcial; sem TTY/stdin/stderr separado; GUI usa terminal `podman exec -it` |
| `images ls\|pull\|push\|rm\|prune\|history\|tag\|untag\|inspect\|export\|load` | `pull --platform`, `push --destination`, `rm/prune --force/--all`, `tag/untag <id> <repo:tag>`, `export/load` | `images.*` | Sim; **só `inspect` é JSON**; list/pull/rm/prune/history são texto | Lista/pull/tag/rm/prune/load têm UI; push/history/export não têm tela |
| `volumes ls\|create\|rm\|prune\|clone\|export\|import\|import-host` | `create --driver`, `rm --force`, `export/import --force` (`.tar.zst`) | `volumes.*` | Sim; **sem `--json`** | Parcial; export/import não têm UI; import-host sim |
| `networks ls\|create\|rm\|connect\|disconnect` | `create --subnet --gateway --driver --ipv6`; `connect/disconnect --alias` (repetível) | `networks.*` | Sim; **sem `--json`** | Sim; sem JSON |
| `pods ls\|create\|start\|stop\|restart\|rm [--force]` | CRUD básico de pods Podman | `pods.*` | Sim; **sem `--json`** | Sim; sem JSON |
| `compose ls\|up\|down\|restart\|stop\|start\|logs` | `up` sempre `detach=true`; `--volumes`; `logs` stream projeto/serviço | `compose.projects.list`, `compose.up/down/...`, `compose.logs.subscribe` | Sim; **sem `--json`** | Parcial; falta `--file`, `-d`, logs JSON, abrir YAML |
| `build <contexto> -t <tag> [-f Dockerfile] [--build-arg K=V] [--platform p1,p2]` | Build Libpod ou manifest list (2+ plataformas); imprime log | `builds.start` + deltas | Sim; **sem `--json`** | Sim (diálogo Builds); falta `--progress`/cancelamento explícito |
| `builds ls\|rm <id>` | Histórico SQLite (limit 50 fixo) e remoção | `builds.list/remove` | Sim; **sem `--json`**; sem `builds get/cancel` | Parcial; UI tem get/cancel/log |
| `machine list\|info\|logs\|console\|create\|start\|stop\|restart\|delete\|rename\|clone\|update\|default\|distros` | Lifecycle e dados; `console --tail --no-follow` (follow padrão); `create --cpus --memory --disk --user --user-data --isolate-network --forward-ssh-agent --isolated`; `update --cpus --memory --disk --forward-agent/--no-forward-agent` | `machines.*` | Sim; maioria `--json`; `create` não tem `--json` | Sim; **faltam `mounts` e senha** no create/update |
| `machine port ls\|add\|rm`, `serial list\|attach\|detach`, `usb list\|attach\|detach`, `audio on\|off`, `snapshot ls\|create\|restore\|rm` | Portas, serial, USB, áudio e snapshots qcow2; `port add --host --guest --udp --lan --label` | `machines.ports.*`, `machines.serial.*`, `machines.usb.*`, `machines.audio.set`, `machines.snapshots.*` | Sim; `--json` | Sim; `--json` |
| `machine ssh [id] [--x11\|-X] [--x11-trusted\|-Y] [-- cmd]` e `ssh` top-level | Abre `ssh` do host; usa default; `-A` se agent ativo | `machines.ssh` | Sim | Sim (terminal externo/embutido na GUI) |
| `machine files ls <id> [--path P] [--json]`, `machine pull <id> <remoto> <local>`, `machine push <id> <local> <remoto>` | Arquivos via SSH/SCP; `pull` guest→host, `push` host→guest | `machines.files.list/download/upload` | Sim; `ls` tem `--json`; pull/push `--json` | Sim; sem `files download/upload` separados (pull/push cobrem) |
| `kube info\|env\|start\|stop\|disable\|context [use]` | `kube info --json --cluster`; `env` imprime `export KUBECONFIG=...`; start/stop via jobs; context lê kubeconfig | `k8s.status`, `k8s.enable/disable`, `k8s.context.use`; context read é local | Sim (parcial) | Parcial; sem pods/services/logs/delete/port-forward/reset/cancel |
| `config show\|get\|set\|add\|remove\|reset\|schema` | `show/get/schema --json`; `set` valida tipo/faixa/enum; listas via add/remove; reset `--all --yes` | `settings.get/set/reset/schema` | Sim | Sim (Settings dirigido por schema); `--all` sem `--yes` em TTY pergunta |
| `setup [--check\|--status\|--validate\|--apply podman\|qemu\|components\|socket] [--caddy] [--docker-impact [--json]] [--remove-docker --yes]` | Status/checks/validate; apply inicia job e só imprime `jobId`; remove-docker destrutivo | `setup.status/check/validate/apply/dockerImpact/removeDocker` | Sim | Parcial; sem follow/wait/cancel/complete no CLI |
| `system df [--detailed] [--json]`, `system disk [--json]`, `system emulation [--json]` | Uso/reclaim, disco e binfmt/FEX | `system.df`, `system.disk`, `system.emulation` | Sim | Sim |
| `system logs [--follow] [--since] [--level] [--component] [--json] [--export] [--clear]` | Lê logs locais do usuário; `helper/package` via `GetLogs`; export 0600 | **sem RPC** (LogReader local + helper para root) | Sim | Parcial; GUI tem dialog de logs; falta RPC remoto |
| `completion`, `reset`, `docker`, `docker migrate`, `debug`, `domain *`, `login/logout`, `start/stop/restart/logs` top-level, `machine run`, `machine mounts`, `machine files download/upload`, `kube pods/services`, `kube cancel`, `setup complete/cancel`, `config engine` | Citados em `cli-parity.md` ou `ui-map.md`, **não existem em `src/cli/main.cpp`** | — | **Não** | Gaps; ver §1.3 e §4 |

### 1.3 Gaps de paridade CLI ↔ UI (principais)

1. **Containers:** CLI não cria, inicia, para, reinicia, remove, renomeia, duplica, mostra logs/stats,
   lista arquivos/baixa/envia, faz `top/changes/export/commit` nem `exposeLan`; só tem
   `pause/unpause/kill/checkpoint/restore/inspect/exec`. A UI cobre quase tudo isso via RPC.
2. **Streaming e observabilidade:** sem `container logs/stats`, `machine stats`, `k8s logs`, eventos
   globais, follow de jobs de machine/setup; `top` só cobre stats do host/containers agregados.
3. **Machines:** faltam mounts no `create`, senha (por design não vai em argv), `machines.run` (não
   existe nem no RPC), `machines.cancel`, e flags de `create` para defaults/arquitetura (CLI envia
   2 CPUs/4 GiB/20 GiB fixos; daemon aplica defaults de settings se omitido).
4. **Kubernetes:** CLI tem só status/env/start/stop/context; RPC já tem pods/services/logs/delete/
   port-forward/reset/cancel e a UI expõe parte disso.
5. **Automação/robustez:** falta `--json` em listas e mutações, não há envelope de erro, exit codes
   4/5/6 não são emitidos, faltam `--dry-run`, `--wait`, `--timeout`, `--no-input`, `--context`,
   `--socket`, completions e paginação/filtros em listas.

---

## 2. Inventário do contrato RPC atual

### 2.1 Transporte, tipos e erros

- **Transporte:** JSON-RPC 2.0 sobre Unix socket; `system.hello {client,version,api}` →
  `{apiVersion,daemonVersion,podman:{apiVersion,socket,mode}}`; `api != 1` retorna
  `PODSTACK_API_MISMATCH`. `apiVersion` inteiro; campos novos são aditivos.
- **Limites:** mensagem 8 MiB; 32 conexões; 64 subscriptions/conexão; ~1.000 req/s (burst 2.000);
  timeout RPC padrão 30 s; operações longas usam jobs/subscriptions.
- **Listas:** maioria `{items,total}`; `containers.list` aceita `all/state/filter/limit/offset`;
  `builds.list` aceita `limit/offset`; imagens/volumes/redes/pods/machines/k8s não paginam.
- **Erros:** `{code,message,data:{code,detail,remediation,retryable,traceId}}`. Códigos JSON-RPC:
  `-32700 PARSE`, `-32600 INVALID_REQUEST`, `-32601 METHOD_NOT_FOUND`, `-32602 INVALID_PARAMS`,
  `-32603 INTERNAL`, `-32001 ENGINE_UNAVAILABLE`, `-32002 NOT_FOUND`, `-32003 CONFLICT`,
  `-32004 PERMISSION_DENIED`, `-32005 TIMEOUT`, `-32006 CANCELLED`, `-32007 VALIDATION`,
  `-32008 API_MISMATCH`, `-32009 HELPER_REQUIRED`, `-32010 UNSUPPORTED`, `-32011 CONSENT_REQUIRED`.
  Códigos de domínio adicionais no código: `PODSTACK_IMAGE_NOT_FOUND`, `PODSTACK_IO_ERROR`,
  `PODSTACK_INVALID_RESPONSE`, `PODSTACK_DAEMON_UNAVAILABLE`, `PODSTACK_HELPER_UNAVAILABLE`,
  `PODSTACK_UPDATE_MANIFEST`, `PODSTACK_UPDATE_SIGNATURE`, `PODSTACK_EXEC_FAILED`.
- **Jobs:** cada família tem canal próprio (`machines.delta/done`, `builds.delta/done`,
  `k8s.delta/done`, `setup.delta/done`); não existe `jobs.*` genérico. `machines.cancel`,
  `builds.cancel`, `k8s.cancel`, `setup.cancel` cancelam por id próprio; `setup.subscribe` retoma
  job por `jobId`.

### 2.2 Métodos por namespace (155 nomes)

| Namespace | Métodos (params → result resumido) | Streaming / notas |
|---|---|---|
| `system` (10) | `hello`, `status`, `doctor {deep?}`, `report {includeLogs?}`, `disk`, `engineStart`, `emulation`, `df {detailed?}`, `stats.subscribe {intervalSeconds?}`, `stats.unsubscribe {subscriptionId}` | `system.stats.subscribe` → `system.stats.delta/error`; `system.df` devolve `json` + `sections` + `totalReclaimableBytes`; `engineStart` só rootless; **não há `system.logs` nem `system.shutdown`** |
| `updates` (1) | `check {force?,channel?}` → `{status,currentVersion,latestVersion,updateAvailable,releaseUrl,notes,artifacts,cached,...}` | Sem instalação via RPC; `status` pode ser `ok/no-feed/disabled/unavailable/unconfigured` |
| `settings` (4) | `get {key?}`, `set {key,value}`, `reset {key?}`, `schema {}` | 88 chaves (87 sem chave embutida); `restartRequired`, validação no daemon |
| `containers` (28) | `list {all?,state?,filter?,limit?,offset?}`, `get {id}`, `inspect {id}`, `create {image,name?,command?,env?,ports?,mounts?,workDir?,user?,restartPolicy?,restartTries?,cpus?,memoryMb?,network?,labels?,remove?,init?,privileged?,readOnly?,exposeLan?,start?}`, `duplicate {id,name?}`, `exposeLan {id,expose}`, `start`, `stop {id,timeoutSeconds?}`, `restart {id,timeoutSeconds?}`, `pause`, `unpause`, `kill {id,signal?}`, `remove {id,force?,volumes?}`, `rename {id,name}`, `checkpoint {id,leaveRunning?,tcpEstablished?}`, `restore {id,tcpEstablished?}`, `top {id}`, `changes {id}`, `exec {id,cmd[]}`, `export {id,path}`, `commit {id,repo,tag?,message?}`, `files.list {id,path}`, `files.download {id,path,destination}`, `files.upload {id,path,sourcePath}` | `logs.subscribe {id,tail?,follow?}` → `containers.logs.delta/error` + `unsubscribe`; `stats.subscribe {id,intervalSeconds?}` → `containers.stats.delta/error` + `unsubscribe`; `exec` é one-shot (sem stdin/TTY/stderr separado); `export` síncrono até 600 s; `files` paths locais validados |
| `images` (14) | `list {all?}`, `get`/`inspect {id}`, `history {id}`, `remove {id,force?}`, `prune {all?}`, `tag {id,repo,tag?}`, `untag {id,repo,tag?}`, `pull {reference,platform?}`, `push {id,destination}`, `export {id,path}`, `load {path}` | `pull` → `images.pull.delta/done/error` + `images.pull.unsubscribe`; `push` → `images.push.delta/done/error` + `images.push.unsubscribe`; `get` e `inspect` são o mesmo handler |
| `volumes` (8) | `list`, `create {name?,driver?,options?,labels?}`, `remove {name,force?}`, `prune`, `clone {source,destination}`, `export {name,path}`, `import {name,path,force?}`, `importHostPath {name,sourcePath}` | Síncronos; clone/export/import podem ser longos (CLI usa 600 s) |
| `networks` (5) | `list`, `create {name,driver?,subnet?,gateway?,ipv6?,labels?}`, `remove {name,force?}`, `connect {name,containerId,aliases?}`, `disconnect {name,containerId}` | Sem inspect próprio; sem paginação |
| `pods` (6) | `list`, `create {name,labels?}`, `start`, `stop`, `restart`, `remove {id,force?}` | Sem logs/stats de pod |
| `compose` (8) | `projects.list`, `up {projectPath,detach?}`, `down {projectPath,volumes?}`, `restart/stop/start {projectPath,service?}`, `logs.subscribe {project,service?}`, `logs.unsubscribe` | `logs` → `compose.logs.delta {service,containerId,line}`; mutações síncronas (timeout cliente 10 min) |
| `builds` (6) | `start {contextPath,dockerfile?,tag,buildArgs?,platform?,platforms?,trigger?}`, `cancel {id}`, `list {limit?,offset?}`, `get {id}`, `remove {id}`, `unsubscribe` | `builds.delta {buildId,line}` + `builds.done {status,imageId,error,durationMs}`; multi-plataforma via CLI Podman; histórico SQLite |
| `machines` (39) | `distros`, `list`, `get {id}`, `create {name,distro,version?,arch?,cpus?,memoryBytes?,diskBytes?,user?,password?,userData?,isolateNetwork?,forwardSshAgent?,mounts?,isolated?}`, `cancel {jobId}`, `export {id,path,force?}`, `import {path,name?,force?}`, `clone {id,name}`, `rename {id,name}`, `delete {id,force?}`, `start/stop/restart`, `update {id,cpus?,memoryBytes?,diskBytes?,forwardSshAgent?}`, `default {name?}`, `logs {id,tail?}`, `console.read {id,tailBytes?}`, `console {id,tailBytes?}`, `console.unsubscribe`, `ssh {id}`, `files.list {id,path?}`, `files.download {id,path,destination}`, `files.upload {id,path,sourcePath}`, `ports.list {id}`, `ports.set {id,ports}`, `serial.list/attach/detach`, `usb.list/attach/detach`, `audio.set {id,enabled}`, `snapshots.list/create/restore/remove {id,name?}`, `stats {id}`, `stats.subscribe {id,intervalSeconds?}`, `stats.unsubscribe` | Jobs `create/export/import/clone` → `machines.delta/done` + `machines.cancel`; console → `machines.console.delta/error` (reset no primeiro delta); stats → `machines.stats.delta/error`; `stats`/`console` síncronos; `password` só no JSON-RPC (nunca argv/log); mounts só em `create` |
| `k8s` (14) | `status {cluster?}`, `enable {cpus?,memoryBytes?,diskBytes?}`, `cancel {jobId}`, `disable {force?}`, `reset`, `pods.list {namespace?}`, `services.list {namespace?}`, `logs.subscribe {namespace,pod,container?,tail?}`, `pod.delete {namespace,name}`, `service.delete {namespace,name}`, `portforward.start {namespace,pod,localPort,remotePort,resource?}`, `portforward.stop {id}`, `context.use {context}`, `logs.unsubscribe` | `enable/disable/reset` → `k8s.delta/done`; `logs` → `k8s.logs.delta/done`; port-forward → `k8s.portforward.delta/done`; status por SSH/kubectl |
| `setup` (10) | `status`, `check {deep?}`, `validate`, `dockerImpact`, `apply {action,components?}`, `removeDocker {confirm:true}`, `cancel {jobId}`, `complete {skipped?}`, `subscribe {jobId}`, `unsubscribe` | `setup.apply/removeDocker` → `setup.delta/done`; ações privilegiadas via helper; `removeDocker` exige `confirm:true` (`PODSTACK_CONFIRMATION_REQUIRED`/`CONSENT_REQUIRED`) |
| `events` (2) | `subscribe {types?}`, `unsubscribe {subscriptionId}` | Notifica `method:"event"` com objeto cru do Podman; **o código ignora `types`** apesar da doc citar filtro de tipos |

**Eventos de stream (notificações):** `containers.logs.delta/error`,
`containers.stats.delta/error`, `system.stats.delta/error`, `images.pull.delta/done/error`,
`images.push.delta/done/error`, `compose.logs.delta`, `builds.delta/done`,
`machines.delta/done`, `machines.console.delta/error`, `machines.stats.delta/error`,
`k8s.delta/done`, `k8s.logs.delta/done`, `k8s.portforward.delta/done`, `setup.delta/done`,
`event`. Backpressure descarta linhas antigas e envia `logs.dropped` quando aplicável.

### 2.3 O que falta no RPC em relação à UI/necessidade agêntica

| Lacuna | Situação atual | Proposta |
|---|---|---|
| Exec/interativo | Só `containers.exec` one-shot; GUI abre terminal via `podman exec -it` (fora do RPC); `exec.create/write/resize/close` só no §9 planejado | **novo** `containers.exec.start` com stdio/exit/timeout/cancel (não-TTY) e sessão TTY separada/opt-in; MCP só recebe a variante não interativa |
| `system.logs` remoto | CLI lê arquivos locais; não há RPC de logs do app | **novo** `system.logs {since?,level?,component?,follow?,cursor?,limit?}` com redaction no daemon |
| Jobs genéricos | Canais ad-hoc por família; sem listagem/consulta global | **novo** `jobs.list/get/wait/cancel` + `job.progress/done` (ou adaptar canais atuais) |
| Domínios/proxy | `api-rpc.md` §4.9 planejado e não implementado; UI também não expõe | **novo** somente se o escopo do produto portado incluir domínios/HTTPS |
| Máquinas | Não há `machines.run`; `mounts` não é alterável após create; sem mount update/fs stream | **novo** `machines.run` (one-shot não interativo) e `machines.mounts.set` se o porte mantiver mounts editáveis |
| Eventos/filtro | `events.subscribe` ignora `types` | Corrigir filtro e adicionar `since`/`cursor` |
| Paginação/filtros | Só containers e builds paginam | Padronizar `{limit,cursor}` e `{items,total,nextCursor}` em todas as listas |
| Agência/segurança | Sem `dryRun`, `idempotencyKey`, aprovação, escopo, `capabilities`, auditoria | **novo**: `system.capabilities`, `system.schema`, `consent.*`, `audit.query`, campos aditivos `dryRun`/`idempotencyKey`/`approvalToken` |
| Updates | `updates.install` não existe no RPC | **novo** se o MCP puder instalar (senão: CLI/GUI interativo apenas, por ser privilegiado) |
| K8s | RPC já tem pods/services/logs/port-forward; CLI não expõe | Expor no CLI (não é lacuna de RPC) |

---

## 3. Desenho do novo CLI Rust

### 3.1 Gramática, verbos e aliases

- **Forma canônica noun-first:** `podstack <recurso> <verbo> [argumentos] [flags globais]`.
  Recursos: `container`, `image`, `volume`, `network`, `pod`, `compose`, `build`, `machine`,
  `kube`, `port-forward`, `system`, `config` (alias `settings`), `context`, `event`, `job`, `setup`,
  `update`, `domain`, `audit`, `mcp`, `skill`, `schema`/`capabilities`.
- **Verbos canônicos:** `ls` (alias `list`), `get`, `inspect`, `create`, `start`, `stop`, `restart`,
  `pause`, `unpause`, `rm` (alias `remove`), `rename`, `duplicate`, `logs`, `stats`, `exec`,
  `files`, `export`, `import`, `prune`, `tag`, `untag`, `set`, `use`, `wait`, `cancel`, `install`,
  `uninstall`. Ações específicas (`expose-lan`, `import-host`, `port-forward`) são subcomandos
  explícitos, não flags genéricas.
- **Aliases legados** (para não quebrar scripts 0.1.8): `version`, `status`, `ps`→`container ls`,
  `pause/unpause/kill/checkpoint/restore/inspect/exec`→`container ...`, `images`→`image`,
  `volumes`→`volume`, `networks`→`network`, `pods`→`pod`, `machine`→`machine` (já singular),
  `config`→`config`, `kube`→`kube`, `system`→`system`, `ssh`→`machine ssh`, `build`→`build create`,
  `builds`→`build`, `top`, `doctor`, `report`, `setup`, `update`. Novos comandos não ganham
  aliases até o contrato estabilizar.
- **Identificadores:** aceitar `id|nome`; no JSON sempre devolver IDs opacos completos e um campo
  `name` separado; nunca truncar IDs em saída de máquina. `--quiet` imprime somente um ID/nome por
  linha (compatível com `ps -q`).

### 3.2 Flags globais e variáveis de ambiente

| Flag | Efeito / env equivalente |
|---|---|
| `--json`, `--format json`, `-o json` | Envelope JSON canônico no stdout (`PODSTACK_OUTPUT=json`) |
| `--output jsonl` / `--jsonl` | Streaming JSONL (linhas `event/progress/result/error`) |
| `--format table\|text\|json\|jsonl\|quiet` | `table/text` só para humano; `quiet` = IDs |
| `--quiet`, `-q` | Reduz a IDs/nomes; não suprime erros |
| `--context NAME`, `--socket PATH` | Seleciona perfil/socket (`PODSTACK_CONTEXT`, `PODSTACK_SOCKET`; aceitar `PODSTACK_CONTROL_SOCKET` na compatibilidade) |
| `--no-input`, `-n` | Proíbe qualquer prompt; confirmação ausente vira erro 2/`PODSTACK_CONFIRMATION_REQUIRED` (`PODSTACK_NO_INPUT=1`) |
| `--yes`, `-y` | Confirma operação destrutiva; não concede privilégio/polkit |
| `--dry-run` | Pede plano à operação mutante; nunca executa efeito |
| `--wait`, `--no-wait` | Aguarda job até concluir (default conforme comando) |
| `--timeout DURATION`, `--idempotency-key KEY`, `--retries N` | Timeout (`30s` default), chave de idempotência, retry só para erros `retryable`/leituras (`PODSTACK_TIMEOUT`) |
| `--max-output BYTES`, `--fields a,b`, `--cursor`, `--limit`, `--filter` | Contenção de saída, projeção, paginação/filtro estáveis |
| `--verbose`, `--trace`, `--color never\|auto\|always`, `--lang pt-BR\|en-US` | Diagnóstico/log (`PODSTACK_LOG_LEVEL`/`PODSTACK_TRACE`), cor e idioma humano; nunca altera o contrato JSON |

`NO_COLOR` é respeitado; `CI`/ausência de TTY nunca habilita prompt. O CLI pode carregar
`config.json` local de perfil somente para contexto/apresentação; regras de negócio continuam no
daemon.

### 3.3 Envelope JSON (contrato com agentes)

Sucesso:

```json
{"api":1,"ok":true,"data":{"items":[{"id":"c-0193...","name":"web"}],"total":1,"nextCursor":null},"meta":{"traceId":"...","durationMs":12,"warnings":[]}}
```

Erro:

```json
{"api":1,"ok":false,"error":{"code":"PODSTACK_NOT_FOUND","message":"Container 'web' não encontrado.","hint":"Liste os containers com podstack container ls.","details":{"rpcCode":-32002,"detail":"libpod: no such container","remediation":"Atualize a lista ou verifique o nome."},"retryable":false,"traceId":"...","exitCode":4}}
```

Regras: `api` é a versão do envelope (separada de `apiVersion` do daemon, exposta em
`meta.daemonApi`); erros sempre em stdout quando `--json`/`--output jsonl`? **Não:** em modo JSON o
objeto de erro vai para stdout (para o agente parsear um único stream) e mensagem humana opcional
vai para stderr; com `--output table` os erros continuam em stderr. `hint` é texto curto e estável
em inglês; `message` pode ser localizada por `--lang`. Nunca incluir segredo em `message`/`details`.

JSONL (streams):

```json
{"api":1,"type":"progress","seq":1,"ts":"2026-12-24T21:00:00Z","event":"machines.delta","data":{"stage":"disk","progress":40}}
{"api":1,"type":"event","seq":2,"ts":"...","stream":"stdout","data":{"line":"ready"}}
{"api":1,"type":"result","ok":true,"data":{"jobId":"j-1","status":"success"},"meta":{"traceId":"..."}}
{"api":1,"type":"error","ok":false,"error":{"code":"PODSTACK_CANCELLED","message":"Cancelado.","details":{}}}
```

Streams de linha (`logs`, `console`, `build`, `pull/push`) em JSONL têm `seq` monotônico, `ts`
RFC 3339 UTC, `stream` (`stdout`/`stderr` quando aplicável) e `source` (serviço/container/machine);
o cliente nunca faz reassembly de UTF-8 entre eventos. Progresso humano/log vai para **stderr**;
somente dados/eventos vão para stdout.

### 3.4 Exit codes e mapeamento

| Código | Nome | Quando |
|---|---|---|
| 0 | OK | sucesso |
| 1 | ERROR | erro interno/IO/inesperado; `doctor`/`validate` com pendência; update falho |
| 2 | USAGE | flag/argumento inválido, validação de entrada, confirmação ausente em não-TTY |
| 3 | OUTDATED | somente `update check` com versão nova |
| 4 | NOT_FOUND | `PODSTACK_NOT_FOUND`/`PODSTACK_IMAGE_NOT_FOUND`/recurso inexistente |
| 5 | CONFLICT | `PODSTACK_CONFLICT` (nome/porta/subnet/recurso em uso/lock) |
| 6 | PERMISSION | `PERMISSION_DENIED`, `CONSENT_REQUIRED`, `HELPER_REQUIRED`, `HELPER_UNAVAILABLE`, polkit negado |
| 7 | ENGINE_UNAVAILABLE | `DAEMON_UNAVAILABLE`, `ENGINE_UNAVAILABLE`, `UNSUPPORTED` de ambiente quando aplicável |
| 8 | TIMEOUT | `PODSTACK_TIMEOUT` (RPC ou stream) |
| 9 | CANCELLED | `PODSTACK_CANCELLED`, SIGINT/SIGTERM durante operação |

Implementar todos os códigos no CLI novo (corrigindo a lacuna 4/5/6 do atual). Para `exec`/`run`,
decidir explicitamente: em `--json`/MCP o exit do comando remoto vive em `data.exitCode` e o exit
do CLI é 0/erro; em modo humano `--preserve-exit-code` (ou default compatível) devolve 0–255.
`exec` com exit remoto 4 não pode ser confundido com `NOT_FOUND` no modo JSON.

---

## 4. Catálogo proposto de comandos (paridade total com a UI)

> `RPC` marca **(novo)** quando o método não existe no daemon 0.1.8. `Classe` usa a legenda do
> topo. `MCP` = pode ser exposto como tool; **Aprovação** = exige política/aprovação explícita;
> **Não** = interativo/TTY (fica fora do MCP). Exemplos usam a forma canônica.

| Comando | O que faz / exemplo | RPC base | Classe | MCP |
|---|---|---|---|---|
| `container ls [--all] [--state] [--filter] [--limit] [--cursor]` | `podstack container ls --all --json` | `containers.list` | R | Sim |
| `container get\|inspect <id>` | `podstack container inspect web --json` | `containers.get/inspect` | R | Sim |
| `container create [--image] [--name] [--port] [--env] [--mount] [--label] [--restart] [--cpus] [--memory] [--network] [--rm] [--init] [--privileged] [--read-only] [--expose-lan] [--start\|--no-start]` | criar com todas as opções do diálogo; `--env-file`, `--pull-if-missing` (orquestra `images.pull`) | `containers.create` (+ `images.pull`) | M/P | Sim; Aprovação se `--expose-lan`/`--privileged` |
| `container start\|stop\|restart\|pause\|unpause\|kill\|rm\|rename\|duplicate` | `podstack container rm web --force --volumes`; `restart --timeout 10s`; `rename/duplicate` | `containers.*` | M/D | Sim; rm/rename/duplicate mutação; rm = D |
| `container logs <id> [--tail] [--follow] [--since] [--timestamps]` | `podstack container logs web --follow --output jsonl` | `containers.logs.subscribe` | R/S | Sim (tail/follow limitado; sem follow infinito) |
| `container stats <id> [--interval] [--once]` | `podstack container stats web --interval 2s --output jsonl` | `containers.stats.subscribe` | R/S | Sim (bounded/once) |
| `container exec <id> [--timeout] [--stdin] -- <cmd...>` | `podstack container exec web -- sh -c 'id' --json` | `containers.exec`; stream stdio/TTY **novo** | M | Sim (não-TTY, argv, timeout, output cap); TTY = Não |
| `container files ls\|download\|upload <id>` | `podstack container files download web /etc/hosts -o hosts` | `containers.files.*` | R/M | Sim com allowlist de paths/host |
| `container top\|changes\|export\|commit` | `podstack container top web`, `... commit web --repo local/web --tag dev` | `containers.top/changes/export/commit` | R/M | Sim; export/commit = M |
| `container expose-lan <id> --on\|--off` | `podstack container expose-lan web --on` | `containers.exposeLan` | M/P | Sim; Aprovação (helper/firewall) |
| `image ls\|get\|inspect\|history` | `podstack image ls --json` | `images.list/get/inspect/history` | R | Sim |
| `image pull\|push` | `podstack image pull nginx:alpine --platform linux/amd64` | `images.pull/push` | M | Sim (progresso em stderr/JSONL) |
| `image tag\|untag\|rm` | `podstack image tag 1b75... local/nginx:dev` | `images.tag/untag/remove` | M/D | Sim; rm = D |
| `image prune [--all] [--dry-run]` | `podstack image prune --dry-run --json` | `images.prune` (+ plano **novo**) | D | Sim; Aprovação |
| `image export\|load`, `volume export\|import` | `podstack volume export dados ~/dados.tar.zst` | `images.export/load`, `volumes.export/import` | R/M | Sim com path allowlist |
| `volume ls\|create\|rm\|prune\|clone\|import-host` | `podstack volume clone dados copia` | `volumes.*` | R/M/D | Sim; rm/prune = D |
| `network ls\|create\|rm\|connect\|disconnect` | `podstack network connect backend web --alias api` | `networks.*` | R/M/D | Sim |
| `pod ls\|create\|start\|stop\|restart\|rm` | `podstack pod ls` | `pods.*` | R/M/D | Sim |
| `compose ls\|up\|down\|restart\|stop\|start\|logs` | `podstack compose up ./app --detach`; `down --volumes` | `compose.*` | R/M/D | Sim; down --volumes = D |
| `build create <ctx> -t <tag> [-f] [--build-arg] [--platform] [--wait]` | `podstack build create ./app -t local/app:dev --wait` | `builds.start` (+ cancel) | M | Sim |
| `build ls\|get\|logs\|cancel\|rm` | `podstack build logs <id> --follow` | `builds.*` | R/M/D | Sim; rm = D |
| `machine distros\|ls\|get` | `podstack machine ls --json` | `machines.distros/list/get` | R | Sim |
| `machine create <distro> <name> [--cpus] [--memory] [--disk] [--user] [--user-data] [--mount src:dst[:ro]] [--isolate-network] [--forward-ssh-agent] [--isolated] [--password-stdin]` | `podstack machine create ubuntu:24.04 dev --cpus 2 --memory 4G --mount ~/src:/src:ro --wait` | `machines.create` | M | Sim; senha só via stdin/arquivo 0600, nunca argv |
| `machine start\|stop\|restart\|delete\|rename\|clone\|update\|default` | `podstack machine update dev --cpus 4 --memory 8G`; `--forward-agent/--no-forward-agent` | `machines.*` | M/D | Sim; delete/restore = D/Aprovação |
| `machine logs\|console` | `podstack machine console dev --no-follow --json`; follow com `--output jsonl` | `machines.logs`, `machines.console(.read)` | R/S | Sim (console read-only bounded; sem input serial) |
| `machine ssh [id] [-- cmd...]` | `podstack machine ssh dev -- uname -a` | `machines.ssh` | R/T | **Não** para TTY; one-shot `machine run` pode ser tool |
| `machine run <id> [--user] [--workdir] [--shell] -- <cmd...>` | `podstack machine run dev -- uname -a` | **novo** `machines.run` (ou `machines.exec`) | M | Sim (não-TTY, timeout, cap) |
| `machine files ls\|download\|upload` (aliases `pull`/`push`) | `podstack machine files download dev /var/log/app.log -o app.log` | `machines.files.*` | R/M | Sim com allowlist |
| `machine stats <id> [--once]` | `podstack machine stats dev --once --json` | `machines.stats` | R | Sim (one-shot; `--interval` rejeitado) |
| `machine port ls\|add\|rm` | `podstack machine port add dev --host 8080 --guest 80 --lan` | `machines.ports.list/set` | M/P | Sim; `--lan` = Aprovação |
| `machine serial\|usb\|audio\|snapshot` | `podstack machine snapshot create dev antes-upgrade`; `snapshot restore/rm` | `machines.serial.*/usb.*/audio.set/snapshots.*` | M/D | Sim; attach/restart e restore/rm = D/Aprovação |
| `machine export\|import` | `podstack machine export dev ~/dev-backup.tar.zst --force --wait` | `machines.export/import` | M/D | Sim (paths allowlist; arquivo contém chave SSH) |
| `port-forward start\|ls\|stop` | `podstack port-forward start k8s pod/web 8080:80`; machine já tem `port` | `k8s.portforward.*`; máquina via ports; container: **novo** se desejado | M | Sim (processo em background + job id) |
| `kube status\|info\|env\|context [use]\|enable\|disable\|reset\|cancel` | `podstack kube status --json`; `podstack kube disable --force --wait` | `k8s.status/context.use/enable/disable/reset/cancel` | R/M/D | Sim; disable/reset = D/Aprovação |
| `kube pods\|services\|logs\|delete\|port-forward` | `podstack kube logs -n default pod/web --follow` | `k8s.pods.list/services.list/logs.subscribe/pod.delete/service.delete/portforward.*` | R/M/D | Sim; delete = D |
| `system status\|doctor\|df\|disk\|emulation\|report\|engine start\|logs` | `podstack system logs --since 7d --json`; `system engine start` | `system.*`; `system.logs` **novo** (logs locais podem ficar CLI-only) | R/M/P | Sim (report/engine start conforme política) |
| `system prune [--images] [--volumes] [--build-cache] [--dry-run]` | `podstack system prune --dry-run --json` | Orquestra `images.prune`/`volumes.prune`/build cache (**novo** para cache) | D | Sim; Aprovação |
| `config (settings) show\|get\|set\|add\|remove\|reset\|schema` | `podstack config set network.httpPort 18080`; `config schema --json` | `settings.*` | R/M | Sim; reset = D/Aprovação; chaves `secret` redigidas |
| `setup status\|check\|validate\|apply\|remove-docker\|complete\|cancel` | `podstack setup check --json`; `setup apply podman --wait` | `setup.*` | R/M/P/D | Sim para check/validate; apply/remove = Aprovação/polkit |
| `update check\|install\|status` | `podstack update check --json`; `update install --yes --wait` | `updates.check`; install **novo** se via RPC | R/M/P | check sim; install = Aprovação (helper) |
| `context ls\|get\|use\|test` | `podstack context use local-dev`; `podstack --context local-dev status` | **novo** (config local + handshake) | R/M | Sim (sem credenciais) |
| `event subscribe [--types] [--since] [--once]` | `podstack event subscribe --types container.start --output jsonl` | `events.subscribe` (filtro **novo/ corrigido**) | R/S | Sim (bounded) |
| `job ls\|get\|wait\|cancel`, `audit ls\|export` | `podstack job wait <jobId> --json`; `audit ls --since 1h` | `jobs.*`, `audit.query` **novos** | R/M | Sim |
| `capabilities`, `schema [--command]` | `podstack capabilities --json`; `podstack schema --command container.create --json` | Pode ser local + `system.capabilities` (**novo**) | R | Sim (tool de descoberta) |
| `domain list\|add\|remove` (se escopo incluir) | `podstack domain add app.localhost --target container:web --port 8080` | `domains.*` **planejado/novo** | M/P | Sim após implementar |
| `mcp serve`, `skill install\|uninstall\|status\|doctor` | `podstack mcp serve --stdio --profile read-only`; `podstack skill install claude-code --dry-run` | Local (não é RPC) | M | Não se expõe a si mesmo |

**Streams/console:** `container exec -it`, `machine ssh` e terminal gráfico são as únicas
operações essencialmente TTY; ficam fora do MCP ou exigem um modo “attach” explícito com PTY, que
não é necessário para o caso agêntico. `machine console` é somente leitura (follow de arquivo) e
pode ser exposto com limite de bytes/linhas. `compose up`, `builds`, `image pull/push` e
`machine create/export/import` são streams de job; no MCP usar `--wait`/`job wait` com progresso
opcional e timeout.

---

## 5. Requisitos “agent-friendly”

1. **Determinismo:** ordenação estável por `createdAt`/`name`/`id` declarada por comando; timestamps
   RFC 3339 UTC; bytes como inteiros (nunca “4 GiB” no JSON); enums em inglês; nenhum texto
   localizado dentro de `data`/`error.code`; `--lang` afeta só mensagens humanas. Não incluir
   números de linha/paths absolutos internos desnecessários.
2. **IDs e projeção:** IDs completos e opacos; aliases de nome só na entrada. `--fields` permite
   reduzir payload sem mudar semântica; `--json` nunca mistura logs de progresso no stdout.
3. **Paginação/filtros:** todas as listas aceitam `--limit`, `--cursor`, `--filter`
   (`--sort` não é aceito; daemon devolve `nextCursor`); nunca retornar lista truncada silenciosamente — `nextCursor`
   presente indica continuação. `total` é estimativa quando a fonte for Podman.
4. **Descoberta:** `podstack capabilities --json` (versão CLI/daemon/API, comandos, classes,
   profiles, limites) e `podstack schema --json` (JSON Schema de params/result/erros por comando,
   `rpc`, `streaming`, `interactive`, `risk`, `requiresTty`, `idempotent`, `supportsDryRun`).
   O MCP gera `tools/list` a partir daí; `podstack schema --command X` isola um comando. O schema
   é gerado no build (clap/serde/schemars) e validado por teste de contrato contra o daemon.
5. **Espera, retry e idempotência:** `--wait` bloqueia até `*.done`/job terminal; `--no-wait`
   devolve `jobId`; `job wait` faz polling com backoff. Toda mutação aceita
   `--idempotency-key` (o daemon deduplica por chave + método + recurso por janela configurável).
   `--retries` só reenvia leituras e erros com `retryable:true`; mutações sem chave não são
   reenviadas. `--dry-run` retorna `{wouldChange, plan, warnings}` sem efeitos colaterais.
6. **Cancelamento e sinais:** primeiro `SIGINT`/`SIGTERM` envia `*.unsubscribe` e/ou
   `jobs.cancel`/`machines.cancel`, fecha o stream e sai com código 9; segundo sinal força saída.
   Em streams, o cliente deve drenar o `done`/erro de cancelamento por um prazo curto. O daemon
   cancela subscriptions na queda da conexão (já existe hoje para streams).
7. **Concorrência e limites:** uma operação = uma conexão/um pipeline assíncrono no cliente Rust;
   respeitar 32 conexões/64 subscriptions do daemon; MCP limita tools concorrentes por sessão;
   operações no mesmo recurso retornam `CONFLICT` (exit 5) em vez de corrida; `--timeout` cobre
   RPC, job e stream; saída limitada por `--max-output` (truncamento explícito em `meta.truncated`).
8. **Progresso vs. dados:** stdout é exclusivamente resultado/eventos; stderr recebe progresso,
   avisos e logs humanos (ou JSONL de progresso com `--output jsonl` no stderr quando solicitado).
   Em TTY, tabelas podem ser alinhadas/coloridas; em pipe, saída estável sem ANSI.
9. **Sem prompts em modo agente:** se `--no-input`, `!isatty(stdin)` ou `CI=1`, nunca perguntar;
   confirmação ausente → exit 2 com `PODSTACK_CONFIRMATION_REQUIRED`; operação que precisa de
   polkit → `PODSTACK_HELPER_REQUIRED`/`PODSTACK_CONSENT_REQUIRED` com `hint` (não bloquear
   esperando senha). `--yes` apenas confirma o lado CLI; o daemon ainda aplica sua política.
10. **Redaction e segredos:** nunca aceitar segredo em argv (`--password-stdin`/arquivo 0600; chaves,
    tokens e proxy URL fora de `ps` e histórico); redaction por chave/regex (`token|password|secret|
    authorization|key`) em logs, erros, audit e respostas de perfil agente; `inspect`/`env`/`files`
    redigidos por padrão para MCP; `--raw` não é suportado no porte Rust (rejeitado com `PODSTACK_INVALID_PARAMS`, sem modo bruto TTY/auditado); nunca logar env herdado.
11. **Auditoria:** daemon grava JSONL append-only `0600` (rotação/retensão) com `ts`, `uid`, `pid`,
    `peer`, `clientKind` (`gui|cli|mcp`), `sessionId`, comando/método, parâmetros redigidos,
    `resourceId`, classe de risco, decisão (`allowed|denied|approved`), `approvalId`, `resultCode`,
    `durationMs`, `traceId`; `audit ls/export` é somente leitura (export redigido 0600). CLI/MCP não
    é fonte confiável de auditoria: o registro é do daemon.
12. **MCP e skill:** `podstack mcp serve --stdio --profile read-only|standard|full --socket ...`
    executa o CLI como subprocesso (`--output json --no-input --timeout ...`), sem shell, com env
    mínimo, parseando o envelope; cada tool mapeia 1:1 um comando do `schema` (nome estável, ex.:
    `container_ls`, `machine_start`), com `inputSchema` JSON, `annotations` (`readOnlyHint`,
    `destructiveHint`, `idempotentHint`, `openWorldHint`) e descrição gerada; progresso via
    `progress` do MCP a partir de JSONL/stderr; cancelamento propaga SIGINT; operações destrutivas
    retornam `PODSTACK_CONSENT_REQUIRED`/pedem aprovação conforme perfil. `skill install <cliente>`
    grava/atualiza instruções + config MCP com backup, versão e `--dry-run`, e `skill doctor`
    valida binário, socket, versão do schema e permissões.

---

## 6. Mudanças no daemon/arquitetura para CLI + MCP no app Rust

1. **Topologia:** `podstackd` headless (Tokio, systemd user socket) é a única fonte de estado;
   `podstack-gui` (GPUI), `podstack` CLI e `podstack-mcp` são clientes do mesmo socket. MCP pode
   ser subcomando do CLI (`podstack mcp serve`) sem privilégio adicional. Não criar socket TCP.
   Manter `$XDG_RUNTIME_DIR/podstack/control.sock`, dir `0700`, socket `0600`, `SO_PEERCRED` (e
   `peerPid` para polkit), handshake `system.hello` com `apiVersion` + `capabilities`.
2. **Contextos:** `context` é um perfil local (nome → socket/var `PODSTACK_CONTEXT`); `--socket`
   explícito para dev/CI. Contexto remoto/TCP só com ADR própria, TLS/mTLS e autenticação; fora do
   v1. O daemon aceita apenas uid igual ao seu.
3. **Autorização por operação (no daemon):** classificar cada método em `read`, `mutate`,
   `destructive`, `privileged` (helper/polkit) e `exec` (código arbitrário). A política é do
   daemon/config e independe do CLI: perfis `read-only`, `standard`, `full` (ou escopos por
   recurso) + lista de operações que exigem aprovação; `--yes` do CLI não eleva perfil. Para
   operações destrutivas/privilegiadas, o daemon cria um pedido de aprovação visível na GUI
   (diálogo/toast) ou usa polkit no helper; em headless/MCP retorna `PODSTACK_CONSENT_REQUIRED`
   (`exit 6`) com `approvalId`/`hint`. Aprovações são de uso único, com TTL e auditadas.
4. **Novos métodos/parâmetros aditivos (marcados novo):**
   - `system.capabilities {}` → `{daemonApi, capabilities:[...], profiles:[...], limits:{...}}`;
   - `system.schema {command?}` (ou gerado no CLI; preferir daemon para refletir capabilities reais);
   - `jobs.list/get/wait/cancel` e notificações `job.progress/done`; adaptar jobs atuais para
     registro comum em SQLite (`jobs`, `job_events`) e expor `jobId` estável;
   - `dryRun:true` e `idempotencyKey` em mutações; `approvalToken`/`consent.*` para aprovação;
   - `audit.query {since?,limit?,cursor?,actor?,result?}`;
   - `system.logs {since?,level?,component?,follow?,limit?}` com redaction no daemon;
   - `containers.exec.start` (stdio/exit/timeout/cancel, sem TTY) e sessão TTY separada/opt-in;
     `machines.run` one-shot; `events.subscribe {types?,since?}` com filtro implementado;
   - `machines.mounts.set` se mounts forem editáveis no porte; `domains.*`/`proxy.*` somente se o
     escopo os incluir; `updates.install` apenas se o MCP puder instalar com aprovação.
5. **Streaming:** manter subscriptions com `subscriptionId`, `unsubscribe` e backpressure; expor
   `follow:false`, `tail`, `limit`, `since`/`cursor` para streams limitados; notificações sempre
   com `seq`/`ts`/`source`; reconexão opcional com `since` (ring buffer curto no daemon). MCP não
   deve abrir streams infinitos: usar leitura limitada ou `job wait` com progresso.
6. **Persistência/auditoria:** reaproveitar SQLite (WAL) para `jobs`, `idempotency_keys`,
   `approvals`, `audit` além das tabelas atuais; audit JSONL/DB `0600`, rotação/retensão por
   settings; `traceId` em toda resposta e log; nunca gravar segredo (usar redaction central).
7. **Arquivos e segredos:** operações de arquivo (`files.*`, `export/import`) continuam com
   canonicalização/allowlist no daemon; para MCP, adicionar transferência por stdin/stdout
   (streams) ou diretório temporário gerenciado para não expor paths arbitrários do host;
   `password`/tokens só em corpo RPC/stdin/arquivo `0600`/keyring; respostas de perfil agente
   redigidas por padrão. O helper permanece a única fronteira root e polkit continua exigindo
   sessão interativa (não é respondível pelo MCP).
8. **Compatibilidade e fases:** durante o porte, o CLI Rust pode falar com o daemon C++ atual para
   os 155 métodos existentes (mesmo JSON-RPC) e usar `system.hello.capabilities`/fallback para
   detectar recursos; MCP só publica tools cujos métodos existem no daemon. Testes de contrato com
   fixtures do daemon C++ e do Rust; `apiVersion` só incrementa em breaking change; depreciação
   mínima de 2 releases menores.

---

## 7. Riscos e decisões abertas

**Riscos principais:**

- **Exfiltração via “acesso total”:** inspect/env/logs/files/console/kubeconfig e config podem
  conter segredos; redaction no daemon + perfis + allowlist de paths + `--raw` restrito são
  obrigatórios. Prompt injection em logs/console/arquivos de guest/container não pode virar
  instrução para o agente: conteúdo remoto é dado não confiável.
- **Autorização só no CLI é falsa:** qualquer processo do mesmo uid pode abrir o socket; o MCP não
  pode “herdar” privilégio de `--yes`. Política/aprovação/auditoria precisam ficar no daemon.
- **TTY/polkit em headless:** `exec -it`, `ssh`, `setup apply`, `update install` e operações com
  helper podem bloquear esperando sessão gráfica; em MCP devem falhar rápido com `exit 6`/`7` e
  `hint`, nunca travar até timeout.
- **Contrato divergente da doc:** `cli-parity.md` promete comandos inexistentes; publicar um
  `capabilities`/`schema` real e alinhar docs no mesmo PR evita agentes alucinarem flags.
- **Idempotência/corridas:** remoções, prune, export/import, restore de snapshot e jobs concorrentes
  podem duplicar efeitos; chaves de idempotência + locks por recurso + `CONFLICT` explícito.
- **Auditoria sensível:** audit não pode virar segundo vazamento de segredos; redaction e controle
  de acesso `0600`/export revisado.
- **Compatibilidade C++→Rust:** método/param novo sem versionamento quebra GUI/CLI antigos; testes
  de contrato e `apiVersion`/capabilities obrigatórios.
- **Localização/envelope:** mensagens humanas pt-BR vs contrato estável em inglês; separar campos
  para não quebrar parsing por idioma.

**Decisões abertas (para o dono do produto):**

| # | Decisão | Opções | Recomendação |
|---|---|---|---|
| D1 | Perfil padrão do MCP | (a) read-only por padrão; (b) standard (mutações sem aprovação); (c) full (“acesso total”) | **(a)** com upgrade explícito para `standard`/`full` e aprovação para D/P; “total” = capability, não default |
| D2 | Escopo de exec/arquivos no MCP | (a) excluir exec/TTY e upload/download; (b) exec one-shot + arquivos com allowlist; (c) TTY remoto completo | **(b)** one-shot não-TTY + allowlist; TTY só em terminal humano |
| D3 | Aprovação de operações destrutivas/privilegiadas | (a) só `--yes` no CLI; (b) daemon exige aprovação GUI/polkit; (c) token pré-aprovado com TTL | **(b)** para D/P, com **(c)** como opção de sessão headless; nunca só (a) |
| D4 | Contrato do daemon | (a) manter JSON-RPC 2.0 + `apiVersion` 1 aditivo; (b) protocolo Rust novo/gRPC; (c) CLI fala Podman direto | **(a)**; MCP via CLI; (c) viola ADR-0001 e duplica regras |
| D5 | Nomes do CLI | (a) noun-first + aliases legados; (b) manter top-level verbos 0.1.8 | **(a)** com aliases; congelar nomes após `schema` público |
| D6 | Segredos e saída bruta | (a) redigir por padrão em todo CLI/MCP; (b) só MCP redige; (c) opt-in `--raw` livre | **(a)** sem `--raw` no porte Rust (redaction sempre ativa; senha só stdin/arquivo) |
| D7 | Exit code de `exec`/`run` | (a) sempre 0/erro + `data.exitCode`; (b) passthrough 0–255 no modo humano e JSON sempre envelope | **(b)** documentado; MCP sempre lê `data.exitCode` |
| D8 | Streams longos no MCP | (a) tools `follow` infinitas; (b) somente snapshots/tail limitado + `job wait` | **(b)**; follow contínuo só em CLI/TTY |
| D9 | Escopo K8s/domínios/updates no CLI portado | (a) manter paridade com 0.1.8 + RPC existente; (b) cortar K8s/domínios no v1 | Depende de §6.1/§2 de `06-scope-proposal.md`; CLI pode expor só o que for mantido, marcando `capabilities` |
| D10 | `skill install` | (a) editar configs de clientes automaticamente; (b) imprimir snippet e exigir confirmação | **(a)** com backup/`--dry-run`/`doctor` e nomes de clientes allowlisted |
