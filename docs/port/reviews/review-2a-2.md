# Ponytail review 2a-2 — daemon/core/podman limits, timeouts and cache

**Scope:** commits `0717d0d`, `f1bc150`, `fdd642d` (daemon/core side only), `651e1f6` on `feat/rust-gpui-port` (HEAD `88ffd3f`). Static review of changed handlers, shared helpers, callers and tests. `4b21046` touches only machine files, so nothing to review here for core/podman.

**Assumed load:** one Linux user with CLI/GUI on `control.sock`, plus agent/MCP sessions on `agent.sock`; logs, streams and audit keep growing during the day.

What this change does: It adds per-method timeouts, prunes persisted operations and marks interrupted ones failed, scopes idempotency by method/client/params, rejects oversized NDJSON responses, caches audit reads incrementally, follows daemon logs, and caps stream log/build collection, list filters and volume import sizes.

## Must fix

1. **Audit cache skips the start of a file after in-place truncate and regrow** (`crates/podstack-daemon/src/agent.rs:491-520`)
   - **What this is:** The incremental audit cache appends from `cache.offset` whenever the inode is the same and `len > cache.offset`.
   - **Problem:** It only resets on `len < cache.offset`. If `audit.jsonl` is 100 bytes and cached, then truncated to 0 and rewritten to 200 bytes (`copytruncate` rotation or a rewrite), the next query reads from byte 100. The first 100 bytes of the new file are skipped, old entries stay, and new lines are mixed with stale ones.
   - **Fix:** Keep a small fingerprint of the bytes just before `cache.offset` (for example hash of the last 256 bytes) and verify it before an incremental read; on mismatch read from 0. Add a test that truncates and rewrites a larger file.
   - **If we skip it:** Audit query/export silently returns stale and missing entries after log rotation.

2. **Operation pruning deletes active operations when more than 500 are active** (`crates/podstack-core/src/operations.rs:159-168`)
   - **What this is:** `prune_state` removes terminal expired entries, then enforces `MAX_OPERATIONS` using `oldest_index(true).or_else(|| oldest_index(false))`.
   - **Problem:** When all 500+ operations are `Queued`, `Running` or `WaitingApproval`, the fallback removes the oldest non-terminal operation. Concrete: 501 queued operations exist; the next `ops_update`/`ops_create` prunes op #1, so its progress update later fails with `OperationNotFound` and `operations get` loses it.
   - **Fix:** Only remove terminal entries. If the cap is still exceeded with active entries, reject new creates (conflict/backpressure) or keep active entries. Add a test with `MAX_OPERATIONS + 1` non-terminal entries.
   - **If we skip it:** Live operation records disappear under load and their updates/errors are lost.

3. **Log stream byte cap is bypassed by a line without a newline** (`crates/podstack-podman/src/logs.rs:134-139, 197-199, 340-353`)
   - **What this is:** `process_payload` appends payload bytes to `stream_buffers[stream]` and only drains on `\n`; `MAX_COLLECTED_BYTES` is checked only in `LineSink::push` for complete lines.
   - **Problem:** A container printing a long line with no newline grows `stream_buffers` for the whole read window (30 s or follow window) with no limit. The sink budget is never reached because no line is emitted, so memory grows with all bytes read and can OOM the daemon.
   - **Fix:** Bound `stream_buffers` (for example keep at most `MAX_LINE_BYTES`, discard/truncate beyond it and count `dropped`/`truncated`), and enforce a total read-byte budget in `read_log_stream`. Add a test feeding more than the limit without `\n`.
   - **If we skip it:** A misbehaving container can exhaust daemon memory despite the new cap.

4. **Build steps grow without bound and are parsed before the line/byte caps** (`crates/podstack-podman/src/builds.rs:585-618`, response at `:80`)
   - **What this is:** `process_build_line` pushes into `steps` on every matching `STEP` line before checking `max_lines` or `MAX_COLLECTED_BYTES`.
   - **Problem:** After `lines` reaches `max_lines` or the byte budget is full, `steps` still grows for every later line. `BuildRecord.steps` keeps all of them and `builds.get` returns them all. Concrete: a build prints 100k `STEP 1/1: x` lines; log lines stop at 5000, but `steps` keeps growing and `builds.get` becomes larger than 8 MiB and fails.
   - **Fix:** Run the line/byte cap checks before `parse_step` and `steps.push`; cap or dedupe `steps` by `max_lines` as well. Add a test with many step lines beyond `maxLines`.
   - **If we skip it:** Builds bypass the new memory/response limits and can break `builds.get`.

5. **Idempotency check and cache write are still not atomic** (`crates/podstack-daemon/src/server.rs:840-847`; `crates/podstack-daemon/src/agent.rs:420-466`)
   - **What this is:** `dispatch_with_operations` checks the idempotency cache, awaits `services.dispatch`, then stores the result. (Also reported in review 2a-1 #3 and still present.)
   - **Problem:** Two concurrent requests with the same method/client/key both miss the cache and both execute the mutation. The second result overwrites the first cache entry. A client retry while the first long mutation is still running duplicates side effects.
   - **Fix:** Under one mutex, reserve the key with its fingerprint and an in-flight state before dispatch; reject a second call with the same key as conflict/in-progress or wait for it; remove the reservation on error. Add a concurrent same-key test asserting the handler ran once.
   - **If we skip it:** Retrying with an idempotency key can still create duplicate containers, pulls or files.

## Should fix

6. **Follow reads are missing from `operation_timeout`, so the default 30 s timeout cuts them off** (`crates/podstack-protocol/src/timeout.rs:36-85`; `crates/podstack-daemon/src/builtin.rs:607-608`; `crates/podstack-cli/src/rpc.rs:103-109`)
   - **What this is:** `system.logs` allows `followSeconds` up to 60 s and `machines.console` follows up to 30 s, but neither method is in `operation_timeout`.
   - **Problem:** `podstack system logs --follow --for 60s` gets the default 30 s timeout on both the CLI client and the agent outer timeout. The daemon keeps the blocking read alive for up to 60 s while the caller already sees `PODSTACK_TIMEOUT`; repeated calls can tie up `spawn_blocking` threads.
   - **Fix:** Add entries for follow reads based on `followSeconds` (capped at 60/30 s) plus a small margin, or derive the timeout from the params for these methods. Add a test for `system.logs` with `followSeconds: 45`.
   - **If we skip it:** Documented follow commands time out before their requested window ends.

7. **Every response is serialized twice, and agent responses three times** (`crates/podstack-daemon/src/server.rs:368-388, 790-794`; `crates/podstack-protocol/src/framing.rs:98-105`)
   - **What this is:** `write_response_bounded` serializes the whole response to measure its size, then `write_frame` serializes it again. `handle_agent_request` also serializes every successful result just to record its byte count for audit.
   - **Problem:** This doubles CPU and peak memory for every response, and triples it for agent responses. An oversized response is fully serialized (for example 50 MB) before the fallback error is built, so the new limit does not prevent the allocation it is meant to avoid.
   - **Fix:** Serialize once into `Vec<u8>` (or a helper returning bytes), check the size, then write those bytes directly with `\n` and flush. For agent audit, use the serialized size from that single pass or skip the byte count.
   - **If we skip it:** Large log/build/list responses cost 2–3× memory and CPU, and oversized ones allocate the full payload before being rejected.

8. **`system.logs` follow can skip lines after append, truncate/regrow or a very long line** (`crates/podstack-daemon/src/builtin.rs:609-616, 642-675`)
   - **What this is:** After the initial read, `offsets` is seeded from the files' current `metadata().len()`. It resets only when `len < offset`.
   - **Problem:** Lines appended between the initial read and the metadata snapshot are skipped. A file truncated and regrown past the old offset is read from the old offset, skipping its new prefix. A line longer than `MAX_LOG_SCAN_BYTES` with no newline gives `complete = 0`, so the offset never advances and later lines are never read.
   - **Fix:** Track the actual byte offsets consumed by the initial read, reset on inode change/truncation, and advance/skip past oversized unterminated lines (mark `truncated`). Add follow tests for append-during-start and regrow past the old length.
   - **If we skip it:** Follow mode drops log lines in common rotation/race cases.

9. **Operation TTL can panic on overflow when opening the store** (`crates/podstack-core/src/operations.rs:142-143`)
   - **What this is:** `is_expired` computes `updated + chrono::Duration::seconds(ttl_seconds.min(i64::MAX as u64) as i64)`.
   - **Problem:** `ttl_seconds` is read from JSON. `i64::MAX` seconds is far beyond chrono's date range, and chrono's `DateTime + Duration` panics on overflow. A corrupted or hand-edited `operations.json` with a huge `ttl_seconds` crashes daemon startup in `OperationStore::open`.
   - **Fix:** Clamp the TTL to a sane maximum (for example 30 days) and use `checked_add_signed`; treat `None` as not expired. Add a test with `ttl_seconds = u64::MAX`.
   - **If we skip it:** One bad persisted value prevents the daemon from starting.

10. **Audit cache deep-copies the whole history on every append and never bounds memory** (`crates/podstack-daemon/src/agent.rs:516-531, 984`)
    - **What this is:** `audit_entries` clones the entire `Vec<Value>` whenever new bytes are appended, and `connections_json` as well as `audit.query` call it.
    - **Problem:** With an audit file of 100k lines, each new append followed by a query/list call copies all parsed entries (O(n) per update, O(n²) over time) and keeps the full history in memory for the daemon lifetime. `connections_json` is used for client listing, so it keeps paying this cost even when only the last entry per client is needed.
    - **Fix:** Avoid cloning when the cache owns the only `Arc` (`Arc::try_unwrap`/`make_mut`), or append in place and only clone on a real snapshot overlap. Consider a bound or tail-only view for connection summaries.
    - **If we skip it:** Audit queries and agent connection listings get slower and use more memory as the audit log grows.

## Nice to have

11. **Negative list `limit` silently becomes unlimited** (`crates/podstack-podman/src/util.rs:484-493`)
    - **What this is:** `limit` is read as `i64`, clamped with `.max(0)`, and `0` means `usize::MAX`.
    - **Problem:** `volumes.list {"limit": -1}` (or `images.list`/`networks.list`) returns every item despite the documented 1000-item cap and can produce an oversized response.
    - **Fix:** Reject negative `limit`/`offset` with `PODSTACK_INVALID_PARAMS` (or clamp to 1/0 for offset). Add a test for `limit: -1`.
    - **If we skip it:** Malformed numeric input bypasses pagination instead of failing clearly.

Verdict: fix 1–5 first.
Not checked: I did not compile or run tests, nor exercise a live daemon/Podman/agent session; `4b21046` was only inspected via its file list (machines only, no core/podman changes).

## Resolution — Review 2 (2c-1)

| Item | Status | Rationale |
|---|---|---|
| 1 | FIXED | Cache de auditoria guarda fingerprint SHA-256 dos até 256 bytes antes do offset; se o tamanho diminuiu, inode/identidade mudou ou o fingerprint diverge (truncate+regrow), relê do zero. Teste trunca e reescreve arquivo maior no mesmo inode. |
| 5 | FIXED | Idempotência atômica com reserva pending/fingerprint por método+cliente+chave e espera de concorrentes (mesma solução de 2a-1 #3); teste concorrente confirma execução única. |
| 6 | FIXED | `operation_timeout` cobre `system.logs` e `machines.console` conforme `followSeconds`/`follow` (caps 60 s/30 s + 10 s de margem) e devolve `None` para leituras sem follow; testes de janela/cap. |
| 10 | FIXED | Cache de auditoria usa `VecDeque` com append in-place (`Arc::make_mut`) sem clonar o histórico a cada append e limite `MAX_AUDIT_CACHE_ENTRIES` (10 000 mais recentes); teste com muitos appends e histórico acima do cap. |

## Resolution — Review 2 (2c-2)

| Item | Status | Rationale |
|---|---|---|
| 2 | FIXED | `3a952e0` — `prune_state` só remove operações terminais; ativas (`Queued`/`Running`/`WaitingApproval`) permanecem mesmo acima de `MAX_OPERATIONS`; teste com `MAX_OPERATIONS + 7` ativas. |
| 3 | FIXED | `f87e1c2` + ajuste 2c-2 — `stream_buffers` descarta linha sem `\n` acima de `MAX_LINE_BYTES` (conta `dropped`/`truncated`), varredura usa offset incremental e drain único (sem O(n²)), `feed` não clona/drena payload por frame e `read_log_stream` impõe teto total de bytes lidos; testes de linha gigante e milhares de frames. |
| 4 | FIXED | `f87e1c2` — caps de linhas/bytes aplicados antes de `parse_step`/`steps.push`; `steps` limitado e deduplicado por índice; teste com 10 000 linhas `STEP` e `maxLines: 5`. |
| 7 | FIXED | `c09537c` — `write_response_bounded` serializa uma vez com writer limitado (`serialize_bounded`, aborta sem materializar payload acima do teto), reutiliza os bytes em `write_frame_bytes` e devolve `PODSTACK_RESPONSE_TOO_LARGE` compacto; audit de agente omite a serialização só para medir `bytes`; testes de limite exato/ultrapassado e respostas gigantes. |
| 8 | FIXED | `c09537c` — follow de `system.logs` usa o offset real consumido, revalida inode e cauda/prefixo (truncate/regrow relê do zero), avança sobre linha gigante sem newline marcando `truncated` e descarta até o próximo newline; testes de regrow e linha gigante. |
| 9 | FIXED | `3a952e0` — TTL persistido limitado a 30 dias e soma com `checked_add_signed` (overflow/`None` = não expirada); teste com `ttl_seconds = u64::MAX` na abertura do store. |
| 11 | FIXED | `f87e1c2` — `limit`/`offset` negativos em `apply_list_params` retornam `PODSTACK_INVALID_PARAMS` (documentado em `api-rpc.md`); testes de valores negativos. |
