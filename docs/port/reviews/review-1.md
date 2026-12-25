# Ponytail review 1 — fixes from Audit 1

**Scope:** `git diff 9d5c914..0a9a0cd` on `feat/rust-gpui-port` (commits `6ef7c47`, `7aef5d0`, `6708580`, `90fd66f`, `b7d71f8`, `b711f75`, `0a9a0cd`), plus connected code and docs. Legacy C++/Qt app not reviewed.

**Assumed load:** one Linux user running the GUI, the daemon, CLI commands, and several agent/MCP sessions in parallel on the same UID.

What this change does: It fixes the 20 findings of Audit 1: adds `settings.*`, enforces `agent.allowedLocalPaths`, fixes GUI/MCP payloads, makes machine jobs durable operations, makes exports/imports safer, adds config/agent limits, removes dead machine subscription code, and serializes machine state changes.

## Must fix

1. **`allowedLocalPaths` is still bypassed through field aliases** (`crates/podstack-daemon/src/agent.rs:1041-1058`, `crates/podstack-podman/src/containers.rs:372`, `crates/podstack-podman/src/files.rs:59-61`)
   - **What this is:** The new central path check runs before dispatch and looks at selected parameter names.
   - **Problem:** The engine accepts more names than the check. `containers.create` reads `mounts[].source` **or `src`**; `validate_local_paths` only reads `source`. `containers.files.download` reads `destination`, `localPath`, or `local_path`; the guard only checks `destination` and `localPath`. Concrete call: `containers.create {"image":"nginx:alpine","mounts":[{"src":"/home/user/.ssh","target":"/x"}]}` or `containers.files.download {"id":"c","path":"/x","local_path":"/home/user/.ssh/authorized_keys"}`. The guard sees no fields, returns `Ok`, and the engine uses the alias to read/write outside the roots (or writes anywhere when the allowlist is empty).
   - **Fix:** Check every engine alias (`source`/`src`, `destination`/`localPath`/`local_path`) or normalize parameters to one name before validation. Add tests for each alias with an empty allowlist and with an outside root.
   - **If we skip it:** Audit 2's host-file boundary is still open through trivial input spelling changes.

2. **`state_lock` misses most writers, and `reconcile` can overwrite a transition** (`crates/podstack-machines/src/manager.rs:315-356, 780-843, 930-965, 1099-1151, 1348-1402`; only create/rename/ports/clone/import take it at `626, 1002, 1184, 1848, 2154`)
   - **What this is:** The fix adds one global mutex around some check-then-write blocks and throttles `reconcile`.
   - **Problem:** `start`, `stop`, `restart`, `update`, `delete`, `apply_change_restart`, snapshot methods, and `reconcile` all persist through `Store::persist`, which does `load_all()` then writes the whole `machines.json`. They do not take `state_lock`. Example: `machines.list` runs `reconcile`, which snapshots old metadata and checks `is_busy == false`; then `machines.start dev` persists `state:"starting"`; the reconcile loop then persists its old copy `state:"stopped"`. Similarly, concurrent `start A` and `create B`/`update B` write indexes built from stale snapshots, so one state/update is lost. `reconcile` checks `is_busy` on an old snapshot; a start that acquires the per-machine lock after that check is not protected.
   - **Fix:** Serialize every `Store` read-modify-write of the index under one lock (all methods that call `persist`, `write_index`, or `remove_from_index`), and re-check busy/transition state after taking the lock. Add concurrent start/reconcile and start/update tests.
   - **If we skip it:** Parallel GUI/CLI/agent actions can report a running VM as stopped or lose a resource update.

3. **Concurrent settings writes can lose updates or corrupt `config.json`** (`crates/podstack-daemon/src/settings.rs:117-120, 154`; `crates/podstack-core/src/settings.rs:123`)
   - **What this is:** `settings.set/reset` loads the file, changes it, and saves atomically.
   - **Problem:** The daemon spawns one task per connection, and there is no lock around load-modify-save. Two concurrent `settings.set` calls (GUI + CLI, or two control connections) both read the old map; the second save overwrites the first key change. They also both use the same temp path `config.json.tmp.<pid>` because `Settings::save` uses only the process id; the handles truncate the same file and one `rename` can fail or publish mixed bytes.
   - **Fix:** Add a per-runtime settings mutex around load+set/reset+save, and give `Settings::save` a unique temp name (`create_new` with a counter/random suffix), then fsync. Test two parallel `settings.set` calls keep both keys.
   - **If we skip it:** Settings silently disappear or fail with I/O errors under normal parallel use.

4. **`settings.reset` without a key drops preserved/migrated keys** (`crates/podstack-daemon/src/settings.rs:148-154`, `crates/podstack-core/src/settings.rs:70-88`)
   - **What this is:** Reset-all replaces the config with the defaults map.
   - **Problem:** `Settings::load` explicitly preserves unknown keys, and `docs/engineering/api-rpc.md:735` promises reset-all preserves `schemaVersion` and the whole `setup.*` block. With a migrated config containing `schemaVersion`, `setup.completed`, or `network.proxy`, `settings.reset {}` writes only the 25 known defaults; all those keys are deleted. (Reset-key also rejects `setup.*` as unknown, unlike the documented contract.)
   - **Fix:** Build reset-all by starting from the current map and writing each known key's default, preserving unknown keys (at least `schemaVersion`, `setup.*`, and proxy keys); or update the docs/contract if dropping them is intended. Add a test with extra keys.
   - **If we skip it:** Reset-all destroys onboarding/proxy data from existing configs, contrary to the documented contract.

## Should fix

5. **MCP output cap does not bound the real response size and skips errors** (`crates/podstack-mcp/src/server.rs:64-78, 242-279, 520-535`)
   - **What this is:** `truncate_output_envelope` limits the CLI envelope in `structuredContent`.
   - **Problem:** `tool_success_result` serializes the same envelope again into `content[0].text`, so a response capped at `maxBytes` is sent twice (about 2× the configured cap; JSON escaping can add more). The error branch (`532-534`) calls `tool_error_result` without `truncate_output_envelope`, so a large error detail bypasses the cap completely. Tests only measure the inner envelope, not the final MCP result.
   - **Fix:** Truncate the final MCP result (or stop duplicating the envelope in `content` when `structuredContent` is present, and cap both), apply the cap to error results too. Add a test that asserts serialized `result` length <= cap for success and error.
   - **If we skip it:** `agent.output.maxBytes` is not the promised wire cap; large errors still reach the model.

6. **`audit.export` creates directories before validating the path** (`crates/podstack-daemon/src/admin.rs:408-424`)
   - **What this is:** The fix validates the export destination with `canonical_write_target` (rejects `..` and symlinks).
   - **Problem:** Before that validation, lines 408-418 call `create_dir_all(parent)` on the raw path. A path like `/tmp/work/missing/../../outside/dir/export.json`, or a path whose parent has a symlink, creates directories outside the intended location before the request fails with `PODSTACK_INVALID_PARAMS`. This is a write side effect through a rejected path.
   - **Fix:** Run `canonical_write_target` (or lexical/symlink checks) first, then create the parent only for an accepted path; test that a rejected traversal/symlink creates nothing.
   - **If we skip it:** The path guard rejects the write but still performs filesystem changes through the bad path.

7. **`read_logs` reads whole log files into memory on the async worker** (`crates/podstack-daemon/src/builtin.rs:350-392, 762, 913-920`)
   - **What this is:** `system.logs` and `system.report --includeLogs` read `<state>/logs/*` and return a tail.
   - **Problem:** Each file is loaded with `std::fs::read_to_string` and every line is collected before the `tail` slice is taken, directly inside the async handler. With a 1 GiB `daemon.log` and `{"tail":10}`, the daemon allocates and parses ~1 GiB and blocks the tokio worker; `system.report` uses the same path with `tail:10000`.
   - **Fix:** Read a bounded tail (seek from end or chunked read with a byte/line cap), skip over-large lines, and run it in `spawn_blocking`. Add a test with a large log file and small `tail`.
   - **If we skip it:** A large debug log can stall or OOM the daemon.

8. **Revoking a connection does not stop an already authenticated connection** (`crates/podstack-daemon/src/agent.rs:886-927`, `crates/podstack-daemon/src/server.rs:309, 395, 435`)
   - **What this is:** `agent.connections.revoke/revokeAll` remove token files and approvals.
   - **Problem:** The connection keeps `agent_session: Some(identity)` after `agent.hello`; later requests only check that option (`server.rs:435`) and never check whether the token still exists. Concrete: client opens `agent.sock`, authenticates, then control calls `agent.connections.revoke`; the same open client continues calling tools successfully, while only a new `agent.hello` fails.
   - **Fix:** Store a revocation epoch or re-check the token file (or a per-client active flag) on each agent request; clear session/close if revoked. Add a test that calls a tool on the same socket after revoke and expects `PODSTACK_PERMISSION_DENIED`.
   - **If we skip it:** The UI "revoke" action does not cut off a connected agent until it reconnects.

9. **`operations.create` is still callable from the agent socket** (`crates/podstack-daemon/src/agent.rs:987-993`; `crates/podstack-daemon/src/admin.rs:50, 476`)
   - **What this is:** The fix removes MCP's post-hoc fake operations, and `docs/port/13-agentic.md:163-167` lists `operations.create` under human control RPC.
   - **Problem:** `classify_method` explicitly maps `operations.create` to `RiskClass::Read` and `is_agent_admin_method` does not deny it. An authenticated agent can call `operations.create {"capability":"images.pull","state":"running"}` and create a durable fake operation that `operations.get/list` will show forever. This is the same fake-operation path Audit 6 removed from MCP, now reachable directly.
   - **Fix:** Remove `operations.create` from the agent classification (or add it to the agent-denied list), keeping it control-socket only. Add an agent-socket test that expects denial.
   - **If we skip it:** Agents can forge durable operations and clutter the operation store again.

10. **Global `state_lock` is held during slow VM stop/start and SSH sync** (`crates/podstack-machines/src/manager.rs:1183-1328, 2154-2300`)
    - **What this is:** `set_ports` and `import` take the global `state_lock`.
    - **Problem:** In `set_ports` the guard is held while `stop_vm` and `start_vm` run (seconds) and in `import` while SSH config sync and the old VM stop/rename run. During that time every `create`, `clone`, `rename`, and `import` on unrelated machines blocks on the same mutex. This is a real stall for parallel CLI/agent actions.
    - **Fix:** Hold `state_lock` only around the index snapshot/name/port check and the short persist; do VM stop/start and SSH sync outside the lock (with the per-machine lock protecting that machine). Add a concurrent create-during-ports-restart test.
    - **If we skip it:** One port change or import blocks all machine management for seconds.

11. **GUI test is flaky because locale is process-global and locks are not shared** (`crates/podstack-gui/src/app.rs:5284-5319`, `crates/podstack-gui/src/i18n.rs:15-18, 469`)
    - **What this is:** Validation log recorded `engine_summary_uses_engine_version_not_daemon_version` failing in parallel runs: expected `" · aguardando engine"`, got `" · waiting for engine"`.
    - **Problem:** `rust_i18n::set_locale` is process-wide. Tests in `i18n.rs` use a private `LOCALE_LOCK`, but tests in `app.rs` (lines 5141, 5154, 5163, 5191, 5285, 5311, 5319, 5329) call `set_locale` without any lock, so they race with each other and with `i18n.rs` tests. This is the exact failure in `docs/port/audits/validation-log.md`.
    - **Fix:** Put a test-only `pub(crate) fn locale_guard()` mutex in `i18n.rs` and acquire it in every test in both `app.rs` and `i18n.rs` that calls `set_locale` (or avoid localized strings in these tests). Re-run the GUI tests in parallel.
    - **If we skip it:** CI fails randomly with unchanged code.

12. **No test covers the CLI `userDataPath` agent-mode root check** (`crates/podstack-cli/src/cmd_compose_build_machine.rs:44-105`, `crates/podstack-cli/tests/cli.rs:1351-1400`)
    - **What this is:** In agent mode the CLI reads `--user-data <path>` itself and checks `agent.allowedLocalPaths`; the daemon only receives the file content.
    - **Problem:** The new CLI tests run without `PODSTACK_CAPABILITY`, so they take the human branch (`agent_mode == false`). No test exercises the root check, symlink/traversal rejection, or 1 MiB cap in agent mode. A regression in env detection would pass all tests while letting an MCP agent read any host file and send it to the VM.
    - **Fix:** Add a CLI test with `PODSTACK_CAPABILITY` set, an allowed root, and cases: inside root accepted, outside root rejected, symlink escape rejected, missing file rejected.
    - **If we skip it:** The only enforcement for MCP `userDataPath` can break without a failing test.

13. **RPC docs do not match the implemented contract** (`docs/engineering/api-rpc.md:109, 732, 735`; `docs/port/13-agentic.md:167, 271-274`)
    - **What this is:** The fixes changed several behaviors and docs were partly updated.
    - **Problem:** Concrete mismatches:
      - `api-rpc.md:109` says `system.hello` returns `podman:{version,api,socket,rootless}`; code (`builtin.rs:827-834`) returns `podman:{apiVersion,socket,mode}` (no `version`, no `rootless`).
      - `api-rpc.md:732` says settings write failure returns `PODSTACK_IO_ERROR`; `settings.rs:43-49` maps all other errors to `JSONRPC_INTERNAL_ERROR` without that symbolic code.
      - `api-rpc.md:735` promises reset-all preserves `schemaVersion`/`setup.*`, but finding 4 shows it drops them.
      - `port/13-agentic.md:271-274` still says rate-limit/output-cap enforcement is pending, while `port/13-agentic.md:59-73` says it is implemented.
      - `port/13-agentic.md:167` lists `operations.create` as human-only, but finding 9 shows agents can call it.
    - **Fix:** Update the docs or the code so each contract matches the real behavior; add a doc/contract check where cheap.
    - **If we skip it:** Agents, CLI/GUI developers, and future fixes follow wrong contracts.

## Nice to have

14. **`system.doctor` prints the default socket instead of the configured engine socket** (`crates/podstack-daemon/src/builtin.rs:476-491`)
    - **What this is:** `doctor_checks` formats the `engine.socket` check detail from `runtime.paths.podman_socket`.
    - **Problem:** `BuiltinService` probes `self.engine_socket` (which can come from `engine.socket` settings), but the check prints `paths.podman_socket`. With `engine.socket=/run/podman/podman.sock`, `system.doctor` reports the default `/run/user/.../podman.sock` in `detail`, hiding which socket was actually tested.
    - **Fix:** Pass `self.engine_socket` into `doctor_checks` and print that path. Small test addition.
    - **If we skip it:** Diagnostics point users at the wrong socket.

15. **Agent policy reads live `engine.mode` while the daemon only applies it at restart** (`crates/podstack-daemon/src/agent.rs:326-330`, `crates/podstack-daemon/src/config.rs:35-54`)
    - **What this is:** `engine.mode` is marked restart-required and applied to `DaemonConfig` at startup.
    - **Problem:** `AgentRuntime::policy_config` reads `engine.mode` from the file on every call. After `settings.set engine.mode rootful` (which returns `restartRequired:true`) but before restart, the daemon still uses the rootless engine while agent policy already treats the engine as rootful (`if rootful && !allow_rootful` denies mutations). The status reports `engine.mode:"rootless"` while policy denies as rootful.
    - **Fix:** Use the daemon's active `engine_mode` for policy, or reload policy only after restart; add a test that setting `engine.mode` does not change policy until restart.
    - **If we skip it:** Agent mutations are denied or allowed against a mode the daemon is not running.

16. **Cancel handling is written twice in the operation monitor** (`crates/podstack-daemon/src/server.rs:812-820, 843-858`)
    - **What this is:** The monitor checks for `state == "cancelled"` and sends `machines.cancel` once before polling and again inside the running branch.
    - **Problem:** The same `if !cancel_sent { cancel_sent = true; dispatch("machines.cancel") }` block is duplicated, and the second copy is only reached after the first already peeked the store; this is extra code that must be kept in sync.
    - **Fix:** Check cancellation once at the top of the loop and reuse `cancel_sent`; the running branch only sleeps/continues.
    - **If we skip it:** No behavior bug, just duplicate state machine logic.

Verdict: fix 1, 2, 3 and 4 first.
Lean: about -10 lines possible (duplicated cancel branch in `maybe_track_operation`; dead code removal in Audit 1 was otherwise effective).
Not checked: I did not compile or run tests, did not exercise real Podman/QEMU/GUI/Wayland, and relied on `validation-log.md` for the recorded test results; review is static over the diff plus connected code/docs.


---

## Resolution — Review 1

Aplicado na rodada 1c em `feat/rust-gpui-port` (sem alterar o relatório original acima).
Todos os achados Must/Should e os Nice foram corrigidos; testes herméticos adicionados para os
casos de regressão (falham no código anterior).

| # | Status | Rationale / mudança |
|---|---|---|
| 1 | **FIXED** | `validate_local_paths` cobre todos os aliases aceitos pelos handlers (`mounts[].source/src`, `destination/localPath/local_path`, `sourcePath/source_path/source` etc.); `allowed_roots` + `check_allowed_host_path` continuam canonicalizando e rejeitando traversal/symlink/fora da raiz. Testes unitários e no `agent.sock` com allowlist vazia e preenchida. |
| 2 | **FIXED** | `Store` serializa todo `persist`/`commit_index`/`remove_from_index`/`load_all` em um `Mutex` compartilhado (RMW atômico do índice); `commit_index` cobre o import. `reconcile` adquire o lock por-machine e relê o metadado atual antes de gravar, pulando `provisioning/starting/stopping/deleting/deleted`. Teste de persists concorrentes e reconcile/transição. |
| 3 | **FIXED** | `SettingsService` tem mutex de escrita em `settings.set/reset`; `Settings::save` usa `create_new` com sufixo único (`pid+counter+nanos`), `flush`+`sync_all`, `0600` e rename atômico (cleanup do temp em erro). Testes de saves concorrentes no core e N `settings.set` paralelos no daemon. |
| 4 | **FIXED** | `settings.reset {}` parte do mapa atual, repõe defaults das chaves conhecidas e preserva chaves extras/migradas (`schemaVersion`, `setup.*`, `network.proxy`). Doc `api-rpc.md` e `13-agentic.md` alinhadas; teste com chaves extras. |
| 5 | **FIXED** | O cap `agent.output.maxBytes` incide sobre o resultado final de `tools/call` (`structuredContent` + `content`), para sucesso e erro; quando truncado, `content[0].text` vira `[truncated]` (sem duplicar o envelope) e o preview é redigido/UTF-8 válido. Erros de serialização viram erro estável. Testes com strings grandes/UTF-8 em sucesso e erro. |
| 6 | **FIXED** | `audit.export` valida lexicalmente, rejeita qualquer componente symlink e calcula o alvo sem efeitos antes de `create_dir_all`/abrir; também compara com o arquivo de auditoria antes de criar diretórios. Teste garante que traversal e symlink no pai não criam nada. |
| 7 | **FIXED** | `read_logs` roda em `spawn_blocking`, faz scan limitado a 8 MiB a partir do fim de cada arquivo, lê linha a linha com `BufRead` (sem carregar arquivo inteiro), ignora linhas > 256 KiB e mantém só as últimas `tail` linhas em memória; `truncated` cobre descarte por cap/tail. Teste com log > 8 MiB e tail pequeno. |
| 8 | **FIXED** | `ClientIdentity` guarda a impressão digital SHA-256 do token; cada requisição de agente revalida o token atual no disco (antes de executar e novamente antes do dispatch). Revogar/rotacionar token limpa a sessão e retorna `PODSTACK_PERMISSION_DENIED`; aprovações pendentes já eram negadas por `revoke_approvals`. Teste na mesma conexão após revoke. |
| 9 | **FIXED** | `operations.create` removido de `classify_method` e adicionado a `is_agent_admin_method` (continua só no `control.sock`); `operations.get/cancel/list` seguem disponíveis. Teste no `agent.sock` espera `PODSTACK_PERMISSION_DENIED`. |
| 10 | **FIXED** | `set_ports` e `import` seguram `state_lock` só em seções curtas de validação/reserva/commit; stop/start da VM, SSH config sync, stop da VM substituída e rename ficam fora com o lock por-machine, com revalidação curta antes do commit. Teste de concorrência com fake QEMU lento: `ports.set` em outra VM completa rápido durante o restart, e a mesma VM retorna `CONFLICT`. |
| 11 | **FIXED** | Guard de teste compartilhado `i18n::locale_guard()` (`Mutex` estático) usado por todos os testes que alteram/afirmam locale em `i18n.rs`, `app.rs` e módulos de views/pattern; `cargo test -p podstack-gui --lib` repetido 5x em paralelo passou. |
| 12 | **FIXED** | Novo teste CLI `machine_create_user_data_agent_mode_enforces_allowed_roots` com `PODSTACK_CAPABILITY` + `XDG_CONFIG_HOME` temporário cobre arquivo dentro da raiz (aceito e conteúdo enviado), fora da raiz, traversal, symlink escape e arquivo ausente (sem RPC), com env serializado por `ENV_LOCK`. |
| 13 | **FIXED** | `docs/engineering/api-rpc.md` corrigido (`system.hello` `podman:{apiVersion,socket,mode}`, erro de settings `-32603`, reset preservando extras, logs/doctor) e `docs/port/13-agentic.md` atualizado (output cap final, revoke de sessão ativa, aliases de roots, `operations.create` humano-only, rate limit/output cap implementados). |
| 14 | **FIXED** | `doctor_checks` recebe `self.engine_socket` e mostra o socket configurado/ativo; teste com `/run/podman/podman.sock`. |
| 15 | **FIXED** | `AgentRuntime` recebe `with_engine_mode` do `DaemonConfig` (snapshot do startup); `policy_config` usa esse modo ativo em vez de reler `engine.mode` do arquivo. Teste confirma que `settings.set engine.mode` só vale após restart (nos dois sentidos). |
| 16 | **FIXED** | `maybe_track_operation` removeu o bloco duplicado de cancelamento; o estado `cancel_requested` é avaliado uma vez no topo do loop e impede sobrescrever a operação cancelada enquanto o job termina. Testes de operações/cancelamento seguem verdes. |

Veredito da rodada: 16/16 FIXED, sem WONTFIX/NOT REPRODUCIBLE.
