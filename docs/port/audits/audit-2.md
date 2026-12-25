# Ponytail audit 2 — Rust + GPUI port

**Scope:** `crates/**`, `Makefile`, and workspace config on branch `feat/rust-gpui-port` (HEAD `e57bcb1`). I focused on the areas Audit 1 did not read (GUI views/backend, MCP catalog/exec, agent installer, CLI parser/dispatch, daemon admin/settings, Podman/Machines handlers) and on the fixes from commits `6ef7c47..33168e1`. The legacy C++/Qt app was not audited.

**What this repo does:** PodStack is a Linux desktop app that manages Podman containers/images/volumes/networks, Compose projects, QEMU/KVM virtual machines, and a local agent layer (CLI, MCP stdio server, policy, approvals, audit log). This audit covers the Rust + GPUI port of that stack.

**Assumed load:** one Linux user running the GUI, the daemon (`podstackd`), CLI commands, and one or more agent/MCP sessions on the same UID. A user may have a handful of containers/VMs, existing Compose projects, backups, and a populated `~/.ssh/config`. No server-scale assumptions.

---

## Must fix

1. **MCP destructive tools always fail the CLI's local confirmation** (`crates/podstack-cli/src/app.rs:202-212`, `crates/podstack-mcp/src/exec.rs:146-156,184-204`, `crates/podstack-mcp/src/catalog.rs:1188-1197`)
   - **What this is:** MCP turns a tool call into `podstack ... --json`, sets `PODSTACK_NO_INPUT=1`, and runs the CLI in-process. The CLI asks for local confirmation before each destructive command unless `--yes` is passed.
   - **Problem:** MCP never adds `--yes`. `confirm_destructive` returns `PODSTACK_CONFIRMATION_REQUIRED` whenever `no_input` is true. Running the existing binary with `PODSTACK_CAPABILITY=containers.remove PODSTACK_NO_INPUT=1 ./target/debug/podstack --json container rm web` returned that error before touching the daemon. The same applies to `containers.remove`, `images.remove`, `images.prune`, `volumes.remove`, `volumes.prune`, `networks.remove`, `pods.remove`, `machines.delete`, `machines.snapshots.restore/remove`, `compose.down`, and `machines.import --force`. Agents never reach the daemon approval modal or audit record for these tools.
   - **Fix:** Skip the local confirmation when `PODSTACK_CAPABILITY` is set (the daemon policy still requires approval and writes audit), or append `--yes` to the MCP argv for these tools. Add an end-to-end test that runs each destructive tool's generated argv through `podstack_cli::run_async` with a stub daemon and checks it reaches the RPC method.
   - **If we skip it:** Agents cannot remove containers/images/volumes/networks/VMs or restore/remove snapshots at all, and the approval UI never opens.

2. **MCP argv mapping emits flags and forms the CLI parser rejects or silently drops** (`crates/podstack-mcp/src/catalog.rs:1210-1231,1827-1921,1984-2016`, `crates/podstack-cli/src/cmd_compose_build_machine.rs:128-135,531-535,1089-1096`, `crates/podstack-cli/src/dispatch.rs:473-555`)
   - **What this is:** The MCP catalog builds canonical CLI argv for each tool. The CLI parser accepts only the flags listed for that subcommand.
   - **Problem:** Several mappings disagree with the parser. I checked these with the existing `target/debug/podstack` binary:
     - `machines.logs` with `tail` emits `machine console <id> --tail N`; `machine console` only accepts `--tail-bytes` (`flag desconhecida: --tail`).
     - `machines.ports.set` with `label`/`lan` emits `--label` and `--lan`; `machine port set` accepts only `--port` (`flag desconhecida: --label` / `--lan`).
     - `containers.files`/`machines.files` with `maxBytes` emits `--max-bytes`; neither `container files` nor `machine files` accepts it (`flag desconhecida: --max-bytes`).
     - `compose.up` with `services` emits `--service`; `compose up` does not accept it (`flag desconhecida: --service`). `compose.up` with `file` passes the file path as `projectPath`, but the engine requires `is_dir()`. `compose.down`/`compose.lifecycle` pass `project` from `compose.list` (`name`) as `projectPath`, which is a directory path, so a project name fails in the engine.
     - `machines.exec` with `stdin` emits `--stdin <text>`, but the CLI treats `--stdin` as a boolean flag and reads stdin from the process. A dry-run shows `params.stdin` is `""` even with `--stdin hello`; the command runs with empty stdin.
   - **Fix:** Make each argv match a tested CLI form (for example map `machines.logs` to `machine logs` which accepts `--tail`, or emit `--tail-bytes`; encode port `label`/`lan` in the syntax the parser supports or add flags; remove or implement `maxBytes`; add `--service` to compose up or remove it from the schema; resolve compose project names to `workingDir`; pass exec stdin through a temp file or a value-taking flag). Add a test that executes every `tools/list` argv through the CLI parser with a stub daemon, not only string equality.
   - **If we skip it:** Agents get "flag desconhecida" for common tool options, and `machines.exec` silently runs commands without the requested stdin.

3. **Long RPC calls time out at 20–30 s in CLI/GUI, and agent timeouts cancel work midway** (`crates/podstack-protocol/src/client.rs:15,123-132`, `crates/podstack-cli/src/rpc.rs:44-51`, `crates/podstack-gui/src/backend/rpc.rs:717-720`, `crates/podstack-daemon/src/server.rs:730-755`, `crates/podstack-gui/src/app.rs:1456-1501,2287-2305`, `crates/podstack-podman/src/builds.rs:242-310,480-560`)
   - **What this is:** `images.pull/push`, `builds.start`, `compose.up`, and container/volume exports/imports run synchronously inside their RPC handler, with limits of 600–3600 s. The clients use much shorter timeouts.
   - **Problem:** CLI uses the RPC client default of 30 s unless `--timeout` is passed; GUI hard-codes 20 s per call. A 600 MB image pull that takes 40 s returns `PODSTACK_TIMEOUT`/GUI error while the daemon keeps pulling; the user retries and starts a second pull. In the GUI the "Puxar imagem" dialog sets `busy=true` and `ActionError` never clears it or sets the dialog error, so any failed or timed-out pull leaves the modal stuck. On `agent.sock`, `tokio::time::timeout(call_timeout, dispatch_with_operations(...))` cancels the handler future; `compose.up`'s child has `kill_on_drop(true)`, so compose is killed halfway, and `builds.start` leaves its `BuildStore` record `running` and its `active_builds` entry behind with nothing left to finish it.
   - **Fix:** Use per-method client timeouts (matching each RPC's own `timeoutSeconds`) or return a durable job/operation for builds/pulls/push/compose; do not apply the short agent `callTimeoutSeconds` to long synchronous operations (or make them durable operations that survive cancellation); on GUI `ActionError` for `image.pull` clear `PullImage.busy` and show the error in the dialog. Add tests with shortened timers.
   - **If we skip it:** Common pull/build/compose operations report failure while still running or partly applied, and build records stay stuck in `running`.

4. **GUI view models do not parse the payloads the daemon actually sends** (`crates/podstack-gui/src/backend/view_models.rs:836-856,919-945,1100-1119,1261-1353,1499-1500,1673-1687`, `crates/podstack-gui/src/backend/rpc.rs:959-1001`, `crates/podstack-machines/src/model.rs:88-125`, `crates/podstack-podman/src/containers.rs:203-206`, `crates/podstack-podman/src/networks.rs:69-82`, `crates/podstack-podman/src/volumes.rs:85-100`)
   - **What this is:** GUI parsers convert daemon JSON into view models. Their tests use hand-written shapes that differ from the real engine/daemon output.
   - **Problem:** Concrete mismatches I can trace:
     - `containers.inspect` returns `{id, json}`. `parse_container_inspect` looks for `inspect`, `container`, or `data`. The real payload does not match, so the inspector's env, mounts, state, command, and pretty JSON are blank/wrong.
     - `machines.get` returns `sshUser` (camelCase), but `parse_machine` reads `user`/`User`/`username` and falls back to `"dev"`. A VM created with `user: alice` shows user `dev`, and the GUI SSH command is wrong.
     - `networks.list` returns `containers` as a number. `parse_network` runs `strings_of` on it, which ignores numbers, so every network appears unused and the "Em uso" filter/count is wrong. `volumes.list` returns `links` (a number or null), but `parse_volume` never reads it, so every volume appears unused.
     - `containers.stats.subscribe` returns raw `/containers/stats` samples (the engine mock has `samples[0]["Stats"][0]["CPU"]`/`MemUsage`). `parse_stats_result` picks the sample object and `parse_stats` reads top-level `cpuPercent`/`memUsedBytes` etc.; it never descends into `Stats` and lacks `MemUsage`, `NetInput`, `BlockInput`, so used memory/network/disk show 0.
     - `machines.snapshots.list` serializes the date as `date`; `parse_snapshots` looks for `created`, `createdAt`, `ts`, or `time`, so the snapshot date is blank.
   - **Fix:** Normalize the daemon outputs or teach the parsers the real keys (including `json`, `sshUser`, numeric `containers`, `links`, `Stats`/raw field names, and `date`). Add tests using actual daemon/engine fixture responses instead of invented shapes.
   - **If we skip it:** Several main screens show empty or wrong data, users see wrong SSH commands, and used/unused filters lie.

5. **GUI machine Logs tab is always empty** (`crates/podstack-gui/src/backend/rpc.rs:897-910`, `crates/podstack-gui/src/backend/view_models.rs:1378-1390`, `crates/podstack-machines/src/lib.rs:615-620`, `crates/podstack-machines/src/manager.rs:2444-2452`)
   - **What this is:** The machine detail Logs tab asks for console output and parses it into lines.
   - **Problem:** The GUI calls `machines.console.read` with `{"id": id, "tail": 500}`. The daemon reads `tailBytes`, not `tail`, so it returns the default 64 KiB. `machines.console.read` returns `{id, data}` where `data` is one string, but `parse_logs` only accepts a string result or `logs`/`lines`/`entries`/`items`/`delta`/`output`; it never reads `data`. The line list is therefore always empty.
   - **Fix:** Send `tailBytes` (or call `machines.logs` with `tail`), and make `parse_logs` read the `data` string (or wrap it into `lines`). Add a test with the exact `{id, data}` response.
   - **If we skip it:** The VM Logs tab never shows any output.

6. **GUI container volume field accepts values the engine always rejects** (`crates/podstack-gui/src/views/dialogs.rs:126-136`, `crates/podstack-gui/src/validation.rs:154-166`, `crates/podstack-gui/src/backend/rpc.rs:148-166`, `crates/podstack-podman/src/containers.rs:357-392`)
   - **What this is:** The New container dialog has a Volumes field with placeholder `data:/data` and validation `origem:destino[:ro]`.
   - **Problem:** `validate_volume_spec` accepts `data:/data` and `~/src:/src:ro` (it even has a test for the latter). `volume_specs_to_mounts` sends the source unchanged. The engine rejects any source that is not an absolute existing host path (`!source.starts_with('/') || !Path::exists`). So the form accepts the dialog's own example/named-volume and `~` forms, then container create fails with `PODSTACK_INVALID_PARAMS`. The engine has no named-volume mount support.
   - **Fix:** Expand `~` and validate an absolute existing source directory in the GUI before submit, updating the placeholder/help to `/host/path:/container/path`; or implement named volumes in the engine. Add a test from form value to engine params.
   - **If we skip it:** The default Volumes example fails, and users cannot create a container with the documented volume syntax.

7. **ARM64 cloud images are downloaded with no checksum or size pin** (`crates/podstack-machines/src/distro.rs:39-89,159-180,419-470,554-575`)
   - **What this is:** `machines.create` downloads a distro cloud image and caches it after checking its pinned size/checksum.
   - **Problem:** The ubuntu arm64, debian arm64, and fedora arm64 templates have `checksum: ""` and `size: 0`. `ensure` only checks `size` when `image.size > 0` and only hashes when `!image.checksum.is_empty()`. So any bytes from curl (or any file already in cache matching the sidecar) are accepted as a bootable OS image. The docs claim SHA-256/SHA-512 verification.
   - **Fix:** Pin the real checksum and size for every arm64 template, refuse templates with an empty checksum, and always verify the checksum before publish/cache reuse. Add a test that an empty checksum is rejected.
   - **If we skip it:** On arm64 the OS image supply chain is not verified; a wrong or tampered image boots.

8. **Failed VM restart or resize leaves the VM stopped or stuck in `starting`** (`crates/podstack-machines/src/manager.rs:355-370,960-1015,1341-1360,1658-1667,1714-1724,1752-1762,1813-1818,2067-2072`)
   - **What this is:** `set_ports`, `update`, export/clone, and snapshot operations stop a running VM and restart it.
   - **Problem:** Several paths persist `state:"starting"`, call `start_vm`, and on failure only set an error message; they never persist `state:"error"`. The stored state stays `starting`. `reconcile` explicitly skips `starting`, so the GUI shows "Iniciando…" forever until the user manually starts/stops/deletes it. The resume closures in export/clone/snapshot error paths ignore `start_vm` failure the same way. Separately, `update` calls `qemu::resize_disk(...)?` after stopping the VM; a resize failure returns early and leaves a previously running VM stopped.
   - **Fix:** Centralize restart handling: on `start_vm` failure persist `state:"error"` and the error message, and return the error with remediation. Wrap `resize_disk` with the same restart-on-error behavior. Add fake-QEMU tests where start fails in `set_ports`/`update`/`export`.
   - **If we skip it:** A failed restart leaves the VM in a wrong persisted state or unexpectedly stopped.

---

## Should fix

9. **Stale image-cache lock blocks downloads after a crash** (`crates/podstack-machines/src/distro.rs:372-405,419-430`)
   - **What this is:** `distro::ensure` uses an exclusive `<cache>.lock` file to serialize downloads.
   - **Problem:** The lock stores only a PID in the file and never checks whether that process is alive or its age. If the daemon dies during the first download, the `.lock` file remains. Every later `machines.create` waits 30 s and then fails with "Outro download da mesma imagem está em andamento" until the user deletes the file manually.
   - **Fix:** Write the PID and check `kill(pid, 0)` (or an age timeout) before deciding the lock is busy; remove stale locks. Add a test with a pre-existing stale lock.
   - **If we skip it:** One crash during a first VM create permanently breaks image download for that distro.

10. **Operation store never prunes and keeps stale `running` records after a restart** (`crates/podstack-core/src/operations.rs:80-195`, `crates/podstack-daemon/src/server.rs:805-850`, `crates/podstack-daemon/src/agent.rs:765-790`)
    - **What this is:** Machine jobs register durable operations in `operations.json`, and a monitor updates them every 50 ms.
    - **Problem:** `ttl_seconds` is set to 3600 but never used, and there is no cleanup of terminal operations. Every update rewrites the whole JSON vector. The monitor is an in-memory task: if the daemon restarts while an operation is `running`, the reloaded store keeps it `running` forever because the job id/thread no longer exists and nothing marks it failed. `operations.list` grows without bound.
    - **Fix:** At startup, mark non-terminal persisted operations as failed/cancelled (or resume only if a real job exists); prune terminal operations after their TTL at startup and periodically; cap the list. Add a restart test.
    - **If we skip it:** `operations.get/list` reports stale running work forever, and `operations.json` grows and is rewritten often.

11. **Synchronous machine handlers block the daemon's Tokio worker threads** (`crates/podstack-machines/src/lib.rs:569-627,911-923`, `crates/podstack-machines/src/ssh.rs:389-445,656-765,767-860`, `crates/podstack-machines/src/qemu.rs:959-1045`)
    - **What this is:** `MachinesService::handle` returns an async future that immediately runs `self.dispatch` synchronously.
    - **Problem:** `machines.exec` runs `ssh` with a polling loop up to 120 s; `machines.files.download/upload` run `scp` up to 600 s; `machines.stop` can wait 60 s for powerdown; snapshot operations run `qemu-img` up to 60 s. These block Tokio worker threads. The host has 4 cores, so 4 parallel agent/CLI/GUI machine calls can occupy all workers; then the control socket cannot answer a status request or process an approval modal until one call finishes.
    - **Fix:** Run the synchronous machine dispatch in `tokio::task::spawn_blocking` (or a dedicated blocking pool/thread), keeping async handlers non-blocking. Add a test with two slow fake SSH calls while `system.status` still responds.
    - **If we skip it:** Parallel agent use can make the daemon appear hung, including blocking the approval path.

12. **Log, pull, and build results can exceed the 8 MiB NDJSON frame and drop the connection** (`crates/podstack-protocol/src/framing.rs:13-15,91-107`, `crates/podstack-daemon/src/server.rs:350-356`, `crates/podstack-podman/src/logs.rs:13-14,261-310`, `crates/podstack-podman/src/builds.rs:263-300`, `crates/podstack-podman/src/images.rs:279-304`)
    - **What this is:** Every RPC response is one NDJSON frame with an 8 MiB cap. `containers.logs.subscribe` can return up to 1000 lines of up to 64 KiB each (64 MiB); pull/build gather up to 1000/5000 lines similarly.
    - **Problem:** A container with verbose 50 KiB log lines makes a normal `container logs` response larger than 8 MiB. `write_frame` returns `PODSTACK_INVALID_REQUEST`; `handle_connection` propagates the error and closes the connection without sending an error frame. The CLI reports `PODSTACK_DAEMON_UNAVAILABLE` (exit 7) and the GUI marks the daemon offline and enters its safe state.
    - **Fix:** Cap total response bytes before returning (truncate lines to a total byte budget, as the agent output cap does), and if serialization still exceeds the frame limit send a compact error frame instead of closing. Add a test with large log lines.
    - **If we skip it:** Noisy containers break logs and make the GUI think the daemon died.

13. **Idempotency cache ignores the request arguments** (`crates/podstack-daemon/src/server.rs:783-801`, `crates/podstack-daemon/src/agent.rs:403-430`)
    - **What this is:** `dispatch_with_operations` caches a successful result under `method:idempotencyKey` for 10 minutes.
    - **Problem:** The key does not include the params or the client. Reusing the same key for a different target returns the old success without doing the request: `podstack container rm --idempotency-key cleanup web`, then `podstack container rm --idempotency-key cleanup db` reports success for `db` but never removes it. Two clients can also share a key and receive each other's cached results.
    - **Fix:** Include a hash of the canonical params (and the client id on agent.sock) in the cache key, or store the request fingerprint and reject a mismatched reuse with a conflict error. Add a test with two different targets and the same key.
    - **If we skip it:** A retry script can silently skip destructive or mutating actions.

14. **CLI catalog advertises filters and follow modes the daemon ignores** (`crates/podstack-cli/src/cmd_system.rs:553-576`, `crates/podstack-daemon/src/admin.rs:434-445`, `crates/podstack-cli/src/cmd_system.rs:75-105`, `crates/podstack-daemon/src/builtin.rs:478-580`, `crates/podstack-cli/src/app.rs:228-250`, `crates/podstack-podman/src/images.rs:17-22`, `crates/podstack-podman/src/volumes.rs:104-112`, `crates/podstack-podman/src/networks.rs:15-22`, `crates/podstack-machines/src/lib.rs:442-450`)
    - **What this is:** The CLI and its catalog expose `audit export --since/--actor/--result`, `system logs --follow`, `machine console --follow`, and global `--filter/--limit/--sort/--cursor` for lists.
    - **Problem:** `audit.export` reads all entries and ignores `since`/`actor`/`result`. `system.logs` reads the log files once and ignores `follow`/`followSeconds`; `machines.console` is one-shot too. `--sort` is never read by any list handler; `--filter`/`--limit` only work for `containers.list`; machines/images/volumes/networks list ignore them (`machines.list` uses no params, images only `all`). So `podstack audit export --actor foo` exports the full log and `podstack machine ls --filter dev` lists everything.
    - **Fix:** Either implement the promised filters/follow behavior or remove the flags and catalog descriptions. Add contract tests that a filter/follow changes the result.
    - **If we skip it:** Users and scripts believe they got a filtered export or a follow window that never happened.

15. **Resending an unchanged port list restarts a running VM** (`crates/podstack-machines/src/manager.rs:239-246,1189-1358`, `crates/podstack-machines/src/lib.rs:248-295`, `crates/podstack-mcp/src/catalog.rs:143-165,1887-1920`, `crates/podstack-gui/src/backend/rpc.rs:179-191`)
    - **What this is:** `machines.ports.set` replaces the complete port list and restarts the VM if the list changed.
    - **Problem:** `same_port` compares the `id` field. The MCP schema and CLI `machine port set` never send ids, and the GUI payload omits them, so every input gets a new UUID. Resending the same ports always marks the list changed; if the VM is running it stops and starts for no reason. The skill tells agents to resend the full list, so an identical re-apply reboots the VM.
    - **Fix:** Match incoming ports against existing ports by host port/guest port/protocol/label/LAN and preserve their ids (or ignore id in the no-op comparison), and optionally accept ids in the schemas. Add a fake-QEMU test that resending the same list keeps the same PID.
    - **If we skip it:** Idempotent retries and unchanged saves cause unnecessary VM downtime.

16. **Audit log is fully re-read and re-parsed on every Connections/Audit poll** (`crates/podstack-daemon/src/agent.rs:162-170,870-877`, `crates/podstack-daemon/src/admin.rs:324-325,434-440`, `crates/podstack-gui/src/app.rs:1159-1200`)
    - **What this is:** `agent.connections.list` derives call counts from the audit file; `audit.query` and `audit.export` also read the file.
    - **Problem:** `read_audit_entries` reads and JSON-parses the whole `audit.jsonl` on every call. The GUI's 5 s poll on the Agents route calls `AgentsLoad`/`connections.list` even when the tab is idle. With a 30-day audit log (agent calls can generate tens of MB), the daemon parses that file every 5 s synchronously inside the async handler, consuming CPU and blocking a worker.
    - **Fix:** Cache the parsed entries keyed by file size/mtime, or keep per-client counters in memory and read only newly appended bytes; do the same for `audit.query`. Add a test/perf check with a large log.
    - **If we skip it:** Leaving the Agents page open can cause constant CPU/disk work as the audit log grows.

17. **MCP can route agent tools to the human control socket when `PODSTACK_SOCKET` is set** (`crates/podstack-mcp/src/server.rs:409-413`, `crates/podstack-mcp/src/exec.rs:84-100`)
    - **What this is:** `McpServer` reads `PODSTACK_SOCKET`/`PODSTACK_AGENT_SOCKET` at startup; `resolve_socket` prefers an inherited `PODSTACK_SOCKET`.
    - **Problem:** If the environment has `PODSTACK_SOCKET` pointing to the control socket (common for dev shell/Makefile use), MCP runs every tool against `control.sock` even when a token file is configured. `control.sock` has no agent policy, approvals, or audit, so agent tools run with full user rights and no audit record.
    - **Fix:** When a token file is configured, always select the per-user `agent_socket` (or reject any explicit socket that is not the agent socket). Add a test with `PODSTACK_SOCKET=control.sock` plus a token file.
    - **If we skip it:** A common environment override silently bypasses the whole agent safety model.

18. **Volume import has no total uncompressed size or entry limit** (`crates/podstack-podman/src/archive.rs:482-620`)
    - **What this is:** `volumes.import` extracts a `.tar.zst` into the volume mountpoint.
    - **Problem:** The extractor validates paths/symlinks and writes each file with `io::copy` into a temp file, but bounds neither the total expanded bytes nor the number of entries. A small compressed archive with huge entries can fill the host disk, and `import_tar_zstd_into` only stops when write fails. `machines.import` has `MAX_TOTAL_BYTES`; volume import has no equivalent.
    - **Fix:** Enforce a total expanded byte cap and entry cap (for example 2 GiB/100k entries) while reading, delete temp files on abort, and return a clear validation error. Add a test with a small archive declaring a large entry.
    - **If we skip it:** A malformed backup can exhaust the disk during import.

---

## Nice to have

19. **`podstack agent doctor` exits 0 even when its report is not ok** (`crates/podstack/src/main.rs:150-161`, `crates/podstack-agent/src/lib.rs:1233-1263`)
    - **What this is:** `doctor_report` reports `ok:false` for failed/warning checks (broken token mode, missing config, drift), and the CLI prints warnings.
    - **Problem:** `podstack_agent::doctor()` always returns `Ok(())`, and `run_agent` returns 0 for any `Ok`. `podstack agent doctor --json` prints `ok:false` but exits 0, unlike `system doctor` (which sets exit 1 when not ok). Automation that checks exit status misses broken installations.
    - **Fix:** Make `doctor()`/`run_agent` return exit code 1 when `report["ok"]` is false (keep printing the checks). Add a CLI test with a broken config.
    - **If we skip it:** Scripts cannot rely on the doctor exit code.

20. **Dead helpers and dead appearance-setting branches** (`crates/podstack-gui/src/backend/view_models.rs:1240-1247`, `crates/podstack-gui/src/views/machine_detail.rs:1062-1067`, `crates/podstack-gui/src/app.rs:963-968,982-988`)
    - **What this is:** `StatsVm::disk_percent` always returns 0 and has no callers; `machine_detail::_empty_hint` has no callers; `set_density`/`set_reduced_motion` have remote `settings.set` branches gated on `appearance.density`/`appearance.reducedMotion`, keys that are not in the settings schema, so those branches never run (local `GuiPrefs` already persists the values).
    - **Problem:** Misleading dead code: readers may assume disk usage is implemented or that those settings sync to the daemon.
    - **Fix:** Delete those functions/branches. Keep the local `GuiPrefs` paths. No behavior change.
    - **If we skip it:** About 27 lines of dead/misleading code stay around. Lean: -27 lines, -0 dependencies.

---

Left out to keep the list at 20: `machines.create` has no size limit for `userData` (a huge inline string allocates a full ISO in memory); `system.report` files accumulate in `state/reports` with no cleanup; `agent uninstall` removes the skill directory even when no install/manifest entry exists.

**Verdict:** Not healthy yet. Fix findings 1–8 first (MCP confirmation and argv mismatches, long-operation timeouts, GUI payload/log/volume parsing, arm64 image verification, failed-restart state).

**Lean:** -27 lines, -0 dependencies possible.

**Not checked:** I did not run `cargo build` or the Rust test suites (static audit plus dry-run checks with the existing `target/debug/podstack` binary). I did not read every GUI view/component/theme file line by line, the full CLI catalog data table, or all test bodies; I focused on risky paths and the new/changed code. Real Podman, QEMU/KVM, CRIU, systemd scopes, and GUI runtime/Wayland/X11 behavior were not exercised.

---

## Resolution — Must fix (1–8)

Aplicado na branch `feat/rust-gpui-port`; achados 9–20 (Should/Nice) não foram tratados nesta rodada.

1. **FIXED — MCP destructive tools reached the daemon/approval** (`podstack-cli/src/app.rs`, `podstack-mcp/src/catalog.rs`, `podstack-mcp/tests/catalog.rs`). MCP agora acrescenta `--yes` ao argv de tools destrutivas/alto risco (o `--yes` só pula a confirmação local do CLI; política/aprovação/auditoria continuam no `agent.sock`/daemon) e `confirm_destructive` também pula a confirmação quando `PODSTACK_CAPABILITY` está definido (modo agente). O uso humano sem capability segue exigindo `--yes`/TTY. Teste sistemático executa o argv real de cada tool pelo parser/runner do CLI com stub daemon e verifica que todas as tools destrutivas chegam ao RPC sem `PODSTACK_CONFIRMATION_REQUIRED`.
2. **FIXED — MCP argv aligned with CLI parser** (`podstack-mcp/src/catalog.rs`, `podstack-cli/src/cmd_compose_build_machine.rs`, `dispatch.rs`, `catalog.rs`, `podstack-podman/src/compose.rs`). `machines.logs` usa `machine logs --tail` (e `machine console --tail-bytes ... --follow --for` quando há `followSeconds`); `machines.exec.stdin` usa `--stdin-text`; `machines.ports.set` codifica LAN via `@lan` e envia `--label` repetível alinhado aos `--port`; `compose.up` aceita `--file` (relativo/absoluto ao projeto), `--service` repetível e `--no-detach`, e o engine passa `-f`/serviços ao provider; `compose.down/lifecycle` resolvem nomes de projeto via `compose.projects.list` para `workingDir`; `containers.list` aceita `--label`/`--offset`; **`maxBytes` foi removido** do schema/argv de `containers.files`/`machines.files` (o daemon/CLI não implementavam o campo — não anunciar no-op). Teste de tabela tool→argv→`podstack_cli::run_async` com stub daemon cobre todas as 69 tools e checa que nenhuma morre em `flag desconhecida`/confirmação.
3. **FIXED — per-method timeouts, long agent calls, and pull dialog state** (`podstack-protocol/src/timeout.rs`, `podstack-cli/src/rpc.rs`, `podstack-gui/src/backend/rpc.rs`, `podstack-daemon/src/server.rs`, `podstack-gui/src/app.rs`). `operation_timeout(method, params)` define timeouts compatíveis com o handler para pull/push/build/compose/exports/imports/exec/files/máquinas; CLI/GUI usam esse hint mantendo 20–30 s para leituras; no `agent.sock` o `callTimeoutSeconds` curto não cancela operações longas (guard generoso só como teto). `ActionError` de `image.pull` limpa `PullImage.busy` e mostra a mensagem redigida no diálogo. Testes: hint de timeouts, operação longa (220 ms) sobrevivendo a `callTimeoutSeconds=60 ms`, e helper do diálogo de pull.
4. **FIXED — GUI parsers accept real daemon/engine shapes** (`podstack-gui/src/backend/view_models.rs`, `views/networks.rs`, `views/volumes.rs`, `app.rs`). `containers.inspect {id,json}` é desembrulhado (pretty JSON redigido do `json`); `machines.get` lê `sshUser`; `networks.list.containers` numérico vira `container_count` (usado por `in_use`, contagem e telas); `volumes.list.links` vira `links`/contagem; stats aceitam `samples[].Stats[]` e campos raw (`CPU`, `MemUsage`, `MemLimit`, `NetInput/NetOutput`, `BlockInput/BlockOutput`, `Network.*.RxBytes/TxBytes`); snapshots leem `date`. Teste com fixtures reais para todos esses payloads.
5. **FIXED — GUI machine Logs tab** (`podstack-gui/src/backend/rpc.rs`, `view_models.rs`). Request usa `machines.console.read {id, tailBytes: 65536}` (em vez de `tail`) e `parse_logs` aceita `data` string; teste com fixture `{id,data}` gera linhas.
6. **FIXED — GUI volume validation matches engine** (`podstack-gui/src/validation.rs`, `backend/rpc.rs`, `views/dialogs.rs`, `app.rs`, locales). `parse_volume_spec` exige origem absoluta existente (diretório) e destino absoluto sem `..`, expandindo `~/` para o HOME; volumes nomeados como `data:/data` são rejeitados com erro acionável; placeholder/help atualizados para `/host/path:/container/path[:ro]`; conversão para params usa a origem expandida. Testes: casos válidos/inválidos, formulário→`ContainerCreateSpec::to_params` e teste existente de spec RPC.
7. **FIXED — ARM64 cloud images pinned and verified** (`podstack-machines/src/distro.rs`). Todos os seis templates (ubuntu 24.04, debian 12, fedora 44 em amd64/arm64) têm SHA-256/SHA-512 e tamanho pinados a partir das fontes oficiais; `resolve`/`ensure` recusam checksum/tamanho ausente e algoritmo desconhecido; cache e download (incluindo fixture) sempre verificam tamanho + checksum antes de publicar/reutilizar (sidecar de fixture só existe em `cfg(test)`). Testes: rejeição de pin ausente, tamanho inesperado, checksum divergente, cache adulterado e roundtrip válido.
8. **FIXED — failed restart/resize leaves coherent state** (`podstack-machines/src/manager.rs`). Helper único `persist_and_start_restart` persiste `state:"error"` + mensagem quando `start_vm` falha; `update` (inclusive falha de `resize_disk`) religa a VM anterior/recursos antigos e propaga o erro; `set_ports`, snapshots, clone e export usam o helper (resume deixa de ignorar falha de start); `apply_change_restart` também centraliza. Testes com QEMU/QEMU-img falsos cobrem falha de start em `set_ports`, `update` e `export`, e falha de resize com rollback para `running`/disco antigo.

---

## Resolution — Should/Nice (9–20)

Aplicado na branch `feat/rust-gpui-port` sobre os Must fix 1–8. Todos os achados 9–20 foram
tratados como FIXED (nenhum WONTFIX/NOT REPRODUCIBLE).

9. **FIXED — stale cache lock recovered** (`podstack-machines/src/distro.rs`). O `.lock` grava
   PID + timestamp Unix; `LockGuard` considera obsoleto lock com PID morto (`kill(pid,0)`),
   conteúdo corrompido, vazio além da carência ou timestamp acima de 6 h, remove e readquire via
   `create_new` (sem dois downloads concorrentes). Testes: PID morto recupera, lock corrompido/antigo
   recupera e lock ativo bloqueia até o deadline sem remover.
10. **FIXED — operações podadas e órfãs encerradas no restart** (`podstack-core/src/operations.rs`,
    `podstack-daemon/src/agent.rs`). `OperationStore::open` marca não-terminais como `failed`
    (`PODSTACK_INTERRUPTED`), remove terminais expiradas por `ttl_seconds` e limita a 500 entradas
    (descartando as mais antigas); `create`/`register`/`list` também podam e persistem. Testes:
    reload de operação `running` vira `failed`; TTL expira e cap mantém 500.
11. **FIXED — handlers síncronos de máquina fora dos workers Tokio** (`podstack-machines/src/lib.rs`).
    `MachinesService::handle` valida o método e corre `dispatch` em thread dedicada via
    `spawn_machine_blocking` (Future com `Waker`/exchanger próprio; a crate não dependia de Tokio).
    Teste de `machines.console` com follow longo confirma que o primeiro poll devolve `Pending`
    imediatamente e o resultado chega depois, sem bloquear o chamador.
12. **FIXED — respostas limitadas e erro compacto em vez de queda** (`podstack-podman/src/logs.rs`,
    `builds.rs`, `podstack-daemon/src/server.rs`). Logs (`LineSink`/`collect_logs`) e streams
    JSON-lines de pull/push/build limitam o total coletado a 4 MiB, marcando `dropped`/`truncated`
    (e preservando UTF-8/corte por char). No daemon, `write_response_bounded` detecta qualquer
    resposta > 8 MiB (inclui `system.df`/payloads UTF-8 grandes) e envia erro compacto
    `PODSTACK_RESPONSE_TOO_LARGE` com a mesma conexão viva. Testes: teto/corte UTF-8 no `LineSink` e
    duas respostas gigantes (bytes e UTF-8) seguidas de chamada normal na mesma conexão.
13. **FIXED — idempotência escopada por método/cliente/params** (`podstack-daemon/src/server.rs`,
    `agent.rs`). A chave inclui método + cliente autenticado (`ctx.client`, preenchido com
    `identity.id` no `agent.sock`) + chave; o fingerprint `args_hash` sem `idempotencyKey` rejeita
    reuso com parâmetros diferentes via `PODSTACK_CONFLICT`/`PODSTACK_IDEMPOTENCY_CONFLICT`.
    Testes: replay de mesma chave/params, chave nova executa e mesma chave com params diferentes
    conflita sem chamar o serviço.
14. **FIXED — flags/filtros/follow alinhados** (`podstack-daemon/src/admin.rs`, `builtin.rs`,
    `podstack-podman/src/{images,volumes,networks,util}.rs`, `podstack-machines/src/{lib,manager}.rs`,
    `podstack-cli/src/{globals,app}.rs`). `audit.export` aplica filtros de `audit.query`
    (`since/actor/client/tool/capability/decision/result/risk/until`); `system.logs` segue anexos
    por `follow`/`followSeconds` (≤60 s) e `machines.console` faz follow limitado (≤30 s);
    `images/volumes/networks/machines.list` aplicam `filter` textual em valores, `limit` e
    `offset` (com `total`); `--sort` foi removido do parser global (erro de flag desconhecida, não
    é aceito e ignorado). Testes: export filtrado/vazio, follow de `system.logs`, follow de console,
    filtro/paginação de máquinas e helper de paginação do podman.
15. **FIXED — reenvio de portas idênticas é no-op** (`podstack-machines/src/manager.rs`). Portas
    sem `id` casam com a porta existente por host/guest/protocolo/LAN/label e preservam o `id`;
    `same_port` compara spec+id e lista idêntica retorna o meta atual sem stop/start. Teste com
    QEMU fake reenvia a mesma lista em VM rodando e confirma mesmos ids, `updatedAt` e `running`.
16. **FIXED — cache incremental do log de auditoria** (`podstack-daemon/src/agent.rs`,
    `admin.rs`). `AgentRuntime::audit_entries` guarda `Arc<Vec>` e offset por inode/dev/mtime,
    lendo apenas bytes anexados completos; `connections.list`, `audit.query` e `audit.export`
    usam o cache; rotação (novo inode) e truncamento resetam. Teste: append incremental, filtro
    após append, rotação por rename e truncate para zero/reescrita.
17. **FIXED — modo token nunca desvia para `control.sock`** (`podstack-mcp/src/exec.rs`,
    `server.rs`). Com `PODSTACK_AGENT_TOKEN_FILE` configurado, `McpServer` e `resolve_socket`
    selecionam sempre `PODSTACK_AGENT_SOCKET`/`agent.sock`, ignorando `PODSTACK_SOCKET` e socket
    de contexto; sem token a precedência explícita permanece. Testes: combinações puras do
    seletor e subprocesso MCP com `PODSTACK_SOCKET=control.sock` + token confirmando
    `PODSTACK_SOCKET=agent.sock` no processo filho.
18. **FIXED — tetos no import de volume** (`podstack-podman/src/archive.rs`). Extração aplica
    `MAX_IMPORT_ENTRIES` (100.000) e `MAX_IMPORT_TOTAL_BYTES` (2 GiB) por header e durante a
    leitura, aborta com `PODSTACK_INVALID_PARAMS` e remove temporários. Testes com limites
    reduzidos cobrem excesso de entradas, excesso de bytes (zip-bomb pequena) e limpeza de `.tmp`.
19. **FIXED — `agent doctor` retorna exit code coerente** (`podstack-agent/src/lib.rs`,
    `podstack/src/main.rs`). `doctor()` devolve `Ok(bool)` e o binário sai 1 quando `report.ok` é
    falso (JSON e texto), sem mudar a impressão. Testes de integração do binário cobrem relatório
    não saudável (exit 1, `ok:false`) e saudável (exit 0).
20. **FIXED — código morto removido** (`podstack-gui/src/backend/view_models.rs`,
    `views/machine_detail.rs`, `app.rs`). Removidos `StatsVm::disk_percent`, `_empty_hint` e os
    ramos remotos `settings.set` de `appearance.density`/`appearance.reducedMotion` (chaves fora
    do schema; `GuiPrefs` local segue persistindo). Sem mudança de comportamento.
