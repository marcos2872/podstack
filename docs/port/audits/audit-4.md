# Ponytail audit 4 — Rust + GPUI port

**Scope:** `crates/**`, `Makefile`, workspace config and the changed line since Audit 3 (`d6f0d7b..ad2ad4f`) on branch `feat/rust-gpui-port` (HEAD `ad2ad4f`). I read Audits 1–3, Reviews 1–3 and `docs/port/audits/validation-log.md` first, then checked (a) the new/fixed code from Audit 3 and Reviews 3a/3b and (b) less-read areas: GUI views/parsers/format/i18n, `podstack-machines` manager/archive/ssh/qmp/ports/snapshots, `podstack-podman` handlers/streams/exec/files, `podstack-cli` parser/dispatch/output, `podstack-mcp` catalog/schemas/exec, `podstack-agent` install/update/uninstall/doctor, `Makefile`, and test isolation/cleanup. The legacy C++/Qt app was not audited.

**What this repo does:** PodStack is a Linux desktop app that manages Podman containers, images, volumes, networks, Compose projects, QEMU/KVM machines and a local agent layer (CLI, MCP stdio server, policy, approvals, audit log). This audit covers the Rust + GPUI port of that stack.

**Assumed load:** one local user running the GUI, the daemon (`podstackd`), CLI commands and one or more local agent/MCP sessions on the same UID. A handful of containers/VMs, logs that may contain long lines, a TOML/JSON client config, and a 30-day audit log that can grow past 10,000 entries.

---

## Must fix

1. **MCP catalog test overwrites the real user `contexts.json` and switches the default context** (`crates/podstack-mcp/tests/catalog.rs:63-66, 893-955`)
   - **What this is:** `every_tool_argv_reaches_real_cli_parser` runs every MCP tool argv through the real CLI runner, including `contexts.select` → `podstack context use linux --json`. It sets `--socket` to a temp mock socket, but never isolates the context file.
   - **Problem:** `cmd_context("use")` with `--socket` inserts/overwrites context `linux` and saves `contexts.json` under the real `$XDG_CONFIG_HOME`/`$HOME` (`crates/podstack-cli/src/cmd_system.rs:353-386`, `context.rs:120-205`). I confirmed the current user file `/home/marcos/.config/podstack/contexts.json` now contains `{"contexts":{"linux":{"socket":"/tmp/.tmpDuoQIV/control.sock"}},"current":"linux"}` with mtime matching the validation run. After `make test`, any CLI call without `--socket`/`PODSTACK_*_SOCKET` resolves to that dead `/tmp` socket and fails as daemon unavailable.
   - **Fix:** Give the test a temp `PODSTACK_CONTEXT_FILE` (or temp `XDG_CONFIG_HOME`) via an `EnvGuard`, or run `contexts.select` with `--dry-run`; assert the temp file was the only one written. Clean up the test data.
   - **If we skip it:** The normal test suite mutates the developer's/user's real config and leaves the CLI pointing at a deleted temp socket.

2. **`agent install --project --update` and `agent uninstall --project` use the current directory, not the installed project** (`crates/podstack-agent/src/lib.rs:909-920, 961-988`)
   - **What this is:** `--update` finds a project install through the global manifest (`manifest_for(..., "project")`), but writes config/skill using `config_target`/`skill_target`, which resolve against the process cwd. `uninstall --project` likewise computes its paths from cwd and removes the project manifest entry regardless of where that project lives.
   - **Problem:** Install `claude-code --project` in `~/proj`, then run `podstack agent install claude-code --project --update` from `$HOME`. The manifest check passes, then update writes `$HOME/.mcp.json` and `$HOME/.claude/skills/podstack`, and overwrites the manifest's project entry (`paths`/`projectPath`) with `$HOME`, orphaning the real project install. Conversely `podstack agent uninstall claude-code --project` from `$HOME` deletes `~/.claude/skills/podstack` (the user-scope skill path), removes the project manifest entry and, if no user install exists, removes the shared token while `~/proj/.mcp.json` still points to it.
   - **Fix:** Resolve the existing project entry first (`scope_paths(spec, true, manifest_for(...))`), write/remove using those stored paths, and reject `--update`/`--project` when cwd does not match the stored `projectPath` (or document/require explicit path). Add a test running update/uninstall from another directory.
   - **If we skip it:** A refresh or cleanup from the wrong folder corrupts the manifest and leaves the real project install or HOME with wrong files/missing token.

---

## Should fix

3. **`compose.up` loses the `file` override in MCP and rejects valid relative `file` in agent mode** (`crates/podstack-mcp/src/catalog.rs:2013-2021, 631-650`, `crates/podstack-daemon/src/agent.rs:1371-1387`, `crates/podstack-podman/src/compose.rs:314-330`)
   - **What this is:** The MCP schema allows `projectDir` and/or `file` (`anyOf`). `build_argv` pushes `projectDir` if present and only emits `--file` in the `else if` branch. The engine resolves a relative `file` against `projectPath`, but `validate_local_paths` checks `file` alone as an absolute host path.
   - **Problem:** Concrete 1: `podstack_compose_up {"projectDir":"/allowed/proj","file":"compose.override.yaml"}` runs the default `compose.yaml`; the override is silently dropped. Concrete 2: CLI/agent call `podstack compose up /allowed/proj --file compose.override.yaml --json` (documented `compose up <dir> [--file F]`) reaches the daemon with `projectPath` absolute and `file` relative, and `validate_local_paths` returns `PODSTACK_PERMISSION_DENIED: o caminho precisa ser absoluto` even though both resolve inside `allowedLocalPaths`.
   - **Fix:** Always emit `--file` when `file` is provided (even with `projectDir`); in `validate_local_paths`, resolve a relative `file` against `projectPath` before `check_allowed_host_path` (or document/require absolute `file` in the schema and return a clear params error). Add tests for both inputs.
   - **If we skip it:** Agents cannot choose a compose override file; with direct CLI use, the supported relative form is denied by policy.

4. **Truncating SSH/QEMU stderr by byte index can panic inside UTF-8 text** (`crates/podstack-machines/src/ssh.rs:501-509`, `crates/podstack-machines/src/qemu.rs:814-822`)
   - **What this is:** `detail_text` builds a `String` from `from_utf8_lossy` and calls `text.truncate(4096)`. `qemu::start` builds a `&str` from the QEMU stderr log and slices `&detail[..4096]`.
   - **Problem:** `String::truncate`/byte slicing at a fixed byte index panics when 4096 is not a char boundary. Concrete: `podstack_machine_exec {"id":"dev","command":["sh","-c","printf 'a%.0s' $(seq 4095); printf 'é' >&2; exit 1"]}` yields 4097 bytes of SSH stderr with `é` at bytes 4095–4096; `text.truncate(4096)` panics. `machines.create` with a QEMU CLI error log containing a non-ASCII path/character past 4096 bytes panics the same way. `spawn_machine_blocking` catches the panic and returns a generic internal error, losing the actual stderr detail.
   - **Fix:** Truncate on a UTF-8 char boundary (e.g. `floor_char_boundary(4096)` or `chars().take(...)`/byte helper) or truncate bytes before `from_utf8_lossy`. Add a unit test with multi-byte text across the boundary.
   - **If we skip it:** Valid commands or VM starts with non-ASCII output produce an internal error/panic instead of the useful error detail.

5. **`system.logs` and `system.report --include-logs` have no total response byte cap** (`crates/podstack-daemon/src/builtin.rs:571-586, 1077-1128, 1268-1285`, `crates/podstack-protocol/src/framing.rs:14`)
   - **What this is:** `read_logs` caps the line count (`tail` up to 10,000, default 500 for `system.logs`) and each line to 256 KiB, but never caps total collected bytes. `system.logs` returns all lines in one RPC response; `system.report --include-logs` serializes up to 10,000 lines into a pretty JSON file.
   - **Problem:** Concrete: `<state>/logs/app.log` has 20 KiB of text per line and 500 lines; `podstack system logs --tail 500` builds a ~10 MiB JSON response, `write_response_bounded` sees it exceeds the 8 MiB frame and returns `PODSTACK_RESPONSE_TOO_LARGE` instead of a truncated list. With control/quote-heavy lines the expansion is up to 6×. `system.report --include-logs` reads up to 10,000 × 256 KB lines into memory and writes a potentially multi-GB report under `state/reports`.
   - **Fix:** Track JSON-escaped bytes in `read_logs` (same budget style as `LineSink` in `podstack-podman/src/logs.rs`) and stop/mark `truncated` before the frame limit; use that for both `system.logs` and `system.report`. Add a test with large lines asserting serialized response size ≤ frame limit.
   - **If we skip it:** A noisy or verbose daemon log breaks the diagnostic logs command and can allocate/disk-fill on report generation.

6. **GUI treats volumes with unknown usage as unused** (`crates/podstack-gui/src/backend/view_models.rs:841-862`, `crates/podstack-gui/src/views/volumes.rs:40-50, 118-137`, `crates/podstack-podman/src/volumes.rs:104-112`)
   - **What this is:** When `/system/df` fails, the engine deliberately returns `links: null`, `size: null` and `usageKnown: false` for each volume (Audit 1 fix for prune preview). The GUI `parse_volume` ignores `usageKnown` and defaults `links` to 0; `VolumeVm::in_use` only checks `containers`/`links`.
   - **Problem:** Concrete: Podman `/system/df` times out or errors; `volumes.list` returns every volume with `links:null, usageKnown:false`. The GUI shows them in the "Sem uso" filter/count and enables "Limpar sem uso…" (because `!in_use()` is true), even if they are mounted by running containers. The confirmation dialog then uses that wrong count (`PruneVolumes { count }`), telling the user volumes are unused when usage is unknown.
   - **Fix:** Parse `usageKnown` (or keep `links` as `Option`) and treat unknown usage as not-unused: hide from Unused filter, don't enable/count the prune action for unknown entries (or show "uso desconhecido"). Add a parser test with `links:null, usageKnown:false`.
   - **If we skip it:** The GUI lies about volume usage and invites a prune action exactly when the daemon cannot prove the volumes are unused.

7. **Failed metadata save after a disk grow leaves a previously running VM stopped** (`crates/podstack-machines/src/manager.rs:983-987, 998-1029`)
   - **What this is:** `Manager::update` stops a running VM, calls `qemu::resize_disk`, then persists metadata. If the persist fails and the disk was resized, it returns early.
   - **Problem:** Concrete: VM `dev` is running; `machines.update {"id":"dev","diskBytes":<larger>}` stops the VM, `qemu-img resize` succeeds, then `store.persist` fails (e.g. state/config disk full or read-only data dir). The function returns `"O disco cresceu, mas não foi possível salvar os metadados"` without calling `persist_and_start_restart`/`resume_after_stop`, so the VM stays stopped although it was running, and the persisted `disk_bytes` is still the old value while the qcow2 file is larger.
   - **Fix:** On persist failure after resize, either restart the VM (with a clear error mentioning the VM state) or roll back/return only after restoring the prior running state; cover with a fake QEMU test where persist fails after resize.
   - **If we skip it:** A failed metadata write silently downs a running VM and leaves metadata inconsistent with the disk.

8. **MCP tests still race with env-mutating tests** (`crates/podstack-mcp/tests/server.rs:11, 143-145, 254-256, 366-390, 415-440`)
   - **What this is:** `ENV_LOCK` serializes only the three tests that mutate process env (subprocess mode, subprocess timeout/client label, in-process client label). Other tests call `McpServer::new` and invoke tools in-process without the lock.
   - **Problem:** Concrete: `in_process_client_label_reaches_agent_hello_and_request_meta` holds `ENV_LOCK` and sets `PODSTACK_AGENT_TOKEN_FILE`/`PODSTACK_AGENT_SOCKET` to a live mock server returning `{"state":"ok"}`. If `tools_call_validation_unknown_tool_and_stub_error` runs at the same time (which it can with `--test-threads=2`), its `podstack_status` call can connect to that mock socket, return success (`isError:false`), and fail its assertion that `isError == true`; similarly `podstack_containers_list` can receive mock data. This is the same class of process-env race Audit 3 fixed in `podstack-cli` tests, but not here.
   - **Fix:** Use one shared lock (or a child-process harness) for every test that constructs `McpServer`, runs a tool, or reads the relevant env vars; or set the env snapshot before spawning and restore with `EnvGuard` everywhere. Re-run the suite in parallel repeatedly.
   - **If we skip it:** CI/dev runs of `cargo test -p podstack-mcp` can fail non-deterministically depending on test scheduling.

9. **`machine port add`/`rm --dry-run` returns params the target method rejects** (`crates/podstack-cli/src/cmd_compose_build_machine.rs:1073-1077, 1099-1103`, `crates/podstack-machines/src/lib.rs:773-779`)
   - **What this is:** `machine port add --dry-run` emits `crate_dry_run("machines.ports.set", {"id": ..., "add": port})`, and `rm` emits `{"id": ..., "remove": target}`. The real call fetches the current port list and sends `{"id":..., "ports":[...]}`.
   - **Problem:** Concrete: `podstack --dry-run machine port add dev --host 8080 --guest 80 --json` reports `method:"machines.ports.set"` with `params:{"id":"dev","add":{...}}`. `machines.ports.set` requires `ports` and returns `PODSTACK_INVALID_PARAMS` (`Informe a lista completa de portas em ports.`) if those params are replayed; the docs say `--dry-run` returns the method/params that would be sent. Automation that reviews/replays the plan sees an invalid request.
   - **Fix:** In dry-run, compute the real full port list (or emit a documented plan shape with `add`/`remove` and mark it non-replayable), preferably reuse the same list+merge code as the real path without calling `ports.set`. Add a CLI test that feeds the dry-run params shape through the CLI/engine validation or asserts the full `ports` array.
   - **If we skip it:** Dry-run output for a common port operation is not a valid request plan.

10. **New `CommandInvalid` error has no translation in the locale files** (`crates/podstack-gui/src/i18n.rs:106-108`, `crates/podstack-gui/locales/pt-BR.json`, `crates/podstack-gui/locales/en-US.json`)
    - **What this is:** The new `FieldError::CommandInvalid` maps to `t!("Comando inválido: aspas ou escape sem fechamento")`.
    - **Problem:** That key exists in neither `pt-BR.json` nor `en-US.json` (all only check key exists in both catalogs; my literal scan found this as the only missing `t!` key in the GUI crate). Concrete: with the UI in `en-US`, entering `sh -c "echo` and submitting the New Container dialog shows the Portuguese message instead of English.
    - **Fix:** Add the key to both catalogs (e.g. en-US: "Invalid command: unclosed quote or escape"). Run the existing i18n/locale consistency test if any.
    - **If we skip it:** The English UI shows an untranslated Portuguese validation error.

11. **Dead-code suppressors remain after removing `allow(dead_code)`** (`crates/podstack-machines/src/archive.rs:6-8, 773-775`, `crates/podstack-machines/src/manager.rs:1894`, `crates/podstack-gui/src/views/containers.rs:865`, `crates/podstack-gui/src/app.rs:4090`)
    - **What this is:** Audit 3 removed crate-level `allow(dead_code)` and many dead items, but some leftovers are kept alive by imports and dummy statements: `archive.rs` imports `atomic_write`, `has_control_chars`, `valid_machine_name` only for `let _ = ...;` at lines 773-775; `manager.rs` has `let _ = &existing;` after `existing` is already used; `containers.rs` has `let _ = &close_id;`; `app.rs` computes `value` then does `let _ = &mut value;` before returning for Bool/Enum settings.
    - **Problem:** These lines cannot change behavior; they keep unused imports/values alive and mislead readers (for example `close_id` looks like it matters to the inspector close handler). They also defeat the compiler's dead-code check for those items.
    - **Fix:** Delete the three unused imports and the three no-op statements (keep `existing` only if its earlier check is still used; restructure `open_setting_editor` so the match arm returns before building `value`). No behavior change.
    - **If we skip it:** About 8 lines of dead code remain and future dead code can hide behind the same pattern. Lean: about -8 lines, -0 dependencies.

---

## Left out

Smaller items not numbered: `system.report` keeps writing `state/reports/report-*.json` with no retention or cleanup (known from Audit 2, still true); `agent uninstall` without a manifest entry still deletes the skill directory and reports success; `containers.files.list/upload` silently ignores mount entries with empty source/destination in direct RPC payloads; several `system.logs`/`containers.list` docs still say `tail` defaults differ from code (500 vs 1000 etc.).

**Verdict:** Not healthy yet. Fix 1–2 first (test mutating the real `contexts.json`, project-scope update/uninstall using cwd), then 3–8 (compose file handling, UTF-8 truncation panic, unbounded `system.logs`, GUI unknown volume usage, stopped VM on persist error, MCP test env race).

**Lean:** about -8 lines, -0 dependencies possible.

**Not checked:** I did not run `cargo build`, `cargo test`, `clippy`, `cargo fmt`, a live daemon/GUI/MCP session, real Podman, QEMU/KVM, CRIU, systemd or Wayland/X11. I did not read every line of `podstack-gui/src/app.rs` (5,911 lines), `views/containers.rs`, `backend/view_models.rs`, `podstack-cli/src/catalog.rs`, `podstack-mcp/src/catalog.rs` or all test bodies; I focused on the new diff, changed contracts, risky paths, and test isolation. I did read `/home/marcos/.config/podstack/contexts.json` and confirmed the temp path from the test run (no user files were modified by this audit).

---

## Resolution — Audit 4 (1–11)

1. **FIXED** — `every_tool_argv_reaches_real_cli_parser` agora isola `PODSTACK_CONTEXT_FILE` em tempdir via `EnvGuard` e valida que `contexts.select` gravou apenas o arquivo temporário. O arquivo real `~/.config/podstack/contexts.json`, que continha somente o contexto de teste `linux` apontando para `/tmp/.tmpDuoQIV/control.sock` (artefato inequívoco do teste), foi removido após a correção; testes subsequentes não o recriaram.
2. **FIXED** — `install --update --project` e `uninstall --project` resolvem os caminhos pelo `installed.json` (`projectPath` + `paths.config`/`paths.skill`) e validam que os caminhos correspondem ao `projectPath`/cliente. Após o Review 4, o manifesto aceita múltiplas entradas de projeto chaveadas por `projectPath` canônico e update/uninstall selecionam pela correspondência exata com o cwd; cwd divergente/ambíguo falha com erro claro sem efeitos. Testes cobrem dois projetos, update/uninstall fora do cwd e manifesto ambíguo/inseguro.
3. **FIXED** — `build_argv` do `compose.up` MCP sempre emite `--file` quando presente (mesmo com `projectDir`) e `validate_local_paths` resolve `file` relativo contra `projectPath` antes de `check_allowed_host_path` (rejeita `..`/escape e `file` relativo sem projectPath). Testes no catálogo MCP e no validador de agente.
4. **FIXED** — `detail_text` (SSH) e os detalhes de erro do QEMU/qemu-img truncam por fronteira UTF-8 (`floor_char_boundary`/`truncate_utf8` em `machines/util.rs`), sem panic com multibyte no limite; testes com `é` em 4095–4096 bytes.
5. **FIXED** — `read_logs` conta bytes JSON-escapados e limita o total a 4 MiB mantendo as linhas mais recentes e marcando `truncated:true`; o mesmo caminho alimenta `system.report --include-logs`. Teste com linhas grandes garante resposta e report abaixo de `MAX_FRAME_BYTES` (8 MiB).
6. **FIXED** — `VolumeVm` passou a carregar `usage_known` (de `usageKnown` ou de `links:null`), com `is_unused()` exigindo uso conhecido; filtro "Sem uso", contagem/habilitação do prune e o texto da UI ("Uso desconhecido" pt-BR/en-US) não tratam mais desconhecido como livre. Testes de parser, filtro e UI.
7. **FIXED** — Falha de `store.persist` após resize bem-sucedido restaura os recursos anteriores em memória e religa a VM que estava rodando via `restart_vm_best_effort` (persistência best-effort), devolvendo erro explícito; teste com fake QEMU força falha de persistência (config.json como diretório) e verifica processo religado e estado coerente.
8. **FIXED** — Todos os testes de `server.rs` que constroem `McpServer`/invocam tools passaram a segurar o `ENV_LOCK` compartilhado, eliminando a disputa com os testes que mutam env.
9. **FIXED** — `machine port add/rm --dry-run` consulta `machines.ports.list` e devolve `params: {id, ports:[...]}` com a lista completa/tipada que `machines.ports.set` aceita (sem `add`/`remove`); testes CLI verificam o plano sem mutação e teste do handler valida o formato do plano.
10. **FIXED** — Chave `Comando inválido: aspas ou escape sem fechamento` adicionada a `pt-BR.json` e `en-US.json` ("Invalid command: unclosed quote or escape"), com teste de tradução/fallback.
11. **FIXED** — Removidos imports/`let _` mortos (`archive.rs`, `manager.rs`) e o `close_id`/`let _ = &close_id` de `containers.rs`; `open_setting_editor` retorna cedo para Bool/Enum antes de montar `value`. Sem mudança de comportamento.
