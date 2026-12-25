# Resolution — Review 2 (rodada 2c)

Status consolidado dos 25 achados de `review-2a-1.md` (6), `review-2a-2.md` (11) e
`review-2b.md` (8) em `feat/rust-gpui-port`. Sem WONTFIX/NOT REPRODUCIBLE.

## 2a-1 — MCP/CLI

| # | Status | Rationale / commit |
|---|---|---|
| 1 Must | FIXED | `afc6909` — `confirm_destructive` só dispensa prompt quando `PODSTACK_CAPABILITY` está acompanhado de token (arquivo ou inline) e socket resolvido é `agent.sock`; em `control.sock` segue exigindo `--yes`/TTY. Testes humano vs agente. |
| 2 Must | FIXED | `d3a43ae` — `PODSTACK_AGENT_TOKEN` inline entra em token mode em `McpServer::new`, `exec::resolve_socket` e no env do CLI (in-process/subprocess); combos de env testados. |
| 3 Must | FIXED | `a00bcf7` — reserva atômica de idempotência (`idempotency_reserve`) com estado pending/fingerprint e espera de concorrentes; liberação RAII em erro; teste concorrente executa uma vez. |
| 4 Should | FIXED | `afc6909` — removidos os blocos `offset` mortos de `volume/network/pod create`. |
| 5 Should | FIXED | `d3a43ae` — teste MCP grava método+params no stub e valida `containers.list` (offset/labels), `machines.logs` follow, `machines.ports.set` labels/LAN e `compose.up` file/services/detach. |
| 6 Nice | FIXED | `afc6909` — `docs/port/07-agentic-cli.md` sem prometer `--sort`. |

## 2a-2 — daemon/core/podman

| # | Status | Rationale / commit |
|---|---|---|
| 1 Must | FIXED | `a00bcf7` — cache de auditoria valida hash dos 256 bytes antes do offset; truncate/regrow/inode diferente relê do zero; teste de rotação. |
| 2 Must | FIXED | `3a952e0` — poda só remove terminais; operações ativas permanecem acima do teto; teste com `MAX_OPERATIONS+7` ativas. |
| 3 Must | FIXED | `f87e1c2` — `stream_buffers` descarta linha sem newline acima de `MAX_LINE_BYTES` (conta dropped/truncated) e `read_log_stream` impõe teto total de leitura; teste linha gigante. |
| 4 Must | FIXED | `f87e1c2` — caps de linha/bytes antes de `parse_step`/`steps.push`, steps limitados e deduplicados por índice; teste 10k STEP com maxLines 5. |
| 5 Must | FIXED | `a00bcf7` — mesma solução atômica de 2a-1 #3 (deduplicado). |
| 6 Should | FIXED | `b6b2408` — `operation_timeout` cobre `system.logs`/`machines.console` conforme `followSeconds` (caps 60 s/30 s + margem); testes. |
| 7 Should | FIXED | `c09537c` — resposta serializada uma vez com writer limitado (não materializa payload acima do frame) e reutilizada em `write_frame_bytes`; audit de agente não serializa só para medir bytes; teste no limite. |
| 8 Should | FIXED | `c09537c` — follow usa offset real consumido, revalida inode/prefixo (truncate/regrow), avança/descarta linha gigante sem newline com `truncated`; testes de regrow e linha gigante. |
| 9 Should | FIXED | `3a952e0` — TTL limitado a 30 dias + `checked_add_signed`; teste `ttl_seconds = u64::MAX`. |
| 10 Should | FIXED | `a00bcf7` — cache de auditoria com `VecDeque`+`Arc::make_mut` e teto `MAX_AUDIT_CACHE_ENTRIES`; testes de muitos appends. |
| 11 Nice | FIXED | `f87e1c2` — `limit`/`offset` negativos retornam `PODSTACK_INVALID_PARAMS`; testes. |

## 2b — máquinas / GUI / doctor

| # | Status | Rationale / commit |
|---|---|---|
| 1 Must | FIXED | `bf20d31` — lock de imagem via `flock(LOCK_EX|LOCK_NB)` sem unlink/heurística de PID; testes de exclusão e corrida. |
| 2 Should | FIXED | `bf20d31` — `catch_unwind` em `spawn_machine_blocking` converte panic em erro e acorda o future; teste. |
| 3 Should | FIXED | `bf20d31` — `Drop` de `FakeSetup` lê pidfiles, valida processo fake, envia TERM/KILL e colhe; suíte sem `fake-qemu` vivo. |
| 4 Should | FIXED | `27365dd` — validação GUI aceita bind de arquivo existente e destino `/`, igual ao engine; testes. |
| 5 Should | FIXED | `27365dd` — teste usa `~/podstack-missing-<pid>-<ns>` sem depender de `~/src`. |
| 6 Should | FIXED | `bf20d31` — `is_cached` valida sidecar + `mtimeNs`/tamanho e re-hasheia checksum quando metadados mudam; teste de adulteração same-size. |
| 7 Should | FIXED | `bf20d31` — `ports.set` persiste candidato e só troca meta em sucesso; erro de restart é mesclado/visível; testes de falha. |
| 8 Nice | FIXED | `8db4558` — `agent doctor` computa `doctor_report()` uma vez e reutiliza em texto/JSON (`doctor_with_report`); testes de exit/output existentes. |
