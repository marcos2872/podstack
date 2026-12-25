# Ponytail review 2b — machines / GUI / agent doctor

What this change does: It hardens the machine cache lock and ports flow, moves machine RPC work off the caller thread, pins and verifies cloud image size/checksum, and rolls back failed restarts/resizes. It also aligns GUI parsers for inspect/logs/stats/networks/volumes/snapshots, validates volume mounts, clears the pull dialog on error, returns exit 1 from `agent doctor` when unhealthy, and removes dead GUI code.

## Must fix

1. **Stale image lock recovery can delete a fresh lock** (`crates/podstack-machines/src/distro.rs:411-486`)
   - **What this is:** When the image lock exists, `LockGuard::acquire_with_timeout` calls `lock_is_stale` and then unconditionally removes the lock file before retrying `create_new`.
   - **Problem:** Two waiters can both see the same stale lock. A removes it and creates a fresh lock; B then removes A's fresh lock (it already passed the stale check) and creates its own. Both now believe they hold the lock and both run `curl`/write the same `.part` and target. Also, any non-empty unparsable lock content is treated as stale immediately (`lock_is_stale` returns `true` before checking age), so a lock caught mid-write can be deleted at age 0.
   - **Fix:** Use `flock(LOCK_EX | LOCK_NB)` on the lock file (kernel releases it automatically when the holder dies) instead of PID/timestamp unlink heuristics. If keeping unlink, only remove when the file still has the exact stale inode/content observed, and never treat malformed content as stale before the grace period.
   - **If we skip it:** Two downloads can corrupt/overwrite the same cached image, and a fresh lock can be stolen during normal concurrent starts.

## Should fix

2. **A panic in a machine job hangs the RPC forever** (`crates/podstack-machines/src/lib.rs:158-216`)
   - **What this is:** `spawn_machine_blocking` runs `job()` on a new thread and stores `Ok(value)` in shared state, waking the future after it returns.
   - **Problem:** If `job()` panics (for example an `unwrap` on poisoned state or a bug in dispatch), the thread unwinds before storing a result or waking the waker. `BlockingJoin::poll` stays `Pending` forever, so the RPC request never completes and returns no error.
   - **Fix:** Wrap the job in `std::panic::catch_unwind(AssertUnwindSafe(job))` and store `Err("panic: ...")` on unwind, then wake; or use a drop guard in the thread that writes an error and wakes on unwind.
   - **If we skip it:** Any panic in a machine operation turns into a stuck request and a leaked task instead of an error.

3. **Non-GUI tests leave orphan `fake-qemu` processes** (`crates/podstack-machines/src/lib.rs:1278-1326`)
   - **What this is:** `setup_fakes` writes `fake-qemu`/`fake-virtiofsd` scripts and returns `FakeSetup { root: TempDir, data_dir, .. }` with no `Drop`.
   - **Problem:** Tests such as `gui_contract_machine_create_update_and_ports_with_fakes` (`lib.rs:2071`) and `concurrent_create_serializes_names_and_ports_and_reconcile_is_idempotent` (`lib.rs:2500`) create running VMs; when the test ends the `TempDir` is removed but the detached Python `fake-qemu` process keeps running. The validation run observed 3 live `python3 /tmp/.tmp*/bin/fake-qemu` processes (PIDs 351490, 351500, 351643) after the suite.
   - **Fix:** Add `impl Drop for FakeSetup` that reads `self.data_dir/*/qemu.pid` (and virtiofs pid files) and sends `SIGTERM`, then `SIGKILL` after a short wait. `FakeSetup` is declared before the service, so `Drop` runs after the service and before `root` is removed.
   - **If we skip it:** Every test run leaks detached VM processes in `/tmp`, and CI/dev machines accumulate them.

4. **GUI volume validation rejects valid file bind mounts and `/` target that the engine accepts** (`crates/podstack-gui/src/validation.rs:179-213` vs `crates/podstack-podman/src/containers.rs:357-401`)
   - **What this is:** `parse_volume_spec` requires the source to be an existing directory (`is_dir`) and rejects destination `/`.
   - **Problem:** The engine's `parse_mounts` only requires the source to be absolute, traversal-free and to exist (`Path::exists()`), so binding a file like `/etc/hosts:/etc/hosts` works via `podman`/daemon but the GUI form rejects it as `VolumeInvalid`. The engine also accepts destination `/` while the GUI rejects it.
   - **Fix:** Match the engine: use `.exists()` for the source and drop the GUI-only `target == "/"` rejection (or tighten the engine too and update docs/tests together).
   - **If we skip it:** Users cannot create file bind mounts from the GUI even though the backend accepts them.

5. **Volume validation test depends on the real `$HOME/src`** (`crates/podstack-gui/src/validation.rs:449`)
   - **What this is:** The test asserts `validate_volume_spec("~/src:/src:ro")` is `Err(VolumeInvalid)`.
   - **Problem:** `parse_volume_spec` expands `~` against the process `HOME` and accepts the path if the directory exists. On a developer machine where `~/src` exists, this assertion fails even though the code is correct.
   - **Fix:** Use a guaranteed-missing path such as `~/podstack-missing-<pid>` or set a temporary `HOME` for the test (and restore it) before calling `parse_volume_spec`.
   - **If we skip it:** The test suite is flaky and fails on common dev layouts.

6. **`is_cached` reports tampered cache files as valid** (`crates/podstack-machines/src/distro.rs:159-207`)
   - **What this is:** `is_cached` only checks file size and that the sidecar strings match the catalog checksum/algorithm/size.
   - **Problem:** The file contents are never hashed. Overwriting a cached image with same-size garbage while keeping the sidecar makes `machines.distros` return `cached: true`; only `ensure` later rehashes and re-downloads. The docs/commit describe cache verification, but the listing path trusts metadata only.
   - **Fix:** Hash the file in `is_cached` (or store the verified file digest + mtime/size in the sidecar and rehash when metadata changes).
   - **If we skip it:** The GUI shows an image as cached when it is corrupt, and the user only discovers it on create (slow re-download/failure).

7. **`ports.set` restarts with mutated metadata after a persist error and hides restart failure** (`crates/podstack-machines/src/manager.rs:1384-1420`)
   - **What this is:** After `stop_vm`, the revalidation block assigns `meta.ports = next` and persists; on persist error it sets `change_error` but keeps going to `persist_and_start_restart(&mut meta.clone())`.
   - **Problem:** If the first persist fails and the restart's persist succeeds, the new ports are saved and the VM restarts while the API returns the first error. If `ensure_ports_available` fails and the restart also fails, `change_error` is already set, so the restart error is discarded and the caller only sees the port conflict while the VM is left in `state:"error"`.
   - **Fix:** Persist into a cloned/updated meta and only assign on success; restore the old ports before any restart after failure. If a restart is needed to recover from a validation failure, merge both errors (or return the restart error) when restart fails.
   - **If we skip it:** Callers get an error for an operation that partially succeeded, or never learn that the VM failed to restart.

## Nice to have

8. **Doctor computes/serializes the report more than needed** (`crates/podstack/src/main.rs:150-173`)
   - **What this is:** The JSON branch serializes `doctor_report()`, re-parses the string to read `ok`, and the non-JSON branch falls through to `podstack_agent::doctor()`, which calls `doctor_report()` again.
   - **Problem:** In text mode the report is built twice (binary checks, manifest/config reads) and the JSON branch does a pointless round-trip.
   - **Fix:** Call `let report = podstack_agent::doctor_report();` once, print `serde_json::to_string_pretty(&report)` or the text rendering, then branch on `report["ok"]`.
   - **If we skip it:** Minor wasted work and extra lines; behavior is still correct.

Verdict: fix 1 and 3 first.
Lean: -8 lines possible.
Not checked: pinned upstream image checksums/sizes were not validated against the network; tests, `clippy`, and GUI smoke were not run in this review (read-only review of commits `4b21046`, `6de5bf4`, `bbadb8c`, `8245c0a`, `26db9ad` on HEAD `346fc0c`).

## Resolution — Review 2 (2c-3)

Status dos 8 itens na branch `feat/rust-gpui-port`. Sem WONTFIX.

| # | Status | Rationale |
|---|---|---|
| 1 Must | FIXED | `bf20d31` + teste 2c-3 — lock de imagem via `flock(LOCK_EX\|LOCK_NB)` no mesmo inode, sem unlink nem heurística de PID; lock antigo/truncado não é removido e waiters concorrentes são mutuamente exclusivos. Teste de corrida parte de conteúdo de lock obsoleto com 4 threads e garante que só um detém por vez. |
| 2 Should | FIXED | `bf20d31` — `catch_unwind(AssertUnwindSafe(job))` em `spawn_machine_blocking` converte panic em erro e sempre acorda o `Waker`; teste de job que panica devolve erro sem ficar `Pending`. |
| 3 Should | FIXED | `bf20d31` + ajuste 2c-3 — `Drop` de `FakeSetup` lê pidfiles de `data_dir/*/*.pid` e também varre `/proc` por processos `fake-qemu`/`fake-virtiofsd` sob o tempdir do teste (cobre pidfile removido ou mount em diretório externo), validando cmdline, `SIGTERM`, espera e `SIGKILL`. Teste novo mata fake sem pidfile no data_dir; suíte completa verificada sem leftovers `pgrep -af fake-qemu`. |
| 4 Should | FIXED | `27365dd` + teste 2c-3 — `parse_volume_spec` aceita origem arquivo ou diretório existente e destino `/` como `parse_mounts`; teste novo no engine cobre diretório, arquivo, `/` como origem/destino, e rejeição de inexistente/relativo/volume nomeado/`..`. |
| 5 Should | FIXED | `27365dd` + ajuste 2c-3 — teste usa caminho inexistente dentro do tempdir da fixture, sem `~/src` nem leitura de `HOME`. |
| 6 Should | FIXED | `bf20d31` — `is_cached` exige sidecar válido + tamanho e re-hasheia checksum sempre que `mtimeNs` diverge do verificado; teste adultera cache com mesmo tamanho e confirma `cached:false` e recriação no `ensure`. |
| 7 Should | FIXED | `bf20d31` — `ports.set` persiste candidato e só troca `meta` em sucesso; falha mantém portas antigas e reinicia com elas, e erro de restart é mesclado/exposto ao chamador; teste força falha de persistência + restart e valida portas antigas e mensagem. |
| 8 Nice | FIXED | `8db4558` — `agent doctor` chama `doctor_report()` uma vez e reutiliza em JSON/texto via `doctor_with_report`; testes de saída e exit code 0/1. |
