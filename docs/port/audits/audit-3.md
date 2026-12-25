# Ponytail audit 3 — Rust + GPUI port

**Scope:** `crates/**`, `Makefile`, and workspace config on branch `feat/rust-gpui-port` (HEAD `186f673`). I read the resolutions of Audits 1–2 and Reviews 1–2 first, then focused on (a) the new/changed code in `a74f742..186f673` and (b) areas still lightly audited: GUI views/components/patterns/polling/approvals, CLI catalog/dispatch/output, `podstack-agent` install/doctor, MCP schemas/exec/streams, the `podstack` binary, Makefile, and tests. The legacy C++/Qt app was not audited.

**What this repo does:** PodStack is a Linux desktop app that manages Podman containers/images/volumes/networks, Compose projects, QEMU/KVM virtual machines, and a local agent layer (CLI, MCP stdio server, policy, approvals, audit log). This audit covers the Rust + GPUI port of that stack.

**Assumed load:** one Linux user running the GUI, the daemon (`podstackd`), CLI commands, and one or more agent/MCP sessions on the same UID. A user has a handful of containers/VMs and a 30-day audit log that can grow past 10,000 entries. Agents may call tools in parallel and retry.

---

## Must fix

1. **GUI does not poll approvals outside the Agents screen** (`crates/podstack-gui/src/app.rs:1143-1191, 1617-1641`)
   - **What this is:** `poll_refresh` runs every 5 s and is the only periodic driver for `BackendCommand::AgentsLoad`, which fetches `agent.approvals.list`.
   - **Problem:** Only `Route::Agents` calls `AgentsLoad` in the poll loop (`app.rs:1175-1184`). `Route::Home`, `Containers`, `Settings`, etc. do not. Concrete: the app opens on Home (the default), an agent calls a tool that needs approval; no `agent.approvals.list` request is made, `approvals` stays empty, `after_approvals_changed` never runs, and no modal or card appears. The agent waits 120 s and the daemon denies the request by timeout. The same happens while the user configures MCP on Settings.
   - **Fix:** Poll approvals/`AgentsLoad` globally on `on_tick` (or at least once per poll cycle) regardless of route, keeping a single in-flight request. Add a test asserting that a pending approval triggers `open_approval_dialog`/card while the route is Home or Settings.
   - **If we skip it:** Agents' mutations silently time out and are denied unless the user happens to be watching the Agents page.

2. **Audit query/export silently drop records older than the newest 10,000** (`crates/podstack-daemon/src/agent.rs:111, 546-625`, `crates/podstack-daemon/src/admin.rs:401-443`)
   - **What this is:** `AgentRuntime::audit_entries` caches parsed audit records in a `VecDeque` capped at `MAX_AUDIT_CACHE_ENTRIES` (10,000), popping the oldest entries. `audit.query` and `audit.export` both read this cache instead of the file.
   - **Problem:** With 10,001 audit lines, the first line is popped on the next append. `podstack audit export --output backup.jsonl` then exports only the newest 10,000 entries and reports `entries: 10000`, silently losing evidence; `audit.query --since <old date>` returns empty/wrong totals, and `agent.connections.list` call counts only include the recent window. The prior behavior read the whole file. Docs only describe a cache bound, not lossy query/export.
   - **Fix:** Keep the file as the source of truth for `audit.query`/`audit.export` (stream/parse the needed range), or keep the cache unbounded for those RPCs and apply a cap only to the `connections` aggregation. Add a test with `MAX_AUDIT_CACHE_ENTRIES + 1` lines asserting export/query sees the first line.
   - **If we skip it:** Audit exports and old-range queries lie by omission, exactly when the user needs the history.

3. **MCP `containers.create` with `start:false` still starts the container** (`crates/podstack-mcp/src/catalog.rs:286, 1464-1466`, `crates/podstack-podman/src/containers.rs:574-576`)
   - **What this is:** The MCP schema exposes `start: boolean` ("Inicia após criar (default true no daemon)") and maps it to CLI `--start`.
   - **Problem:** `build_argv` only emits `--start` when `start` is `true`. When `start:false` is passed, no flag is emitted; the CLI/engine default is `start = true`, so the container is created and started anyway. There is no `--no-start` in the CLI parser (`dispatch.rs:198-213`). Concrete: `podstack_containers_create {"image":"nginx:alpine","start":false}` returns a running container.
   - **Fix:** Add `--no-start` to `container create` and emit it when `start` is explicitly false (or remove the field from the schema and describe that create always starts). Add a tool test that checks argv and params for `start:false`.
   - **If we skip it:** Agents cannot create stopped containers and get an unexpected running workload.

4. **GUI "Acesso SSH" checkbox on New Machine does nothing** (`crates/podstack-gui/src/views/dialogs.rs:498-512`, `crates/podstack-gui/src/backend/rpc.rs:288`, `crates/podstack-machines/src/lib.rs:904-947`, `crates/podstack-machines/src/manager.rs:603-710`)
   - **What this is:** The New Machine dialog has a checkbox that toggles `MachineForm.ssh` and sends `"ssh": self.ssh` in `machines.create`.
   - **Problem:** `handle_create` never reads an `ssh` field, and `Manager::create` always creates an SSH key, allocates an SSH port and writes the SSH config block. Unchecking "Acesso SSH" has no effect: the VM still has SSH access. A user who unchecked it to create a VM without SSH exposure gets the opposite result.
   - **Fix:** Either implement the option in the daemon (skip key/port/SSH config and reject SSH actions when false) or remove the checkbox and field. Add a fake-QEMU test that sends `ssh:false` and checks the created metadata/config.
   - **If we skip it:** The dialog presents a safety control that lies about the VM configuration.

---

## Should fix

5. **Policy changes update the GUI before the daemon confirms and are not rolled back on error** (`crates/podstack-gui/src/views/settings_agents.rs:21-48`, `crates/podstack-gui/src/app.rs:1493-1504, 1189`)
   - **What this is:** Choosing "Somente leitura" or "Confirmar mutações" sets `self.policy.mode` first and then sends `settings.set`.
   - **Problem:** If `settings.set` fails (e.g. `config.json` write fails: read-only config dir or disk full), `ActionError` only shows a toast; `policy.mode` stays at the new mode, and `Route::Settings` does not poll `AgentsLoad` (`app.rs:1189`), so the UI keeps showing the weaker/stricter policy while the daemon still enforces the old one. Switching to read-only also clears the approvals list locally even though the daemon still has them.
   - **Fix:** Do not mutate `policy.mode`/clear approvals until `SettingsLoad`/`AgentsLoad` confirms, or revert on `ActionError` and refresh `AgentsLoad`. Add a test with a failing `SettingsSet`.
   - **If we skip it:** The Agents screen can claim agents are restricted while the daemon is still in trusted mode.

6. **GUI recovery after daemon restart leaves status Unknown and lists stale** (`crates/podstack-gui/src/app.rs:1143-1191, 1220-1228, 1590-1615`)
   - **What this is:** After the daemon goes offline, the GUI returns to Home and polls only `ContainersList` and `MachinesList`.
   - **Problem:** When the daemon comes back, `BackendEvent::Containers` flips `DaemonStatus::Offline` to `Unknown` (`app.rs:1226-1228`) but nothing requests `SystemStatus`, so the header keeps "aguardando engine" (no daemon/engine version or policy), and Images/Volumes/Networks are not refreshed until a manual F5/retry. `poll_refresh` never sends `SystemStatus` on any route.
   - **Fix:** On the first successful poll after offline/unknown, request `SystemStatus` and all list resources (or include `SystemStatus` in the Home cycle and call `refresh_initial` when coming back online). Test Offline → Online via a stub backend.
   - **If we skip it:** After a daemon restart the UI stays in a half-initialized state and shows stale/empty data.

7. **`agent doctor`/`agent status` only understand user-scope installs** (`crates/podstack-agent/src/lib.rs:969-1000, 1151-1205`)
   - **What this is:** `agent install --project` writes `.claude/skills/podstack` and `.mcp.json` in the current project and a manifest entry with scope `project`.
   - **Problem:** `doctor_report` and `status_report` only look up `manifest_for(..., "user")` and only check `config_target(spec, false)` / `skill_target(spec, false)`. Because a project install still creates the shared token file, the client passes the `token_file.exists()` gate and is then checked against the **user** paths. Verified in a temp HOME/project: `podstack agent install claude-code --project` followed by `podstack agent doctor --json` returns `ok:false` with `config` and `skill` warnings for `~/.claude.json` and `~/.claude/skills/podstack`, even though `.mcp.json` and `.claude/skills/podstack` exist in the project; `agent status` reports `configDrift:true` and `skillPresent:false`.
   - **Fix:** Check every manifest entry and `config_contains_entry(spec, true, ...)` / project skill path for project-scope installs (and report drift per scope); only warn for a scope that is actually installed. Add tests for `install --project` + doctor/status.
   - **If we skip it:** Healthy project-scope installs fail `agent doctor` (exit 1) and look broken in status.

8. **`--raw` is accepted but never used** (`crates/podstack-cli/src/globals.rs:87, 414-417`, `crates/podstack-cli/src/output.rs:552, 655`)
   - **What this is:** The CLI parses `--raw` into `globals.raw`; docs promise an opt-in raw output path restricted to a TTY and audited (`docs/port/12-cli.md:61`, `docs/port/07-agentic-cli.md:391`).
   - **Problem:** Nothing reads `globals.raw` (grep across `crates/podstack-cli` shows only the declaration/assignment). `emit_success` always calls `redact_data`/`redact_str`. Concrete: `podstack container inspect web --raw` silently returns redacted values, and there is no TTY check or audit record. The flag looks accepted and is a no-op.
   - **Fix:** Either implement the documented TTY-only/audited raw path or reject `--raw` with a clear unsupported error and remove it from help/docs. Add a test for the chosen behavior.
   - **If we skip it:** Users and scripts believe they got raw output (or that a guard exists) when neither is true.

9. **`--max-output` returns more than the requested bytes when the limit is below the fixed envelope** (`crates/podstack-cli/src/output.rs:468-507, 563-569`)
   - **What this is:** `truncate_envelope` shrinks the preview until it fits `max_output`, but returns as soon as `budget == 0` even if the fixed envelope is still larger.
   - **Problem:** Verified with the built binary: `./target/debug/podstack capabilities --json --max-output 50` prints **230 bytes** (the fixed envelope with `data.truncated`, `meta`, etc.) while warning it truncated "para 50 bytes". Any small limit (`--max-output 10`, `50`, `100`) is exceeded, so a caller using this flag to fit a context/buffer budget is not protected.
   - **Fix:** Reject `--max-output` values below the minimum envelope size with `PODSTACK_INVALID_PARAMS`, or emit a minimal envelope whose actual serialized length fits. Add a test with a tiny `--max-output` asserting the byte length.
   - **If we skip it:** The containment guarantee is false for small limits; tests only cover human output and larger budgets.

10. **GUI container command splitting ignores quotes** (`crates/podstack-gui/src/backend/rpc.rs:227-232, 192-196`)
    - **What this is:** The New Container form turns the Command field into `command: [..]` with `shell_split`, which is `split_whitespace`.
    - **Problem:** The form accepts `sh -c "echo hello world"`, but `to_params` sends `["sh", "-c", "\"echo", "hello", "world\""]` (quotes remain attached and one argument is split into three). The engine already has a quote-aware `split_command` (`crates/podstack-podman/src/util.rs:361-383`) but it is bypassed because the GUI sends an array. Concrete: the container runs the wrong command.
    - **Fix:** Send the command as a string and let the engine use `split_command`, or reuse/share the quote-aware splitter in the GUI. Add a test with quoted arguments and escaped spaces.
    - **If we skip it:** Any container command with quoted arguments or spaces is broken from the GUI.

11. **MCP `--client` label never reaches `agent.hello`/audit** (`crates/podstack-mcp/src/server.rs:600-606`, `crates/podstack-mcp/src/exec.rs:36-44, 150-190`, `crates/podstack-cli/src/rpc.rs:56-64`)
    - **What this is:** `podstack mcp serve --client claude-code` stores the client label in `McpServer.client` and copies it into `ExecContext.client`.
    - **Problem:** `ExecContext.client` is never read in `exec.rs`: neither in-process nor subprocess mode sets `PODSTACK_MCP_CLIENT`. The CLI falls back to `"podstack-cli"` when sending `agent.hello` (`rpc.rs:60-64`), and the daemon stores that as `client.name` in every audit record. `--client` only affects `server/discover._meta`. Concrete: audit/Connections rows for a Claude Code session show `podstack-cli`, not `claude-code`.
    - **Fix:** Export `ctx.client` as `PODSTACK_MCP_CLIENT` in both execution modes (and add it to the subprocess allowlist), or pass an explicit `--client` argument to the CLI. Add a test asserting `agent.hello.params.client` matches `--client`.
    - **If we skip it:** Per-client audit/UI identity is wrong; users cannot distinguish MCP clients.

12. **MCP subprocess mode kills long operations at 60 s** (`crates/podstack-mcp/src/exec.rs:255-276`)
    - **What this is:** `--exec subprocess` (and `PODSTACK_MCP_EXEC=subprocess`) wraps the CLI child in `tokio::time::timeout` with a fixed default of 60 s (overridable only by `PODSTACK_MCP_SUBPROCESS_TIMEOUT`).
    - **Problem:** In-process mode uses `operation_timeout` (660 s for `images.pull`, up to 3720 s for builds, etc.), and the daemon handler allows those durations. A normal 100 MB image pull or build taking 90 s in subprocess mode is killed by the MCP wrapper and reported as `PODSTACK_INTERNAL`, while the daemon keeps working. Concrete: `podstack mcp serve --exec subprocess` + `podstack_images_pull` on a slow link.
    - **Fix:** Derive the subprocess timeout from the tool/argv using `podstack_protocol::operation_timeout` (or raise the default to match the longest operation), and keep the env override for tests. Add a test with a slow stub CLI and a short override.
    - **If we skip it:** The documented diagnostic/parity mode cannot run long operations it advertises.

13. **Log byte cap counts raw bytes, so JSON escaping can still exceed the 8 MiB frame** (`crates/podstack-podman/src/logs.rs:20, 95-101`, `crates/podstack-protocol/src/framing.rs:14`)
    - **What this is:** `LineSink` limits collected log content to 4 MiB by summing `content.len()` (raw line bytes) and `MAX_FRAME_BYTES` is 8 MiB.
    - **Problem:** JSON encoding expands strings: every `"` or `\` becomes 2 bytes and control characters become `\u00xx` (6 bytes). A container printing 4 MiB of quote characters or control bytes produces a JSON response of 8–24 MiB. `write_response_bounded` then rejects it with `PODSTACK_RESPONSE_TOO_LARGE` instead of returning a truncated log list; the user sees a failed `container logs` on binary/diagnostic output.
    - **Fix:** Account for the JSON-escaped size (serialize each line or compute worst-case escape cost) against the byte budget, or lower the collection budget to leave worst-case margin; keep `truncated/dropped` semantics. Add a test with quote/control-heavy lines through the frame writer.
    - **If we skip it:** Certain containers make logs fail entirely with a response-size error instead of returning bounded output.

14. **CLI tests that modify process env race with unlocked tests** (`crates/podstack-cli/tests/cli.rs:15, 630-720, 2369-2409, 2510-2522, 2588-2591`)
    - **What this is:** `ENV_LOCK` serializes tests that mutate `PODSTACK_CAPABILITY`, `PODSTACK_AGENT_TOKEN_FILE`, `PODSTACK_AGENT_SOCKET`, etc., but only those tests acquire it.
    - **Problem:** With `cargo test --test-threads=2` (Makefile `test` target), an env-mutating test and an unlocked test run concurrently in the same process. Concrete: `retries_only_for_reads_and_idempotency_key_allows_mutation_retry` (`cli.rs:2369-2409`) asserts `server.calls().len() == 1`; while `destructive_confirmation_bypass_requires_agent_socket_and_token` (`cli.rs:630-720`) or `agent_handshake_is_sent_on_authenticated_connection` (`cli.rs:2510-2591`) has `PODSTACK_AGENT_TOKEN_FILE` set, `RpcSession` adds an `agent.hello` call, changing the call count and making the test fail. `agent_handshake_is_sent...` also ends by `remove_var` without restoring any prior value.
    - **Fix:** Either make every test acquire the same lock (including tests that read env) or run env-dependent tests in child processes; always save and restore env vars. Re-run the suite in parallel.
    - **If we skip it:** CI/dev test runs fail randomly depending on scheduling.

15. **Dead code and no-op flags hidden by crate-wide `allow(dead_code)`** (`crates/podstack-gui/src/lib.rs:6`, `crates/podstack-gui/src/views/settings.rs:377-382`, `crates/podstack-gui/src/patterns/connections_table.rs:87, 184-187`, `crates/podstack-gui/src/app.rs:1659-1672`, `crates/podstack/src/main.rs:95, 129`, `crates/podstack-cli/src/cmd_compose_build_machine.rs:688-693`)
    - **What this is:** Several small pieces of code cannot affect behavior: the GUI crate has `#![allow(dead_code)]`; `render_appearance_extras` computes a `focus` handle and discards it; `connection_row` clones `conn.id` only to `let _ = &id`; `sync_from_settings` has branches for `appearance.density`/`appearance.reducedMotion` keys that are not in the settings schema; `podstack agent --update` is parsed and then discarded with `let _ = update`, and `machine stats --interval` validates then drops the interval.
    - **Problem:** Readers believe these controls/settings work and dead code keeps hiding regressions; the `--update` and `--interval` flags are accepted silently as no-ops.
    - **Fix:** Remove the unused expressions/branches and either wire `--update`/`--interval` to real behavior or reject them as unknown flags; keep `allow(dead_code)` off at crate level so new dead code is reported. No behavior change for the working paths.
    - **If we skip it:** About 30 lines of misleading dead code and two silent no-op flags remain. Lean: about -30 lines, -0 dependencies.

---

Left out (smaller, not numbered): `machines.list` clamps negative `limit`/`offset` to 0 instead of returning `PODSTACK_INVALID_PARAMS` as the `Page` contract says (`crates/podstack-machines/src/lib.rs:536-541`, `docs/engineering/api-rpc.md:81`); `launch_terminal` discards the spawned child without reaping, so repeated terminal opens can leave zombies (`crates/podstack-gui/src/backend/rpc.rs:1818`); `containers.stats`/`system.stats` CLI accept `--interval` while the engine returns one sample (`crates/podstack-cli/src/dispatch.rs:464-485`, `cmd_system.rs:108-127`).

**Verdict:** Not healthy yet. Fix 1–4 first (global approval polling, lossy audit query/export, `containers.create start:false`, ignored SSH checkbox), then the Should-fix items.

**Lean:** about -30 lines, -0 dependencies possible.

**Not checked:** I did not run `cargo build`/`cargo test`/`clippy` or a live daemon/GUI session, and did not exercise real Podman, QEMU/KVM, systemd, or Wayland/X11. I did run the existing `target/debug/podstack` binary for two checks (`capabilities --json --max-output 50` produced 230 bytes; a temp-HOME project install followed by `agent doctor --json` returned `ok:false` with user-scope config/skill warnings). I did not read every line of `app.rs` (5,421 lines), `view_models.rs` (3,312 lines), or all test bodies; I focused on risky/shared paths and the newly changed code.

---

## Resolution — Must fix (1–4)

1. **FIXED — GUI polls approvals on every route.** `AppModel::poll_refresh` now sends `base_poll_commands(&route)`, which always includes `AgentsLoad` exactly once (including `Route::Agents`, `Home`, `Containers`, `Settings`), and `request` deduplicates via `reserve_inflight`. On reconnect/start (`BackendEvent::System` after offline, `Offline → Unknown` on container poll, `refresh_initial`) approvals are requested immediately; `reconcile_approval_dialog` opens the destructive modal regardless of route while keeping cards for non-destructive/typing states, and `apply_approval_decision` removes decided requests and closes the matching dialog. Pure/state tests cover Home/Containers poll presence, single-flight dedupe, modal open and decision removal. No daemon/contract change.
2. **FIXED — `audit.query`/`audit.export` read the full JSONL.** The bounded `MAX_AUDIT_CACHE_ENTRIES` cache is kept only for `agent.connections.list` aggregation. New `AgentRuntime::stream_audit_entries` streams the whole file line by line; `audit.query` filters/counts while collecting only the requested page (limit still clamped 1..1000), and `audit.export` validates the path/format as before then streams JSON/CSV to a `0600` temp file via `write_export_0600_with` without building the whole payload in memory. `audit.verify` still verifies the full hash chain unchanged. Integration test with `MAX_AUDIT_CACHE_ENTRIES + 1` lines asserts query total/page, export count/first record, and that connections aggregation stays bounded to the cap.
3. **FIXED — MCP/CLI `start:false` creates a stopped container.** Added `--no-start` to `container create` (CLI catalog + dispatch maps it to `start:false`; `--start`/default remains `true`) and MCP `build_argv` emits `--no-start` when `start` is explicitly `false` (absent keeps the daemon default `true`). The engine already honored `start:false` (`param_bool(...).unwrap_or(true)`). Tests cover tool→argv for `start:false`/default, CLI→`containers.create.start=false`, and engine no `POST /start` + `started:false`. Docs updated (`api-rpc.md`, `07-agentic-cli.md`, `08-agentic-mcp-skill.md`).
4. **FIXED (removed misleading control) — GUI "Acesso SSH" checkbox.** The daemon contract `machines.create` has no SSH toggle; legacy C++ dialog also had no such checkbox, and machines always need local SSH for `machines.ssh`/exec/files/stats. Removed the checkbox, `MachineForm.ssh`, `MachineCreateSpec.ssh` and the stray `"ssh"` param so the GUI only sends contract fields (`forwardSshAgent`, `isolated`, etc.); existing defaults/behavior unchanged. Tests assert `to_params` no longer sends unknown `ssh` but still sends `forwardSshAgent`. Implementing a real no-SSH machine mode in the daemon was rejected as WONTFIX for this slice (would require new metadata, skipping key/port/SSH config in create/clone/import/export plus rejecting SSH-dependent RPCs and UI actions, beyond the minimal fix and contract).


---

## Resolution — Should (3b-1: 5, 6, 10, 14, 15)

5. **FIXED — política só muda após ACK do daemon.** `request_policy_change` deixou de mutar `policy.mode`/limpar aprovações de forma otimista: apenas envia `settings.set` (ou abre a confirmação `LIBERAR TUDO`), e o estado exibido vem de `SettingsLoad`/`AgentsLoad` (`BackendEvent::System`/`Agent`) via `apply_policy_ack`; em `ActionError` a política real permanece e nada é negado. A negação/limpeza de pendências ao virar `read-only` só ocorre no `Completed` de `settings.set` confirmado (`ack_denies_pending_approvals`). Teste puro cobre erro sem ACK (rollback/inalterado), ACK ok e efeito read-only.
6. **FIXED — recuperação offline termina Online com dados revalidados.** `Home` passou a consultar `SystemStatus`; `enter_offline_safe_state` descarta listas/aprovações/conexões stale e erro offline; ao receber `Containers` ainda em `Offline`, a UI mantém o status offline (não chuta `Unknown`) e dispara `recovery_commands(true)` (`SystemStatus` + todas as listas + `settings.get` + agentes + auditoria), e `BackendEvent::System` com `was_offline` limpa erro/contadores, define `Online` com versão/política reais e revalida os demais recursos. Teste puro cobre comandos de recuperação (com/sem `SystemStatus`), transição `Offline → Online` e `Home` com `SystemStatus`.
10. **FIXED — split de comando respeita aspas/escapes.** `shell_split` da GUI virou parser shell-like puro (sem shell/subprocesso): aspas simples (literal), duplas (com escapes), `\` fora de aspas, argumento vazio (`""`), e erros `UnclosedQuote`/`DanglingEscape`. `validate_container_form` rejeita aspas/escape sem fechamento com `FieldError::CommandInvalid` (campo 5, texto i18n); `to_params` envia o argv correto. Testes cobrem aspas simples/duplas, espaços escapados, vazio, aspas aninhadas/concatenadas e erros, além do formulário→params.
14. **FIXED — testes CLI de env serializados contra leitores.** `ENV_LOCK` virou `tokio::sync::RwLock`: testes que mutam env usam `write().await` exclusivo; `run_sock`/`run_local` e os dois testes síncronos usam `read()`/`blocking_read()` (leitura paralela preservada). Testes de env usam `run_*_unlocked` (sem deadlock) e `EnvGuard` RAII salva/restaura as variáveis mesmo em panic (inclusive `PODSTACK_CONTEXT_FILE`, token/MCP client e capability/XDG). `cargo test -p podstack-cli` repetido em paralelo passa estável.
15. **FIXED — dead code e no-op flags removidos/wired.** Removido `#![allow(dead_code)]` da lib GUI e todo dead code restante apontado pelo compilador: `focus` descartado em `render_appearance_extras`, clone/`let _ = &id` em `connection_row`, branches `appearance.density`/`appearance.reducedMotion` em `sync_from_settings`, `inspector_width_for` wrapper e `t_state` não usados em `views/containers.rs`. `podstack agent --update` agora é real: `podstack_agent::update` regrava skill/config/manifest sem rotacionar token, exige instalação existente (ou `--print`), e é rejeitado fora de `install` ou junto com `--rotate`; teste cobre erro sem instalação, regravação e token preservado. `machine stats --interval` deixou de ser aceito como no-op: flag removida do parser/catálogo/docs e rejeitada como desconhecida (teste CLI), mantendo `--once` como one-shot. Sem mudança de contrato RPC.
