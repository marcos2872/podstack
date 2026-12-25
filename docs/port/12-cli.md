# 12 — CLI agent-first (`podstack-cli`)

> Implementação da crate `crates/podstack-cli` no porte Rust+GPUI. Contrato de
> execução: `podstack_cli::run(argv, io)` (síncrono) e
> `podstack_cli::run_async(argv, io)` (assíncrono, usado in-process pelo MCP).
> Saída/entrada abstrata por `CliIo` (`StdIo` para o processo, `BufferIo` para
> testes/MCP). O binário `podstack` roteia `mcp ...` e `agent ...` antes do CLI.

## 1. Gramática e árvore de comandos

Forma canônica: `podstack <recurso> <verbo> [posicionais] [flags]`. Flags
globais podem aparecer antes ou depois do verbo, até `--` (após `--` tudo é
argumento de comando, ex.: `container exec web -- sh -c id`).

| Recurso | Verbos / folhas |
|---|---|
| `container` | `ls` (`list`/`ps`), `get` (`inspect`), `create`, `start`, `stop`, `restart`, `pause`, `unpause`, `kill`, `rm` (`remove`), `rename`, `duplicate`, `logs`, `stats`, `exec`, `files ls|download|upload`, `top`, `changes`, `export`, `commit`, `expose-lan`, `checkpoint`, `restore` |
| `image` | `ls` (`list`), `get`, `inspect`, `history`, `pull`, `push`, `tag`, `untag`, `rm`, `prune`, `export`, `load` |
| `volume` | `ls`, `create`, `rm`, `prune`, `clone`, `export`, `import`, `import-host` |
| `network` | `ls`, `create`, `rm`, `connect`, `disconnect` |
| `pod` | `ls`, `create`, `start`, `stop`, `restart`, `rm` |
| `compose` | `ls`, `up`, `down`, `restart`, `stop`, `start`, `logs` |
| `build` | `create`, `ls`, `get`, `logs`, `cancel`, `rm`; `builds` é alias do grupo e `build <ctx> -t <tag>` é alias legado de `build create` |
| `machine` | `distros`, `ls`, `get` (`info`/`inspect`), `create`, `start`, `stop`, `restart`, `delete`, `rename`, `clone`, `update`, `default`, `logs`, `console`, `ssh`, `run`, `exec`, `files ls|download|upload` (`pull`/`push` são aliases), `stats`, `port ls|add|rm|set`, `snapshot ls|create|restore|rm`, `export`, `import`, `serial/usb/audio` (paridade 0.1.8) |
| `port-forward` | `start`, `ls`, `stop` |
| `system` | `status`, `capabilities`, `df`, `doctor`, `report`, `prune`, `logs`, `stats` (`top` top-level), `disk`, `emulation`, `engine start` |
| `config` (`settings`) | `show`, `get`, `set`, `add`, `remove`, `reset`, `schema` |
| `context` | `ls`, `get`, `use`, `test` |
| `event` | `subscribe` (`events`) |
| `job` (`jobs`/`operations`/`operation`) | `ls`, `get`, `wait`, `cancel` |
| `audit` | `ls`, `export` |
| `capabilities`, `schema [--command X]` | descoberta local (sem daemon) |
| `kube` (`k8s`), `setup`, `update` | paridade 0.1.8: `status/env/context/enable/disable/reset/cancel/pods/services/logs/delete`; `status/check/validate/apply/remove-docker/complete/cancel`; `check/status/install` |

Aliases legados top-level: `version`, `status`, `doctor`, `report`, `ps`,
`inspect`, `exec`, `pause`, `unpause`, `kill`, `checkpoint`, `restore`,
`images`, `volumes`, `networks`, `pods`, `builds`, `ssh`, `top`.

## 2. Flags globais e ambiente

| Flag | Efeito |
|---|---|
| `--json`, `--format json`, `--output json`, `-o json` | Envelope JSON canônico no stdout |
| `--jsonl`, `--format jsonl` | Streaming JSONL (`event`/`progress`/`result`/`error`) |
| `--format table\|text\|json\|jsonl\|quiet`, `--output`, `-o` | Formato de saída; `--output`/`-o` só são formato quando o valor é um formato conhecido (assim `files download ... -o hosts` continua sendo destino) |
| `--quiet`, `-q` | Somente IDs/nomes (erros nunca são suprimidos) |
| `--socket PATH` | Socket do daemon; em `context use` também define o socket do contexto |
| `--context NAME` | Contexto local |
| `--no-input`, `-n` | Nunca pergunta; confirmação ausente em destrutiva = exit 2/`PODSTACK_CONFIRMATION_REQUIRED` |
| `--yes`, `-y` | Confirma operação destrutiva; **não** eleva privilégio/perfil no daemon |
| `--dry-run` | Não chama mutação; devolve `{dryRun:true,wouldChange:true,method,params,warnings}` (ou planos) |
| `--wait` / `--no-wait` | Aguarda job (`jobId`/`operationId`/`buildId`) via polling |
| `--timeout DUR` | `30s`, `500ms`, `2m`, ...; cobre RPC e espera de job; sem a flag, operações longas (pull/push/build/compose/export/import/files) usam o timeout do método (§10/§13) |
| `--for DUR` | Limite de streams `--follow` (default 10 s) |
| `--idempotency-key KEY` | Injetado como `idempotencyKey` em mutações; habilita retry seguro |
| `--retries N` | Retry com backoff curto para erros `retryable`; mutações sem chave não são reenviadas |
| `--max-output BYTES` | Garante stdout total (incluindo `\n`) ≤ BYTES quando possível (sucesso e erro); trunca com aviso e `meta.truncated=true`; em JSONL preserva os campos estruturais `api/type/seq/ts/ok` ou devolve erro claro (exit 2) quando o cap não cabe uma linha válida; caps extremos em JSON emitem envelope mínimo (`ok`/`truncated`) ou vazio se não couber JSON válido |
| `--fields a,b` | Projeta campos de objetos/`items` |
| `--cursor`, `--limit`, `--filter` | Paginação/filtro (containers/images/volumes/networks/machines); `cursor` numérico vira `offset`; `--sort` não é aceito |
| `--verbose`, `--trace` | Diagnóstico mínimo em stderr (nunca loga tokens/params) |
| `--color never\|auto\|always`, `--lang pt-BR\|en-US` | Cor e idioma de mensagens humanas; `--raw` é rejeitado com erro de uso (redaction sempre ativa) |
| `--preserve-exit-code` | Aceito por compatibilidade (exec humano já devolve o exit remoto) |

Ambiente: `PODSTACK_SOCKET`, `PODSTACK_CONTROL_SOCKET`, `PODSTACK_OUTPUT`,
`PODSTACK_NO_INPUT`, `PODSTACK_TIMEOUT`, `PODSTACK_CONTEXT`, `PODSTACK_LANG`,
`NO_COLOR`, `CI` (sem prompts), `PODSTACK_CAPABILITY` (vai em `_meta.capability`)
e `PODSTACK_AGENT_TOKEN_FILE`/`PODSTACK_AGENT_TOKEN` (token vai em
`_meta.agentToken`, nunca em log/saída). Precedência de socket: `--socket` >
`PODSTACK_SOCKET` > `PODSTACK_CONTROL_SOCKET` > contexto > `paths::control_socket()`.

## 3. Saída

### 3.1 Envelope JSON

Sucesso: `{"api":1,"ok":true,"data":...,"meta":{"traceId","daemonApi","durationMs","warnings","truncated"}}`
(usa `podstack_protocol::success_envelope`).
Erro: `{"api":1,"ok":false,"error":{"code":"PODSTACK_*","message","hint","details":{"rpcCode","detail",...},"retryable","traceId","exitCode"}}`
(usa `error_envelope`; `details` é redigido e ganha `rpcCode`/`hint`/`traceId`).
Em `--json`/`--jsonl` o erro vai para **stdout**; em modo humano/quiet vai para
**stderr** com `podstack: <mensagem>` e `dica:/hint:`.

### 3.2 JSONL

Cada linha é um objeto NDJSON com `api:1`, `type`
(`event|progress|result|error`), `seq`, `ts` RFC3339 UTC, além de `stream`/
`source`/`data` em eventos e `ok/data/meta` ou `error` no resultado/erro.
Logs, console, stats, eventos, pull/push e build logs emitem `event` por
amostra/linha e um `result` final. Em caps pequenos, `event` podem ser
descartados, mas a linha `result`/`error` mantém `api`, `type`, `seq`, `ts` e
`ok` (o payload vai para `data.preview`/`truncated`, e o restante só é reduzido
até o mínimo estrutural); se nem essa linha mínima couber, o CLI sai 2 com erro
em stderr e stdout vazio (≤ cap).

### 3.3 Humano, quiet, projeção, redaction e limite

`--format table|text` renderiza tabelas alinhadas/`chave: valor`/linhas;
`--quiet` imprime um ID/nome por linha; `--fields` projeta `items` ou o objeto
de `data`; `--max-output` trunca em bytes UTF-8 válidos com aviso e
`meta.truncated`, e o stdout total (incluindo o `\n` final) respeita o cap:
quando o envelope canônico não cabe, emite um envelope JSON mínimo que caiba
(`{"ok":true,"truncated":true}` ou menor; caps extremos sem JSON válido não
emitem stdout). O mesmo cap se aplica ao envelope de erro em `--json`/`--jsonl`
(preservando `api`, `ok:false`, `error.code`, `error.message` quando couberem e
`truncated:true`; `details` é o primeiro campo descartado). Toda saída de
sucesso e detalhes de erro passam por `redact_json`/`redact_str` (segredos,
tokens, `Authorization`, PEM, userinfo de URL); `config`/`schema`/`catalog`
preservam o campo estrutural `key`. Respostas de exec one-shot em JSON
devolvem `data.exitCode/stdout/stderr` e o CLI sai **0** quando o RPC teve
sucesso; em modo humano o exit remoto (0–255) é devolvido.

## 4. Exit codes

`0` ok · `1` erro genérico (inclui `METHOD_NOT_FOUND`/`NOT_IMPLEMENTED`;
`doctor` com `ok:false`) · `2` uso/validação/confirmação
(`PODSTACK_CONFIRMATION_REQUIRED`) · `3` `update check` desatualizado ·
`4` not found · `5` conflito · `6` permissão/consentimento/helper ·
`7` daemon/engine indisponível · `8` timeout · `9` cancelado.

## 5. Mapeamento RPC, streams, jobs e dry-run

- CRUD/lifecycle usam os métodos de `docs/engineering/api-rpc.md` com os
  mesmos nomes de parâmetros (`containers.create`, `machines.ports.set`,
  `settings.schema`, ...). `container get`→`containers.get`,
  `inspect`→`containers.inspect`; `image get/inspect`→`images.get/inspect`;
  `machine get`→`machines.get`; `machine port add/rm` compõem
  `machines.ports.list` + `machines.ports.set`; `config add/remove` compõem
  `settings.get` + `settings.set`; `system prune` orquisa
  `images.prune`/`volumes.prune`/(`builds.prune`).
- Streams são coletados da resposta do método (`*.subscribe`/`*.read`),
  aceitando arrays ou objetos `{lines|events|samples|items}`, sem inventar
  notificações: `containers.logs.subscribe`,
  `containers.stats.subscribe`, `compose.logs.subscribe`, `machines.logs`,
  `machines.console(.read)`, `machines.stats(.subscribe)`,
  `events.subscribe`, `system.logs`, `k8s.logs.subscribe`. `--follow` sem
  `--for` usa janela de 10 s (`followSeconds`); `system logs` e `machine console`
  acompanham anexos nessa janela no daemon e o timeout de operação cresce com a janela
  (até 60 s / 30 s + margem).
- Jobs: mutações com `--wait` detectam `jobId`/`operationId`/`buildId` e
  consultam `operations.get` → `jobs.get` → `builds.get` (fallback em
  `METHOD_NOT_FOUND`) até estado terminal, com timeout (`--timeout`, default
  30 s). `job ls/get/wait/cancel` usam `operations.*` com fallback `jobs.*`.
  Estados `failed`/`error` viram erro; `cancelled` → exit 9.
- `--dry-run` nunca envia mutação; devolve plano local redigido. `machine port
  add/rm --dry-run` consulta `machines.ports.list` e devolve em
  `params.ports` a lista completa que `machines.ports.set` receberia. `--yes`
  só confirma localmente operações destrutivas (rm/prune/delete/restore/reset/
  down/remove-docker); a política real continua no daemon.

## 6. Descoberta (`capabilities`/`schema`) e contextos

- `capabilities --json` e `schema --json` retornam o catálogo local sem daemon:
  `{schemaVersion, api, daemonApi, cliVersion, riskClasses, globalFlags,
  totals, commands:[{id, command, aliases, summary, risk, riskClass, rpc,
  method, streaming, interactive, positional/args, flags, canonicalArgv/argv,
  exampleArgv}]}`. `schema --command <id|comando|alias|rpc>` devolve um único
  spec (exit 4 se ausente). `system capabilities` consulta o daemon.
- Funções públicas: `podstack_cli::catalog()`,
  `podstack_cli::command_argv_for(command, args_json)`,
  `podstack_cli::command_spec(query)`.
- Contextos ficam em `$XDG_CONFIG_HOME/podstack/contexts.json` (ou
  `PODSTACK_CONTEXT_FILE`), `0600` em dir `0700`, formato
  `{"current":"dev","contexts":{"dev":{"socket":"/caminho"}}}` com `default`
  embutido. `context use <nome> [--socket PATH]` grava; `context test [nome]`
  faz `system.hello` no socket resolvido.
- `audit ls/export` usam `audit.query`/`audit.export` com `--since/--actor/--result`
  (filtros aplicados no daemon; `export` também aceita `tool` via RPC) e propagam
  `PODSTACK_METHOD_NOT_FOUND` (exit 1) enquanto o daemon não tiver auditoria.

## 7. Testes

`crates/podstack-cli/tests/cli.rs` cobre com servidor Unix JSON-RPC mock
(`read_line_frame`/`write_frame`) e `BufferIo`: catálogo/help de todos os
comandos, flags globais/hoist/`-o`/`--fields`/`--quiet`/`--max-output`,
envelopes de sucesso/erro e exit codes 2/3/4/5/6/7/8/9, confirmação/dry-run/
idempotência/retries, CRUD de containers/imagens/volumes/redes/pods,
compose/build/machine (incluindo `--wait`, pools, portas, snapshots, arquivos,
console, stats, ssh/exec), system/config/context/event/job/audit/kube/setup/
update, redaction, JSONL de logs/stats/eventos e falha de daemon indisponível.
Sem Podman/QEMU reais.

## 8. Limitações conhecidas

- O daemon da fundação é request/response único; streams são bounded e lidos
  de respostas coletadas (`*.subscribe`/`*.read`), sem consumo contínuo de
  notificações nem cancelamento por SIGINT (cancelamento do servidor via
  erro/estado `cancelled` → exit 9). `--for` limita a janela lógica.
- `build logs` chama `builds.logs` e faz fallback para `builds.get` em
  `METHOD_NOT_FOUND`; `k8s.portforward.list`/`updates.install`/`jobs.*` dependem do
  daemon correspondente e retornam `PODSTACK_METHOD_NOT_FOUND` se ausentes.
  `system.df`, `system.doctor`, `system.report`, `system.logs`, `system.stats`,
  `system.disk`, `system.emulation`, `system.engineStart` e `builds.prune` têm
  handlers no daemon (`system.logs` lê `<state>/logs`; `machine stats` usa
  `machines.stats` one-shot e rejeita `--interval`).
- `machine exec` aceita `--stdin` (lê o stdin do processo) ou `--stdin-text T` (texto
  direto no argv, usado pelo MCP) — ambos one-shot não-TTY; `machine port set` aceita
  `--port H:G[/proto][@lan]` repetível e `--label L` na mesma ordem; `compose up` aceita
  `-f/--file`, `-s/--service` (repetível) e `--no-detach`; `compose down|restart|stop|start`
  resolvem nome de projeto via `compose.projects.list` quando não é um caminho.
- `container exec`/`machine exec`/`ssh` são one-shot não-TTY; `machine ssh`
  abre `ssh` herdando IO somente quando stdin é TTY e não há comando; em
  `--json`/não-TTY devolve o handshake/dados redigidos.
- `system report`, `setup.*` e `update install` são expostos por paridade, mas
  a política/aprovação/consentimento efetiva é responsabilidade do daemon.
  `--for`/`--follow` enviam `followSeconds` (o engine aceita `forSeconds` como alias).
