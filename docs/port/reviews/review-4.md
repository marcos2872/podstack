# Ponytail review 4 — Rust + GPUI port

**Scope:** fixes for Audit 4 on branch `feat/rust-gpui-port`, diff `f15bbc1..ad24518`
(commits `f5a5749`, `11b388f`, `596d69c`, `a83d869`, `64509e8`, `5694d5a`, `0d07b25`,
`ad24518`). I read the audit Resolution, the validation log, the whole diff and the
connected code (`read_logs`, `validate_local_paths`, `check_allowed_host_path`,
compose engine `file` resolution, `Store::persist`/`commit_index`, `Manager::update/stop_vm/start`,
agent manifest helpers, GUI volume filter/view, i18n keys). Assumed load: one local user,
a handful of projects/VMs, logs that can be large.

**What this change does:** It closes Audit 4 items 1–11: isolates the MCP test context file,
resolves agent project update/uninstall through `installed.json`, keeps `--file` in
`compose.up` and resolves relative `file` against `projectPath`, truncates SSH/QEMU errors on
a UTF-8 char boundary, caps `system.logs`/report total size, treats unknown volume usage as
unknown in the GUI, restarts a running VM when metadata persist fails after a disk grow,
prints a real `ports` list in `machine port --dry-run`, adds the missing locale key, and
removes dead code. I confirmed these fixes work as described; the two findings below are what
the fixes still miss.

---

## Must fix

1. **Project `update`/`uninstall` follow one manifest entry and can wipe the wrong project**
   (`crates/podstack-agent/src/lib.rs:166-175, 881-892, 997-1010, 1101-1112`)
   - **What this is:** `installed.json` keeps one entry per client+scope, so one project entry
     per client. `install --project` replaces that entry with the current folder
     (`upsert_manifest` retains by `client`+`scope`). `update --project` and `uninstall --project`
     now use the entry's stored paths and never check whether the current folder is that project.
   - **Problem:** Install in project A, then install in project B (no `--update`): A's files stay,
     the manifest now points to B. Later, from A, `podstack agent uninstall claude-code --project`
     deletes `B/.mcp.json` and `B/.claude/skills/podstack`, leaves A's files in place, removes the
     manifest entry and, with no user-scope install, deletes the shared token while `A/.mcp.json`
     still points to it. Likewise `install --project --update` from A silently rewrites B instead
     of A. The new tests only cover a single project (plus a duplicated-entry error).
   - **Fix:** Select the project entry by `projectPath` matching the cwd (and fall back to the
     single entry only when cwd does not match any entry, keeping the "update from `$HOME`"
     behaviour), or store several project entries keyed by `projectPath`. If cwd has its own
     config for the client but the manifest points to another folder, refuse with a clear error.
     Add a test with two project installs and uninstall from the first one.
   - **If we skip it:** Cleaning up or refreshing from one project folder deletes or rewrites
     another project's agent files and can leave a dangling token reference.

## Should fix

2. **Failed restart after resize leaves a stale `running` state in the index**
   (`crates/podstack-machines/src/manager.rs:833-859, 1049-1077`)
   - **What this is:** When `store.persist` fails after a successful disk grow,
     `restart_vm_best_effort` sets `rollback.state = "error"` and tries `self.store.persist`
     again if `qemu::start` also fails. That second persist goes to the same broken store and is
     ignored.
   - **Problem:** Concrete: data dir read-only or `config.json` replaced (as in the new test), so
     `persist` fails; then the restart fails too (e.g. KVM busy or bad firmware path). Nothing
     updates the store index, which still holds the last good metadata (`running`), so
     `machines list/get` shows the VM running with no QEMU process. The next `machines start`
     fails first at `persist("starting")` with a store error, hiding the real start failure.
   - **Fix:** In the restart-failure branch of the resize rollback, also try
     `let _ = self.store.commit_index(None, rollback);` (the index write can succeed when the
     meta file write failed), keeping the existing manual-start message. A test where persist
     fails and the fake QEMU refuses to start can assert `state == "error"` when the index is
     writable.
   - **If we skip it:** After a double failure the UI reports a running VM that is dead, and the
     next start returns an unrelated metadata-write error.

## Checked and fine

- `every_tool_argv_reaches_real_cli_parser` now isolates `PODSTACK_CONTEXT_FILE` (tempdir +
  `EnvGuard`) and asserts the temp file got `linux`; it is the only test in that binary that
  runs the CLI runner, so the unlocked `set_var` does not race today.
- `validate_local_paths` resolves relative `file` against `projectPath`; `check_allowed_host_path`
  rejects `..`/outside roots, and `podstack-podman/src/compose.rs:314-330` resolves the same
  relative file against `project_dir`. MCP `compose.up` emits `--file` with `projectDir`; the CLI
  parser stores `projectPath = dirname(positional)` and keeps `--file`, so the pair is valid.
- UTF-8 truncation: `ssh::detail_text`, `qemu::start` and `qemu-img` all use `truncate_utf8`;
  no fixed byte slicing remains in `podstack-machines` or elsewhere in the touched crates.
- `read_logs` tracks JSON-escaped bytes on both the scan loop and the follow loop (both call
  `parse_and_push` with `used_bytes`), keeps the newest lines, sets `truncated`, caps at 4 MiB
  (half of the 8 MiB frame), and feeds `system.report`.
- Volumes: `parse_volume` derives `usage_known` from `usageKnown` or `links: null`; the Unused
  filter, "Sem uso" count, "Limpar sem uso…" button/count and inspector text all use
  `is_unused()`/`usage_known`; daemon emits `usageKnown: usage.is_some()`.
- `machine port add/rm --dry-run` fetches `machines.ports.list`, sends no `ports.set`, and emits
  `{id, ports}`; the handler test replays that shape into `machines.ports.set`.
- `Comando inválido: aspas ou escape sem fechamento` and `Uso desconhecido` exist in both
  locales; dead-code removals (`archive.rs`, `containers.rs`, `app.rs`, `manager.rs`) compile
  and keep behaviour (early return for Bool/Enum before building `value`).
- No new test depends on the real `HOME`, global cwd (restored + `ENV_LOCK`), or fixed TCP ports;
  fake QEMU processes were reported gone in the validation log.
- Docs (`api-rpc.md`, `12-cli.md`, audit Resolution, validation log) match the code; `ad24518`
  only adds the validation log, so the log's HEAD `0d07b25` covers the same code.

Verdict: fix 1 first; 2 is small and worth doing now.

Not checked: I did not run `cargo build`, `cargo test`, `clippy`, `cargo fmt`, or a live
daemon/GUI/MCP/Podman/QEMU session; I did not read all of `podstack-gui/src/app.rs` or every
test body outside the touched hunks.

---

## Resolution — Review 4

1. **FIXED (Must)** — `installed.json` agora suporta múltiplas entradas de projeto por
   cliente, chaveadas por `projectPath` canônico (`upsert_manifest` substitui só a entrada do
   mesmo projeto; `remove_manifest` remove só a entrada selecionada). `update --project` e
   `uninstall --project` selecionam a entrada pelo cwd canonicalizado: correspondência única
   opera apenas nela; cwd divergente, múltiplas entradas ambíguas ou duplicadas para o mesmo
   path falham com erro claro **antes** de qualquer efeito. `install --project` cria/atualiza
   a entrada do cwd sem apagar outros projetos; `uninstall` preserva o token compartilhado
   enquanto houver outro projeto ou instalação de usuário. Testes cobrem dois projetos com
   update/uninstall em cada um e de diretório externo (sem efeitos), update/uninstall fora do
   cwd, manifesto duplicado e caminhos fora do projeto.
2. **FIXED (Should)** — `persist_state_best_effort` tenta `store.persist` e, em falha (ex.:
   `config.json` como diretório), cai para `store.commit_index(None, meta)` para atualizar
   `machines.json`. É usado em `restart_vm_best_effort` (sucesso grava `running`; falha de
   firmware/mounts/start grava `error`) e em `persist_and_start_restart` (falha de persist ou
   start grava `error`). Assim, falha dupla de persist + restart após resize não deixa mais
   `running` stale no índice; restart bem-sucedido mantém `running` coerente com o processo.
   Teste com fake QEMU (persist falha + bad-qemu) verifica `machines.get` e `machines.json`
   em `error`, disco antigo e ausência de pidfile.
