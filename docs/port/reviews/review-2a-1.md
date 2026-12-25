# Ponytail review 2a-1 — MCP/CLI fixes

**Scope:** commits `2fa0d50`, `1a0de70`, `489f8af`, and the MCP/CLI-facing effects of `fdd642d` on `feat/rust-gpui-port` (HEAD `e8cc0cc`). Static review of changed handlers, catalog, tests and direct callers.

**Assumed load:** one Linux user running human CLI/GUI on `control.sock` and one or more agent/MCP sessions on `agent.sock`, sometimes at the same time.

What this change does: It makes MCP destructive tools pass `--yes` and skip the local CLI prompt, aligns several MCP tool arguments with the real CLI parser, removes the unused `--sort` flag, routes token-file MCP traffic to `agent.sock`, and changes daemon idempotency/filters/follow, which the CLI and MCP call.

## Must fix

1. **Any non-empty `PODSTACK_CAPABILITY` skips destructive confirmation, even on `control.sock`** (`crates/podstack-cli/src/app.rs:212-217`)
   - **What this is:** `confirm_destructive` now returns `Ok` when `PODSTACK_CAPABILITY` is set in the environment.
   - **Problem:** It does not check that a token is present or that the target is `agent.sock`. Concrete: `PODSTACK_CAPABILITY=containers.remove podstack container rm web` (or an exported variable left in the shell) deletes the container with no `[y/N]` prompt, talking to `control.sock` where there is no daemon policy, approval modal or audit. The MCP path already inserts `--yes`, so this bypass is not needed for it.
   - **Fix:** Require the agent token too when receiving this bypass, or delete the `PODSTACK_CAPABILITY` bypass and rely on the `--yes` that `build_argv` already adds for destructive tools. Add a test: control-socket stub, `PODSTACK_CAPABILITY=containers.remove`, no `--yes`, expect `PODSTACK_CONFIRMATION_REQUIRED`.
   - **If we skip it:** Any inherited env var silently disables the last guard before a destructive command on the human socket.

2. **Inline `PODSTACK_AGENT_TOKEN` does not enter token mode and falls back to `control.sock`** (`crates/podstack-mcp/src/exec.rs:77-82, 112`, `crates/podstack-mcp/src/server.rs:410-416`)
   - **What this is:** "Token mode" is detected only by the existence of `PODSTACK_AGENT_TOKEN_FILE`. The CLI RPC also reads `PODSTACK_AGENT_TOKEN`, and MCP's allowlist lists it.
   - **Problem:** If the MCP process is started with only `PODSTACK_AGENT_TOKEN` set, `token_mode` is false; `resolve_socket` picks `PODSTACK_SOCKET` or `control.sock` instead of `agent.sock`. MCP also passes `--yes` and `PODSTACK_CAPABILITY`, so a destructive tool runs on `control.sock` with no policy, approval or audit. `control.sock` ignores `agentToken` (`server.rs` has no `agentToken` check).
   - **Fix:** Treat a non-empty `PODSTACK_AGENT_TOKEN` or `PODSTACK_AGENT_TOKEN_FILE` as token mode in both `McpServer::new` and `exec::resolve_token_file`/`resolve_socket`; extend the socket-selection test for the inline token case.
   - **If we skip it:** A supported token variable silently bypasses the agent security boundary.

3. **Idempotency check and cache write are not atomic; two concurrent retries can both execute** (`crates/podstack-daemon/src/server.rs:840-848`, `crates/podstack-daemon/src/agent.rs:420-455`)
   - **What this is:** `dispatch_with_operations` checks the cache, awaits the mutation, then stores the result.
   - **Problem:** Two concurrent calls with the same `idempotencyKey` (for example a client timeout/retry while the first `pull`, `build` or `remove` is still running) both miss the cache, both call `services.dispatch`, and both mutate. The second result then overwrites the cached first result.
   - **Fix:** Reserve the key before dispatch with a fingerprint and an in-flight state under the same mutex; return conflict or wait for the running call; remove the reservation on error. Add a test with two concurrent same-key requests that asserts the handler ran once.
   - **If we skip it:** Retried mutating calls can duplicate containers, pulls or other side effects even though a key was supplied.

## Should fix

4. **The new `offset` handling is in `volume/network/pod create`, not in list, so it is dead code** (`crates/podstack-cli/src/dispatch.rs:883-888, 1039-1044, 1149-1154`)
   - **What this is:** Commit `2fa0d50` added `offset` parsing to the create handlers of volumes, networks and pods.
   - **Problem:** Those `self.parse` calls do not accept `offset` (`volume create`: lines 865-870; `network create`: 1013-1018; `pod create`: 1140-1141). `--offset` is rejected as an unknown flag, and `parsed.value("offset")` is always `None`. The three blocks can never run and no list handler gained `--offset`.
   - **Fix:** Delete the three blocks. If list offset was intended, add `offset` to the `parse` value flags of the `ls` handlers (not the create handlers) and pass it to params.
   - **If we skip it:** 18 lines of dead code remain, and the parser test still passes because no sample uses `--offset`.

5. **The new parser test does not check the RPC method or parameters, so wrong mappings pass** (`crates/podstack-mcp/tests/catalog.rs:899-938`)
   - **What this is:** `every_tool_argv_reaches_real_cli_parser` starts a stub daemon and runs every tool argv through the CLI.
   - **Problem:** The stub returns the same generic result for every method and the test only looks for parser error strings; for non-destructive tools it does not assert any RPC happened. A tool mapped to the wrong method or wrong params (for example the dead `offset` blocks in finding 4, or `compose.up --file` project directory/params) still passes.
   - **Fix:** Record each request (method and params) in the stub and assert the expected method and key fields for the tools changed here: `containers.list` offset/labels, `machines.logs` follow, `machines.ports.set` labels, `compose.up` file/services/detach.
   - **If we skip it:** The test proves only that flags parse, not that MCP calls the intended RPC with the intended values.

## Nice to have

6. **Older CLI contract doc still promises global `--sort`** (`docs/port/07-agentic-cli.md:360`)
   - **What this is:** The spec says all lists accept `--limit`, `--cursor`, `--filter`, `--sort`.
   - **Problem:** Commit `1a0de70` removed `--sort`; the CLI now rejects it as an unknown flag. `docs/port/12-cli.md:59` was updated, but `07-agentic-cli.md` still tells readers `--sort` works.
   - **Fix:** Update line 360 to match `12-cli.md` (remove `--sort`).
   - **If we skip it:** Agents/developers following the API spec pass a flag the CLI rejects.

Verdict: fix 1, 2 and 3 first.
Lean: about -18 to -24 lines possible (dead `offset` blocks plus the redundant `PODSTACK_CAPABILITY` bypass if replaced by `--yes`).
Not checked: I did not compile or run tests; I did not exercise real Podman/QEMU or MCP sessions end to end, and reviewed `fdd642d` only where it affects CLI/MCP behavior.

## Resolution — Review 2 (2c-1)

| Item | Status | Rationale |
|---|---|---|
| 1 | FIXED | `confirm_destructive` só dispensa o prompt quando `PODSTACK_CAPABILITY` está presente **com** token de agente (arquivo ou inline) e o socket resolvido é `agent.sock`; em `control.sock` continua exigindo `--yes`/TTY. Testes cobrem control sem token, control com token e agent autenticado. |
| 2 | FIXED | `PODSTACK_AGENT_TOKEN` inline agora conta como token mode em `McpServer::new`, `exec::resolve_socket` e no env passado ao CLI (in-process e subprocess); combos arquivo/inline/ambos/vazio testados. |
| 3 | FIXED | `AgentRuntime::idempotency_reserve` reserva a chave (fingerprint + estado pending) sob o mesmo mutex antes do dispatch; concorrente com mesma chave aguarda/reaproveita o resultado, erro/cancelamento libera via guard RAII. Teste concorrente garante uma única execução. |
| 4 | FIXED | Removidos os blocos `offset` mortos de `volume/network/pod create` (o `--offset` real permanece em `container ls`). |
| 5 | FIXED | Teste de parser MCP agora grava e valida método+params reais do RPC para `containers.list` (offset/labels), `machines.logs` (follow→`machines.console`), `machines.ports.set` (labels/LAN) e `compose.up` (projectDir/file/services/detach). |
| 6 | FIXED | `docs/port/07-agentic-cli.md` atualizado: `--sort` não é aceito, alinhado a `12-cli.md`. |
