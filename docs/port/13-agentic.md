# 13 — Camada agêntica implementada (MCP, skill e consentimento)

> **Status:** implementação do porte Rust (`crates/podstack-core`, `podstack-daemon`,
> `podstack-mcp`, `podstack-agent`, `podstack`). **Data:** 2026-12-24.
> **Specs:** `08-agentic-mcp-skill.md` (principal), `07-agentic-cli.md`,
> `09-workspace.md`, `06-scope-proposal.md` §4.5 e decisões **D16–D19b** do `README.md`.

## 1. Visão geral

```
cliente MCP (Claude Code, Codex, pi, Cursor, opencode)
  │ stdin/stdout JSON-RPC NDJSON (stdout = protocolo; logs em stderr)
  ▼
podstack mcp serve --client <id>        [crates/podstack-mcp]
  │ tools/list (catálogo estático, 69 tools)
  │ inputSchema (JSON Schema 2020-12) → validação → tool→argv canônico
  │ podstack_cli::run_async(argv, BufferIo)  (in-process; ou subprocesso)
  ▼
podstackd agent.sock                    [crates/podstack-daemon]
  │ agent.hello {token} → SO_PEERCRED + token 0600
  │ política por classe (core) → aprovação (agent.approvals.*) → handler RPC
  │ auditoria JSONL 0600 hash-chain redigida + operações duráveis
  ▼
serviços RPC existentes (Podman/Libpod, machines, settings, operations…)
```

O `control.sock` (CLI humana/GUI) **não** aplica política de agente; o `agent.sock`
é o único canal com token, política, aprovação e auditoria. O processo MCP é fino e
substituível: toda a autoridade vive no daemon.

## 2. Catálogo único (`podstack-core::capabilities`)

- Fonte estática em `crates/podstack-core/src/capabilities.rs`, compartilhada por
  MCP, daemon e `podstack-agent` (skill/manifesto). Digest determinístico
  `sha256:…` (`catalog_digest`), exposto em `server/discover`, `tools/list`,
  `agent.hello`, skill e manifesto.
- **69 tools**: 59 fixas (Sistema 10, Containers 12, Imagens 7, Volumes 4,
  Redes 5, Máquinas 21) + 10 condicionais (Compose 5, Pods 4, Build 1).
- Cada entrada declara id estável, nome `podstack_*` (≤64, `[a-z0-9_]`), classe
  de risco (`read`=0, `mutate`=1, `destructive`=2, `high-risk`=3,
  `privileged`=4), nível (`R`/`M`/`C`), métodos RPC cobertos, `conditional` e
  `long_operation`.
- Classe 4 (`helper.*`, `setup.*`, `updates.*`, `system.report/reset`,
  `system.engineStart`, `machines.ssh`, etc.) e métodos fora do catálogo ficam
  **fora** de `tools/list` e são negados no `agent.sock` antes da política
  (`is_forbidden_rpc`).
- `podstack_mcp::catalog::tools()` gera `tools/list` na ordem determinística do
  catálogo, com `inputSchema` (`additionalProperties:false`), `annotations`
  explícitas (`readOnlyHint`, `destructiveHint`, `idempotentHint`,
  `openWorldHint`) e `_meta` (`podstack/capability`, `podstack/risk`,
  `podstack/level`, `podstack/conditional`, `podstack/longOperation`).
- `build_argv(tool, args)` traduz cada tool para o argv canônico do CLI
  (`argv[0]="podstack"`, sempre `--json`), sem shell; tools destrutivas/alto risco incluem
  `--yes` para pular a confirmação interativa do CLI (a política/aprovação/auditoria continua
  no `agent.sock`). `validate_arguments`
  valida o subset JSON Schema usado (tipos, enums, `const`, faixas, tamanhos,
  patterns, `required`, `additionalProperties`, `anyOf`, arrays/objetos aninhados).

## 2.1 Limites e conexões (daemon/MCP)

- `agent.rateLimitPerMinute`: aplicado no `agent.sock` por cliente autenticado (janela
deslizante de 60 s); excedente retorna `PODSTACK_PERMISSION_DENIED` com
`data.code:"PODSTACK_RATE_LIMITED"`, `retryable:true` e `retryAfterMs`, auditado como
`denied-rate-limit`.
- `agent.callTimeoutSeconds`: aplicado ao dispatch de chamadas curtas de agente; estouro retorna
`PODSTACK_TIMEOUT` (`retryable:true`). Operações longas síncronas (`images.pull/push`,
`builds.start`, `compose.*`, exports/imports, `containers/machines.exec`, arquivos) usam o
timeout do método (`podstack_protocol::operation_timeout`, alinhado ao timeout interno do handler)
e não são canceladas pelo limite curto do agente. `agent.approval.timeoutSeconds` continua regendo a espera de aprovação.
- `agent.output.maxBytes`: aplicado no MCP ao resultado final de `tools/call` (tanto sucesso
quanto erro, incluindo `structuredContent` + `content[0].text`). Em sucesso acima do teto o
envelope mantém os campos e vira `data:{truncated:true,maxBytes,originalBytes,preview,previewBytes}`
(preview redigido e UTF-8 seguro); em erro o marcador preserva `code`/`retryable` e adiciona
`truncated`/`preview`. Quando truncado, o texto em `content` vira apenas `"[truncated]"` (sem
duplicar o envelope); respostas pequenas seguem repetindo o envelope em `content[0].text`.
- `agent.connections.list/revoke/revokeAll`: no `control.sock`, derivados dos tokens reais e da
auditoria; `revoke` remove `<client>.token` e nega aprovações/sessões do cliente; `revokeAll`
remove todos os tokens e aprovações pendentes. Sessões já autenticadas revalidam o token a cada
chamada (impressão digital SHA-256), então revogar/rotacionar o token corta a conexão ativa na
próxima requisição. Negados no `agent.sock`.
- `--idempotency-key`: o daemon guarda em memória (TTL 10 min, até 256 chaves) o resultado de
mutações bem-sucedidas por `método:chave` e devolve o mesmo resultado em retries.

## 3. Servidor MCP stdio (`crates/podstack-mcp`)

- Transporte: JSON-RPC 2.0 NDJSON (uma linha por mensagem) em stdin/stdout;
  logs/diagnóstico apenas em stderr. Nunca TCP/HTTP nesta fase (D18).
- Era stateless **`2026-07-28`**: `server/discover` (`serverInfo`,
  `protocolVersions`, `capabilities.tools`, `ttlMs`, `cacheScope`, `instructions`,
  `_meta` com `io.modelcontextprotocol/protocolVersion`,
  `podstack/capabilitiesDigest`), `_meta` lido em cada requisição
  (`progressToken`), `resultType:"complete"` em todo resultado.
- Era legada: `initialize` (versões `2025-11-25` e `2025-06-18`,
  `notifications/initialized`), `ping`.
- `tools/list` determinístico (69 itens, cache `ttlMs=300000`, `cacheScope=session`).
- Operações destrutivas via MCP chegam ao daemon/aprovação sem morrer em
  `PODSTACK_CONFIRMATION_REQUIRED` do CLI; o uso humano da CLI segue exigindo `--yes`/TTY.
- `tools/call`: argumentos inválidos/desconhecidos → `isError:true` com
  `PODSTACK_INVALID_PARAMS` (`{code,message,detail,remediation,retryable}`);
  tool desconhecida ou JSON-RPC malformado → erro JSON-RPC (`-32602`/`-32600`/
  `-32700`/`-32601`). Sucesso devolve `structuredContent` = envelope JSON do CLI
  (`{api:1,ok:true,data,meta}`) e repete o JSON em `content[0].text`; erros de
  domínio viram `isError:true` preservando `PODSTACK_*`/remediação.
- Saídas de texto livre (logs, console, env/labels, entries) marcam os campos
  em `_meta["podstack/untrusted"]` e a mensagem de saída é redigida.
- Streaming limitado: `followSeconds` ≤ 10 (validado no schema; vira
  `--follow --for S`), `maxLines`/`tail` ≤ 2000 com corte para as últimas linhas
  e `{dropped,truncated,maxLines}`; `notifications/progress` emitidas quando há
  `progressToken`.
- Operações longas (`images.pull/push/build`, `machines.create/clone/export/import`,
  `compose.up`): o daemon registra/atualiza a operação durável dos jobs de máquina
  (`operations.get/cancel/list`) e o MCP apenas propaga `operationId`/`jobId` do
  resultado (sem criar operação post-hoc; tools síncronas sem jobId não inventam
  operação). Tools `podstack_operation_status` (= `operations.get`) e
  `podstack_operation_cancel` (= `operations.cancel`).

## 4. Execução das tools (`crates/podstack-mcp/src/exec.rs`)

- Default **in-process**: `podstack_cli::run_async(argv, &mut BufferIo)` com
  env `PODSTACK_CAPABILITY`, `PODSTACK_OUTPUT=json`, `PODSTACK_NO_INPUT=1`,
  `PODSTACK_AGENT_TOKEN_FILE`/`PODSTACK_AGENT_TOKEN` (inline), `PODSTACK_SOCKET`
  (preferindo `agent.sock` quando há token de arquivo ou inline) e
  `PODSTACK_MCP_CLIENT` (rótulo `--client`, propagado ao `agent.hello`/auditoria e
  a `_meta.client`/`clientInfo.name`; nunca usado para autorização; `--client`
  vazio/whitespace vira `unknown` e **não** herda `PODSTACK_MCP_CLIENT` do
  processo pai); `EnvGuard` restaura o ambiente ao final. Um lock serializa
  chamadas in-process (o runner da CLI usa env do processo).
- Fallback `PODSTACK_MCP_EXEC=subprocess` (ou `--exec subprocess`) para
  diagnóstico/paridade: `env_clear()` + allowlist estrita (`HOME`, `USER`,
  `PATH` mínimo, `XDG_*`, `PODSTACK_AGENT_TOKEN_FILE`, `PODSTACK_SOCKET`,
  `PODSTACK_AGENT_SOCKET`, `PODSTACK_CONTROL_SOCKET`, `PODSTACK_PODMAN_SOCKET`,
  `PODSTACK_LOG_LEVEL`, `PODSTACK_MCP_CLIENT`; cliente vazio remove a chave no
  filho), repassando `PODSTACK_AGENT_TOKEN` apenas
  quando é o token do contexto (inline), nunca herdado do ambiente amplo;
  `kill_on_drop`. O timeout do subprocesso vem de `PODSTACK_MCP_SUBPROCESS_TIMEOUT`
  quando definido, senão do `operation_timeout` do RPC da tool (+30 s de margem;
  pull/build/compose/export/etc. ficam bem acima de 60 s), senão 60 s. Nunca usa `sh -c`.
- `podstack_cli` é a interface congelada (`run_async(Vec<String>, &mut dyn CliIo) -> i32`,
  `BufferIo`); a implementação completa dos comandos é do agente de CLI em
  paralelo. Neste worktree os comandos de domínio ainda respondem
  `PODSTACK_NOT_IMPLEMENTED`, que o MCP mapeia para `isError:true` estável.

## 5. Daemon: `agent.sock` (política, aprovação, auditoria)

Arquivos: `crates/podstack-daemon/src/{agent,admin,server}.rs`.

- **Socket/token:** `agent.sock` (`0600`, dir `0700`, `SO_PEERCRED` mesmo uid) é
  aberto quando `agent.mcp.enabled=true` (default `false`; `--no-agent` desliga
  e `--agent-socket PATH` força em dev). Primeira mensagem obrigatória:
  `agent.hello {token, client, version, pid}`; token cru lido de
  `paths::token_dir/<client>.token` (`0600`, dir `0700`) e comparado em tempo
  constante. Token inválido/ausente → `PODSTACK_PERMISSION_DENIED` (conexão sem
  sessão não chama mais nada). `client` é rótulo de auditoria; a identidade
  canônica é o nome do arquivo de token.
- **Política (autoridade no core):** `policy::evaluate` com default **Trusted**
  (D16): classe 0/1 permite; classe 2 pede aprovação salvo
  `agent.trustDestructive=true`; classe 3 pede aprovação sempre (com feature
  gates `agent.exec.enabled`/`agent.files.enabled`; defaults `true` por D17);
  classe 4 e fora do catálogo negam sempre. `read-only` nega 1–3; `ask`
  permite 1 e pergunta 2/3; `allowTools` restringe, `denyTools` vence; rootful
  sem `agent.allowRootful` nega mutações (usando o `engine.mode` ativo do daemon
  até restart, não o valor recém-salvo em settings). `settings.set` via agente
  só aceita allowlist fixa (`general.language`, `appearance.theme`,
  `machines.cpus/memoryBytes/diskBytes/isolated/default`);
  `agent.*`/`engine.*`/`network.*`/etc. negados. Caminhos do host
  (`mounts[].source`/`src`, `userDataPath`, files upload/download em todos os
  aliases `sourcePath`/`source_path`/`source`/`localPath`/`local_path`/
  `destination`, exports/imports, `context*`, projeto Compose) são validados
  contra as raízes canônicas de `agent.allowedLocalPaths` (vazio bloqueia tudo),
  rejeitando `..`, symlink escape e caminhos fora da raiz.
- **Aprovação:** classe 2/3 cria `ApprovalRequest` (id `apr_…`,
  capability, `args_hash` canônico redigido, risco, alvo, resumo, `expiresAt`)
  e bloqueia a chamada até decisão via RPC humano `agent.approvals.list` /
  `agent.approvals.decide {id, decision: allow-once|allow-session|deny}`.
  Timeout (`agent.approval.timeoutSeconds`, default 120 s) **nega** com
  `PODSTACK_CONSENT_REQUIRED` e registra `decision:"timeout"`. Negação do
  usuário idem (`denied-user`). Aprovação é vinculada a `(client, capability,
  hash(args))`; mudar args invalida. `allow-session` cria TTL de 1 h apenas
  para classe ≤ 2 (classe 3 nunca tem sessão).
- **Auditoria (D19b):** `~/.local/state/podstack/agent/audit.jsonl` (`0600`,
  dir `0700`), JSONL append-only com `v`, `ts`, `seq`, `prev_hash`, `hash`
  (SHA-256 sobre forma canônica sem `hash`). Redaction central em anexo
  (segredos em args/env/URL/PEM); saída bruta não é gravada (só status, bytes,
  código, duração). Toda chamada autenticada — inclusive leituras, negações,
  timeouts e `agent.hello` — gera registro com cliente, tool, capability,
  risco, decisão, `approvalId`, resultado, `traceId` e `protocolVersion`.
  Retenção `agent.audit.retentionDays` (default 30, faixa 7–90) com cleanup no
  start (remove antigos e reancora a cadeia).
- **RPC humano (control.sock):** `agent.hello`, `agent.status`,
  `agent.policy.get`, `agent.approvals.list/decide`, `audit.query`
  (filtros client/tool/capability/decision/risk/since/until + paginação),
  `audit.verify` (primeiro elo inválido), `audit.export` (JSON/CSV `0600`,
  aplica filtros since/actor/tool/result, valida traversal/symlink antes de criar
  diretórios e recusa sobrescrever o audit), `operations.create/get/cancel/list`.
  O cache incremental por inode/tamanho/mtime e fingerprint dos bytes antes do offset (só relê
  bytes anexados; rotação, truncamento ou truncate+regrow invalida) é limitado às últimas
  `MAX_AUDIT_CACHE_ENTRIES` (10 000) entradas e usado apenas para agregações de conexões
  (`agent.connections.list`). `audit.query` e `audit.export` leem o JSONL completo em
  streaming (o arquivo é a fonte de verdade, inclusive para registros mais antigos que o cap):
  `audit.query` pagina (limit 1..1000) e `audit.export` grava JSON/CSV em streaming no arquivo
  temporário `0600` sem montar a saída inteira em memória; `audit.verify` continua verificando
  a hash-chain do arquivo inteiro. `operations.create` é exclusivo
  do `control.sock` (humanos); `agent.sock` nega `operations.create`, além de
  `agent.approvals.*`/`audit.*`, e `agent.hello` é só o handshake.
- **Operações:** `OperationStore` em `state_dir/operations.json` (`0600`) com
  `op_…`, estado (`queued|running|succeeded|failed|cancelled`), progresso,
  result/error; `operations.cancel` é idempotente em terminal. No restart, operações
  não terminais viram `failed` (`PODSTACK_INTERRUPTED`); terminais expiram pelo
  `ttl_seconds` e a lista é limitada a 500 entradas (poda no open/list/create).
- **Idempotência:** o cache é escopado por método + cliente autenticado (ou `control`)
  + chave; reutilizar a mesma chave com params canônicos diferentes retorna
  `PODSTACK_CONFLICT` (`PODSTACK_IDEMPOTENCY_CONFLICT`), sem reexecutar a mutação.
- **MCP/socket:** com `PODSTACK_AGENT_TOKEN_FILE` ou `PODSTACK_AGENT_TOKEN` (inline)
  configurado, `podstack mcp` sempre usa `PODSTACK_AGENT_SOCKET`/`agent.sock` e ignora
  `PODSTACK_SOCKET` (nunca desvia para `control.sock` sem política/aprovação/auditoria).

## 6. `podstack agent` e skill (`crates/podstack-agent`)

- Comandos no binário `podstack`: `agent install [CLIENT]` (`--client`,
  `--project`, `--print`/`--dry-run`, `--update`, `--rotate`), `agent uninstall
  [CLIENT]`, `agent status [--json]`, `agent doctor [--json]`, `agent
  print-config [CLIENT]`, `--transport stdio` (único suportado; D18). O cliente
  é aceito como posicional (`podstack agent install claude-code --print`) ou
  via `--client ID`; os comandos da CLI rodam via `run_async` no runtime do
  binário.
- Clientes (D18b): **claude-code, codex, pi, cursor, opencode** (D18b), com
  caminhos de skill/config do spec 08 §5.3 (escopo usuário e projeto):
  - claude-code: `~/.claude/skills/podstack`, `~/.claude.json` / `.mcp.json`
  - codex: `~/.agents/skills/podstack`, `~/.codex/config.toml` (bloco TOML
    delimitado `# >>> podstack mcp >>>` / `# <<< podstack mcp <<<`)
  - pi: `~/.pi/agent/skills/podstack` (`.pi/skills` em projeto),
    `~/.pi/agent/mcp.json` / `.pi/mcp.json`
  - cursor: `~/.cursor/skills/podstack`, `~/.cursor/mcp.json`
  - opencode: `~/.config/opencode/skills/podstack` (`.agents/skills` em
    projeto), `~/.config/opencode/opencode.json` (`mcp.local`)
- `install`: cria/rotaciona token de 32 bytes (`hex`, `0600`) em
  `paths::token_dir` (`0700`), grava config apontando
  `PODSTACK_AGENT_TOKEN_FILE` (token **nunca** inline), grava skill e atualiza
  manifesto `~/.local/share/podstack/agent/installed.json` (`0600`; entradas de
  projeto gravam também `projectPath` canônico e são chaveadas por ele, então
  projetos distintos coexistem). JSON e TOML existentes são mesclados
  preservando outras entradas; backup `<arquivo>.podstack.bak` antes de
  alterar/remover. Idempotente.
- `--print`/`--dry-run`: imprime cliente, escopo, path do token/config/skill e
  snippet MCP sem criar nada.
- `--update` exige instalação no escopo pedido (entrada de manifesto ou config
  MCP correspondente); o token compartilhado entre escopos não é prova de
  instalação e não autoriza escrever no HOME. Em `--project`, o alvo é a entrada
  cujo `projectPath` canônico corresponde ao cwd; cwd de outro projeto ou fora
  dele recusa com erro claro e sem efeitos.
- `status`/`doctor` validam os caminhos de projeto gravados no manifesto
  (preferindo a entrada correspondente ao cwd quando há vários projetos); fora
  de um projeto instalado não emitem warnings de projeto.
- `uninstall`: remove entrada MCP (preservando o resto do arquivo, backup antes
  de remover arquivo vazio), skill e a entrada de manifesto do alvo; `--project`
  só remove o projeto cujo path canônico corresponde ao cwd (erro claro sem
  efeitos se divergente/ambíguo). Revoga o token quando aplicável (preserva-o
  enquanto houver instalação de usuário ou outro projeto ativo).
- `status --json`: por cliente `installed`, `scope` (`user`/`project`/null),
  `tokenPresent`, `tokenMode`, `skillVersion`, `skillOutdated`, `skillPresent`,
  `configDrift`, `scopes.user`/`scopes.project` (cada um com `installed`,
  `configPath`, `skillPath`, `skillPresent`, `configDrift`, `skillVersion`,
  `skillOutdated`), `capabilitiesDigest`, além de `installations` e `agentSocket`.
  Os campos de topo refletem o escopo ativo (usuário se instalado; senão projeto).
- `doctor --json`: checks de binário, versão/digest, `token_dir` (0700),
  `token_file` (0600), `agent_socket` presente, e config/skill/drift validados
  separadamente para cada escopo instalado (`user` e `project`, com o escopo no
  `detail`); instalação só de projeto não gera warning falso de usuário.
- **Skill gerada localmente** (sem download remoto, D19), formato Agent Skills
  com progressive disclosure: `SKILL.md` (frontmatter `name`/`description`/
  `license`/`compatibility`/`metadata` com versão e digest), `references/tools.md`
  gerado do catálogo (69 tools + risco/nível/RPC), `references/safety.md`
  (classes, confirmação antes de destrutivas, limites, prompt injection, limite
  same-UID), `references/troubleshooting.md` (códigos/exit codes/remediações) e
  `scripts/podstack-check.sh` (`0755`, leitura). Inclui fluxos de containers,
  VMs, logs, port-forward, arquivos e aviso explícito de prompt injection.

## 7. Settings e defaults (`crates/podstack-core/src/settings.rs`)

Chaves `agent.*` adicionadas com validação: `agent.mcp.enabled=false`,
`agent.policy=trusted` (D16), `agent.trustDestructive=false`,
`agent.exec.enabled=true` e `agent.files.enabled=true` (D17),
`agent.allowedLocalPaths=[]`, `agent.allowTools=[]`, `agent.denyTools=[]`,
`agent.output.maxBytes=65536` (16 KiB–1 MiB), `agent.rateLimitPerMinute=60`
(10–300), `agent.callTimeoutSeconds=30` (5–120),
`agent.approval.timeoutSeconds=120` (15–300), `agent.audit.retentionDays=30`
(7–90), `agent.allowRootful=false`, `agent.mcp.http.enabled=false`,
`agent.mcp.httpPort=7847`. Config em `config.json` (`0600`), escrita atômica
(temporário exclusivo + fsync + rename) e serializada no daemon; `settings.reset`
sem `key` repõe os defaults conhecidos preservando chaves extras/migradas
(`schemaVersion`, `setup.*`, `network.proxy`).

## 8. Testes herméticos

- `crates/podstack-mcp/tests/catalog.rs`: 69 tools únicas/ordenadas, schemas
  2020-12 válidos, anotações coerentes com risco, validação de args (extra,
  tipo, faixa, enum, `anyOf`, required, padrões), erro de argv/`confirm`.
- `crates/podstack-mcp/tests/server.rs`: eras `2026-07-28`/legado, `ping`,
  erros JSON-RPC, `tools/call` (desconhecida, inválida, stub), subprocesso com
  `env_clear` (allowlist), operação longa, streaming limitado + progresso +
  `untrusted`.
- `crates/podstack-daemon/tests/agent.rs`: `agent.hello`/token inválido/sem
  auth, isolamento `control.sock` vs `agent.sock`, matriz de política
  (`read-only`, `trusted`, `trustDestructive`, classe 4/fora do catálogo,
  allowlist de settings, feature gates, rootful), aprovação allow-once/
  allow-session/deny/timeout + binding por args + redaction, auditoria
  query/export/verify/tamper, operações e `agent.status`/`policy.get`.
- `crates/podstack-daemon/tests/daemon.rs`: permissões de dir/socket, bind,
  `--no-agent`.
- `crates/podstack-agent/tests/agent.rs`: install/uninstall dos 5 clientes em
  HOME/XDG temporários (token 0600, dir 0700, config sem token, skill completa,
  manifesto 0600, idempotência), dry-run sem efeitos, backup/merge JSON/TOML,
  escopo projeto, status/doctor/drift, uninstall de projeto preserva token do
  usuário, `print-config`.
- `crates/podstack-core/tests/core.rs`: paths, redaction, auditoria
  (hash-chain, tamper, retenção total/parcial com reanchor), política,
  settings, operações.

## 9. Decisões e limitações para o merge

- **D16/D17:** default `trusted`, com classe 2/3 ainda exigindo aprovação no
  app; `exec`/`files` habilitados por default (D17), mas sempre classe 3 com
  aprovação por chamada. `agent.allowRootful=false` continua negando mutações em
  rootful.
- **TTY interativo:** não há tool de TTY/console interativo (anti-padrão do spec
  08 §3.3 e incompatível com o catálogo fixo de 69 tools); exec é one-shot
  (`machines_exec`), console serial é leitura limitada (`machines_logs`) e
  port-forward é gerido por `machines_ports_*`. Avaliar em PR próprio se D17
  exige TTY real via extensão MCP separada.
- **Dry-run em massa:** `prune` exige `confirm:true` (prévia recomendada via
  `system_df`); campo `dryRun` por tool não foi adicionado nesta etapa (o CLI
  ainda stub não o define). Prune genérico `system.reset`/`prune all` fica fora.
- **Rate limit/output cap por byte:** aplicados (`agent.rateLimitPerMinute` no
  `agent.sock` por cliente e `agent.output.maxBytes` no resultado final MCP,
  inclusive erros); o corte por linhas e o `followSeconds ≤ 10` também estão
  ativos. Limite de chamadas em voo (4) não foi implementado neste porte.
- **`tokens.json` com hash:** o token cru fica em `tokens/<client>.token`
  (`0600`) e o daemon autentica por comparação em tempo constante; o arquivo
  espelho de hashes SHA-256 não foi criado nesta etapa.
- **`agent.mcp.enabled`:** `podstackd` só abre o `agent.sock` quando a chave é
  `true` (default `false`); `--no-agent` desliga e `--agent-socket` força em
  dev. Testes de integração montam `Daemon` diretamente com socket explícito.
- **`podstack-cli` em paralelo:** a execução in-process depende do runner do
  CLI; neste worktree, comandos de domínio ainda retornam
  `PODSTACK_NOT_IMPLEMENTED` e os testes validam argv/erro/transporte, não a
  chamada final ao Podman/QEMU.
- **K8s/domínios/helper/updates/setup:** fora do catálogo por decisão do porte;
  `is_forbidden_rpc` bloqueia no `agent.sock` mesmo em `trusted`.
