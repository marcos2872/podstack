# Ponytail review 3a — fixes of Audit 3 (daemon/CLI/MCP/podman/agent)

**Scope:** commits `d6fad66`, `a135241`, `e3de002`, `ee34e96`, `c8e194c`, `410e00f`, `ba7fdc7`, `2da7e44`, `fae4710` on `feat/rust-gpui-port` (HEAD `384366f`), plus `docs/port/audits/audit-3.md` resolution. Load assumed: one Linux user with GUI, daemon, CLI and MCP sessions on the same UID; audit log can exceed 10,000 entries.

What this change does: It fixes the Audit 3 list across the Rust port: full-history streaming audit query/export, `start:false`/`--no-start`, real `agent --update`, user/project scope checks in `agent status`/`doctor`, explicit `--raw` rejection, a `--max-output` cap, MCP client label and subprocess timeout, JSON-escape log budget, flake fix and env-test locking.

## Must fix

1. **JSONL result loses `type`/`seq`/`ts` at small `--max-output` caps** (`crates/podstack-cli/src/output.rs:666`, helper `495-542`)
   - **What this is:** JSONL success output truncates the result envelope with `truncate_envelope`. When the cap is below the canonical envelope, that helper returns a minimal object like `{"ok":true,"truncated":true}`.
   - **Problem:** The diff removed the block that re-added `type:"result"`, `seq`, `ts` and `ok` after truncation. Concrete: `podstack --jsonl --max-output 50 container ls` writes only `{"ok":true,"truncated":true}`. A JSONL consumer waiting for a line with `type:"result"` never finds it, while exit code is 0. The new test only checks that each line is valid JSON, so it passes.
   - **Fix:** Keep the fixed JSONL fields when shrinking (prefix/envelope) or return a clear error when the cap cannot fit a valid result line. Add a test asserting `type=="result"`, `seq` and `ts` at cap 50.
   - **If we skip it:** The cap path silently breaks the JSONL stream contract for consumers.

2. **`--max-output` is ignored on error output** (`crates/podstack-cli/src/output.rs:730-757`)
   - **What this is:** `emit_error` writes the full JSON/JSONL error envelope to stdout and never reads `globals.max_output`. Only `emit_success` applies the cap.
   - **Problem:** `docs/port/12-cli.md:57,94-97` promises total stdout <= BYTES. Concrete: daemon offline (`container ls --json --max-output 50`) or `--raw` rejected with `--json --max-output 50` prints the full error envelope (hundreds of bytes), over the cap.
   - **Fix:** Pass the error envelope/line through the same truncation helper (using a minimal error envelope that fits), and add a test for the error path with a small cap.
   - **If we skip it:** Callers that allocate a buffer from `--max-output` still overflow on errors.

## Should fix

3. **`agent --update` accepts the shared token as proof of the requested scope** (`crates/podstack-agent/src/lib.rs:885-890`)
   - **What this is:** For `--update`, the check is `manifest_for(&manifest, client, scope).is_some()`; if false, it still proceeds when `token_file.exists()`.
   - **Problem:** The token file is shared by user and project installs (the same fact Audit 3 used for `status`/`doctor`). Concrete: install with `podstack agent install claude-code --project` in `~/proj`, then from HOME run `podstack agent install claude-code --update` (default user scope). The manifest has no user entry, but the shared token exists, so update writes `~/.claude.json`, the user skill and a user manifest entry instead of failing "not installed".
   - **Fix:** Require a manifest (or config entry) for the requested scope in the update check; do not use the shared token as evidence. Add a test with project-only install and a user-scope update that must fail.
   - **If we skip it:** `--update` silently installs into the wrong scope and writes to HOME.

4. **`doctor`/`status` still validate project files against the current directory, not the installed project** (`crates/podstack-agent/src/lib.rs:1011-1017`, `1233-1255`)
   - **What this is:** The manifest lookup finds a `scope=project` entry globally, but paths come from `config_target(spec, true)` and `skill_target(spec, true)`, which resolve relative to the process cwd.
   - **Problem:** Concrete: install healthy with `--project` in `~/proj`, then run `podstack agent doctor --json` from HOME. The project manifest entry exists, so doctor checks `~/.mcp.json` and `~/.claude/skills/podstack`, reports config/skill warnings and exits 1; `agent status` reports `configDrift:true` and `skillPresent:false`. The new test always runs inside the project cwd (`crates/podstack-agent/tests/agent.rs:676`).
   - **Fix:** Store the project path in the manifest entry and resolve project paths from it, or skip project verification when cwd is not the installed project. Add a test running `status`/`doctor` from another directory.
   - **If we skip it:** Healthy project installs still fail `doctor` whenever the user runs it outside the project folder.

5. **Audit export tests do not cover CSV, file mode `0600`, or malformed/partial lines** (`crates/podstack-daemon/tests/agent.rs:1490-1567`, `crates/podstack-daemon/src/admin.rs:437-556`)
   - **What this is:** The new export path streams JSON and CSV into a temporary file created with `0600`, then renames it. Streaming skips lines that fail JSON parsing (same as cache parsing).
   - **Problem:** The test exports only JSON and never checks the file permissions or CSV output. A regression in `write_audit_csv_row`, CSV escaping, or the `0600` chmod/rename would pass all tests. Malformed/partial final lines are also untested for query/export.
   - **Fix:** Assert the exported file mode (`mode & 0o777 == 0o600`), export CSV and check header plus row count/values, and add a malformed/partial-line case.
   - **If we skip it:** The security-sensitive mode and half of the new streaming format are untested.

6. **New MCP env tests leak global env vars on panic** (`crates/podstack-mcp/tests/server.rs:360-417`, `420-512`)
   - **What this is:** Both added tests save env vars in a `Vec` and restore them in a loop at the end of the test body.
   - **Problem:** If an assertion fails before the loop, restoration never runs (`ENV_LOCK` is a tokio mutex and does not poison). Concrete: `subprocess_timeout_override_and_client_label_env` fails on a slow machine, leaving `PODSTACK_MCP_BIN` pointing to a deleted temp script and `PODSTACK_MCP_SUBPROCESS_TIMEOUT=1`; later subprocess tests in the same binary fail for the wrong reason.
   - **Fix:** Reuse a small RAII guard like `EnvGuard` from `crates/podstack-cli/tests/cli.rs`, restoring in `Drop`.
   - **If we skip it:** One flaky assertion turns into cascading failures in unrelated tests.

## Nice to have

7. **Empty `--client` falls back to an inherited `PODSTACK_MCP_CLIENT` label** (`crates/podstack-mcp/src/exec.rs:73,201-205,257-263`)
   - **What this is:** In-process and subprocess modes set `PODSTACK_MCP_CLIENT` only when `ctx.client` is non-empty. The subprocess allowlist also inherits `PODSTACK_MCP_CLIENT` from the parent process.
   - **Problem:** Concrete: `PODSTACK_MCP_CLIENT=old podstack mcp serve --client ""` sends `old` in `agent.hello`/`_meta`/audit while `server/discover._meta.client` is empty. Authorization is unaffected (token still decides), only audit identity disagrees.
   - **Fix:** Always overwrite the child env key (remove it when `ctx.client` is empty) or reject an empty `--client`.
   - **If we skip it:** One edge-case invocation writes the wrong client label into audit records.

Verdict: fix 1 and 2 first.
Not checked: I did not run `cargo build`/`cargo test`/`clippy` or a live daemon/MCP session, did not read the GUI diff (out of scope) or all test bodies, and reviewed `fae4710` only through the commit summary and audit resolution.

## Resolution — Review 3

- **1 (Must) — FIXED.** `truncate_jsonl_result` preserva `api/type/seq/ts/ok` e reduz só `data/meta` (`data.preview` em bytes UTF-8 válidos) até um mínimo estrutural (`truncated:true`). Como a linha mínima com `ts` RFC3339 tem ~92 bytes, caps como 50 não cabem: nesse caso o CLI segue a alternativa pedida na review ("clear error"), sai 2 com mensagem em stderr e stdout vazio (≤ cap). Testes cobrem cap 50 (erro claro) e caps 100/1KiB com `type=result`, `seq`, `ts`, `ok`, `truncated` e UTF-8.
- **2 (Must) — FIXED.** `emit_error` aplica `--max-output` em `--json` e `--jsonl` (`truncate_error_envelope`/`truncate_jsonl_error_line`), preservando `api/ok/error.code/error.message` quando cabem, descartando `details` primeiro e marcando `truncated:true`; `fallback_globals` agora faz prescan de `--max-output` para cobrir erros de parsing (ex.: `--raw`). Testes em cap 50/200/220 garantem `stdout.len() <= cap` e JSON válido.
- **3 (Should) — FIXED.** `--update` exige manifesto ou config do escopo pedido (`manifest_for`/`config_contains_entry`), sem aceitar o token compartilhado como prova. Teste instala só em projeto, falha update user sem escrever no HOME e confirma update project.
- **4 (Should) — FIXED.** Instalações de projeto gravam `projectPath` no manifesto; `status`/`doctor` resolvem config/skill pelos `paths` do manifesto (não pelo cwd) e não geram warnings de projeto quando nenhum projeto está instalado. Teste roda `status`/`doctor` de outro diretório e verifica caminhos reais e ausência de warnings falsos.
- **5 (Should) — FIXED.** Novo teste de integração cobre export CSV (header, linhas, escaping de vírgula/aspas), modo `0600` em JSON e CSV, e linha malformada/parcial ignorada por `audit.query` e `audit.export` (JSON e CSV). Código de streaming já se comportava corretamente; sem mudança de produção.
- **6 (Should) — FIXED.** `tests/server.rs` usa `EnvGuard` com `Drop` (restaura mesmo em panic) nos três testes que alteram env; os loops manuais de restauração foram removidos.
- **7 (Nice) — FIXED.** `--client` vazio/whitespace normaliza para `unknown` no binário e o `ExecContext` sempre sobrescreve/remove `PODSTACK_MCP_CLIENT` (in-process via `remove_var`, subprocess via `env_remove`). Testes cobrem vazio/whitespace com env herdado e cliente explícito sobrescrevendo.
