# Review 3b — ponytail (audit 3 GUI fixes)

**Scope:** commits `853bbc7` (approval polling on all routes; inert SSH removal), `f5774aa` (policy after ACK, offline recovery, quote-aware command split, dead-code cleanup), plus docs/tests in `5cbfca3`/`e69cf69`.
**Load assumed:** one desktop user; RPC commands run concurrently in the GUI backend (one `tokio::spawn` per command).

What this change does: The GUI now polls `AgentsLoad` on every route so approvals are seen outside the Agents screen, removes the fake "SSH access" checkbox, applies policy only after a daemon reply, revalidates lists after going offline, splits the container command with quotes/escapes, and drops the global `dead_code` allow. It compiles with no warnings in `cargo check -p podstack-gui --all-targets`.

## Must fix

1. **Policy ACK denies approvals using the latest pending value, not the ACK's value** (`crates/podstack-gui/src/app.rs:L1035-L1039`, `L1574-L1584`, `L1661-L1681`, `crates/podstack-gui/src/backend/rpc.rs:L1559-L1580`)
   - **What this is:** `settings.set` commands run concurrently, but the GUI stores only one pending value per key and `Completed` carries only the key.
   - **Problem:** Click Ask then Read-only quickly. The pending map now holds `read-only`. If the first reply (for Ask) arrives first, `on_completed` reads `read-only`, calls it a read-only ACK, and denies/clears every pending approval before the actual read-only change is confirmed. On `ActionError`, the pending value is never removed, so a later success for that key uses the stale value too.
   - **Fix:** carry the submitted value (or a request id) in `Completed`, use that exact value for `ack_denies_pending_approvals`, and remove the pending entry on `ActionError`. Locking per key also stops concurrent sets.
   - **If we skip it:** A fast policy toggle can wrongly deny all waiting agent requests and removes their modal/cards.

2. **Offline recovery loop re-sends `ContainersList` for every successful response** (`crates/podstack-gui/src/app.rs:L1296-L1310`)
   - **What this is:** When a `Containers` event arrives while `daemon` is still `Offline`, the handler requests `recovery_commands(true)`, which contains `ContainersList`.
   - **Problem:** `ContainersList` is removed from `inflight` just before this. If daemon is back but `system.status` is slower than `containers.list` (e.g. Podman engine slow), each `Containers` reply starts another `ContainersList` immediately. This loops until `SystemStatus` answers, sending many requests.
   - **Fix:** In this branch request only `SystemStatus` (or clear/retry once with a recovery flag). Let `BackendEvent::System` request `recovery_commands(false)` after it marks the daemon online.
   - **If we skip it:** Recovery from a slow engine can hammer the daemon and CPU with back-to-back list calls.

3. **`shell_split` drops backslashes inside double quotes** (`crates/podstack-gui/src/backend/rpc.rs:L254-L260`)
   - **What this is:** Inside `"..."`, every `\x` becomes `x`.
   - **Problem:** `sh -c "printf 'a\nb'"` becomes argv `["sh", "-c", "printf 'anb'"]` instead of keeping `\n`; the container runs a different command. Shell double quotes only treat `\` specially before `"`, `\`, `$`, `` ` `` and newline. The new tests only cover `arg\"` and miss this case.
   - **Fix:** In the double-quote branch, unescape only those special next chars; otherwise push the `\` and the char unchanged. Add a test with `\n` inside double quotes.
   - **If we skip it:** Paths/scripts with backslashes inside quoted `sh -c` commands are silently altered.

## Should fix

4. **Approval errors clear all pending approvals and close the modal** (`crates/podstack-gui/src/backend/rpc.rs:L1650-L1681`, `crates/podstack-gui/src/app.rs:L1431-L1440`)
   - **What this is:** `AgentsLoad` runs every 5 s on all routes. If `agent.approvals.list` fails with a normal error (not offline/unavailable), it emits a toast and then still sends `BackendEvent::Agent` with `approvals: Vec::new()`.
   - **Problem:** One transient read error replaces the approval list with an empty list. `after_approvals_changed` closes the open approval dialog and removes cards, then the next poll reopens them. This is more visible now that polling runs on every screen.
   - **Fix:** Skip sending `BackendEvent::Agent` (or keep the previous approvals) when `agent.approvals.list` fails.
   - **If we skip it:** The approval dialog/cards flicker closed on every transient list error and focus jumps.

5. **A stale `ApprovalsLoad` reply can resurrect a decided approval and reopen its modal** (`crates/podstack-gui/src/app.rs:L1453-L1459`, `L1463-L1480`)
   - **What this is:** Every `ApprovalDecided` starts `ApprovalsLoad`; later, any `Approvals` event replaces the whole local list.
   - **Problem:** With approvals A and B, deny A (starts `ApprovalsLoad` returning `[B]`), then deny B before that reply arrives. B is removed locally, but the in-flight reply sets `self.approvals = [B]` and `reconcile_approval_dialog` opens B's destructive modal again. The same can happen with a slow `AgentsLoad` snapshot.
   - **Fix:** Keep a small set of recently decided ids and filter them out of list snapshots, or do not start `ApprovalsLoad` from `ApprovalDecided` and let the next poll/dedupe reconcile. At minimum ignore snapshots that contain locally decided ids.
   - **If we skip it:** A denied destructive request can pop back up and invite a second decision that will fail.

6. **Tests cover helpers, not the fixed flows** (`crates/podstack-gui/src/app.rs:L5563-L5680`, `crates/podstack-gui/src/backend/rpc.rs:L1952-L1988`, `crates/podstack-gui/src/views/settings_agents.rs:L649-L685`)
   - **What this is:** Offline recovery, policy ACK, and approvals are tested through pure functions (`recovery_commands`, `reconcile_approval_dialog`, `apply_policy_ack`) rather than `AppModel` event handling.
   - **Problem:** None of these tests would fail for findings 1, 2, 4, or 5: they never run `on_completed`, `on_backend_event`, concurrent pending values, or a stale list response. The shell-split test misses double-quote backslashes.
   - **Fix:** Add one state-level test that drives `AppModel` (or the event reducer) through offline → recovery without duplicate `ContainersList`, and one ACK test with two pending policy values/order. Add the `\n` quote test.
   - **If we skip it:** These races and the recovery loop can regress without CI noise.

Verdict: fix 1, 2, 3 and 5 first.
Lean: -4 lines possible by removing the `recovery_commands(true)` call from the offline `Containers` branch.
Not checked: live GUI/Wayland run; real daemon timing for concurrent `settings.set` and slow `system.status`.

## Resolution — Review 3

- **1 (Must) — FIXED.** `Completed` carrega `value: Option<Value>` com o valor exato confirmado por `settings.set`; `apply_settings_ack` usa esse valor (não o `pending_setting_values` mais recente) para decidir negar aprovações em `read-only`, e só remove o pendente quando o ACK corresponde. `ActionError` de `settings.set` (action `settings.set:<key>`) remove o pendente. Teste de fluxo com dois valores pendentes/ordem de ACK e rollback.
- **2 (Must) — FIXED.** `BackendEvent::Containers` com header ainda `Offline` passa a pedir somente `SystemStatus` (`offline_containers_recovery_commands`); `BackendEvent::System` marca online e só então chama `recovery_commands(false)`. Teste de estado garante ausência de `ContainersList` e deduplicação por `inflight` enquanto `SystemStatus` está em voo.
- **3 (Must) — FIXED.** `shell_split` em aspas duplas só trata `\` como escape antes de `"`, `\`, `$`, `` ` `` e newline; demais `\x` preservam a barra. Testes cobrem `\n` literal, `\"`, `\\`, `\$`, `` \` `` e caminho `path\to\file`.
- **4 (Should) — FIXED.** `BackendEvent::Agent.approvals` virou `Option<Vec<ApprovalVm>>`; erro transitório de `agent.approvals.list` emite `None` (evento não limpa aprovações nem fecha o modal, mostra erro/retry via toast/banner). `apply_agent_approvals` preserva lista/modal quando `None`.
- **5 (Should) — FIXED.** `AppModel.decided_approval_ids` registra decisões (decide/deny-all/timeout/ACK read-only/ApprovalDecided); `apply_approvals_snapshot` filtra snapshots atrasados (`Agent` e `Approvals`) por esse set e fecha o modal se o ID exibido sumiu. Testes cobrem snapshot antigo com A/B decididas sem ressuscitar modal.
- **6 (Should) — FIXED.** A lógica dos handlers foi extraída para reducers puros (`apply_settings_ack`, `remove_pending_setting_on_error`, `offline_containers_recovery_commands`, `apply_agent_approvals`, `apply_approvals_snapshot`) chamados pelos handlers reais, com testes de fluxo para ACK deny/rollback, recovery sem loop, erro/stale de approvals e shell_split com aspas duplas. (Sem `AppModel` completo nos testes porque `AppModel::new` exige `Window`/`Context` do GPUI; os testes exercitam exatamente as transições usadas pelos handlers.)
