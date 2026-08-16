# Production Readiness Audit — 2026-08-16

## Summary

**Not ready for adversarial deployment; ready for trusted-local use.** The core
safety pipeline (validate → execute with rollback → append-only history →
undo) is well-tested (66 tests) and the architecture is clean, but the path
allowlist that guards the destructive core is **not applied to most other
filesystem-touching commands**, there is **no CI**, and several operational
gaps (scheduler API with no runner, no graceful shutdown, silent error
swallowing) need closing before this ships to anyone other than the author.

## Blockers (must fix before prod)

- [x] `src-tauri/src/utilities.rs` — **allowlist bypass**: `convert_preview`, `convert_run`, `sanitize_preview`, `sanitize_run`, `empty_dirs_run`, `exif_remove` accept arbitrary paths from the webview with no `allowed_roots` check. Only `create_run` (`commands.rs:339`) validates. A compromised webview reads/writes anywhere the user can. — *Trust boundary violated; same class as ADR-15 was written to close.*
- [x] `src-tauri/src/tool_sessions.rs` — `tool_scan` validates non-empty dirs but **not against allowed_roots**: full-filesystem enumeration via any scan tool.
- [x] `src-tauri/src/commands.rs` (`get_thumbnail`) — arbitrary path read attempt; image-decode errors double as a file-existence oracle. Validate against allowlist.
- [x] No CI (fixed: `.github/workflows/ci.yml` —, no `.gitlab-ci.yml`) — nothing runs the 66-test suite on push/PR. Add a workflow running `make lint && make test`.

## High priority

- [ ] `src-tauri/src/settings.rs:38-44` + `commands.rs:37-40` — empty `MEDIA_ORG_ALLOWED_ROOTS` = allow everything, silently. Fail-secure default (deny) or at minimum log a loud warning at startup + document in README.
- [ ] `src-tauri/src/utilities.rs:241-260` — `get_schedule`/`put_schedule` persist config that **nothing executes**. Misleading API: either implement the runner (tokio interval submitting preview-only runs) or remove the commands + UI until real.
- [ ] `src-tauri/src/lib.rs:96` — `.run(|_,_| {})`: no shutdown handling. Long scans are OS-killed; tool-session threads orphaned. Acceptable for v1 (crash-resume checkpoints exist) but document it as accepted risk or wire `RunEvent::Exit`.
- [x] `src-tauri/src/tool_sessions.rs` — `members[0]` indexing panics on an empty selection group (selected_group is built from a filtered set — verify invariant or `.first()`).
- [x] `src-tauri/src/commands.rs` — `config.source_trees[0]` panics on empty input and **is reachable from IPC**: `validate_source_trees` loops over `source_trees` (empty loop = Ok) and never requires non-empty. Same unguarded index at `mo-runner/src/manager.rs:51`. Use `.first()` + reject empty in validation. *(Pipeline's original audit wrongly called this unreachable — corrected after blind review.)*
- [x] Test coverage cliff: **zero tests exercised the Tauri command layer** (31 commands) — the exact layer where the allowlist bypass lives.
- [ ] `src-tauri/src/thumbnail.rs:76-77` — cache write failures silently dropped (`let _ =`). Thumbnails silently degrade; log at warn.

## Medium / Low

- ~~MED ffmpeg arg injection~~ **RETRACTED** (blind review): `-i` immediately precedes the path in both invocations, so a leading-dash filename is consumed as `-i`'s value, not parsed as an option. Not injectable as written.
- [ ] MED Logging coverage: 4 `log::` calls total; scan failures, pipeline errors, command failures all unlogged. Add `log::error!` at command error returns.
- [ ] MED `crates/mo-runner/src/fs_gateway.rs:44` — `size()` returns 0 on metadata failure; flows into undo fingerprints. Low impact (path usually validated) but silent.
- [ ] MED Env vars (`MEDIA_ORG_DB`, `MEDIA_ORG_ALLOWED_ROOTS`, `MEDIA_ORG_THUMB_SIZE`) undocumented in README/CLAUDE.md.
- [ ] LOW Cache growth unbounded: thumbnails + czkawka cache dirs never pruned; `run_maintenance` prunes history only.
- [ ] LOW `tool_sessions.rs` clones full result vectors under lock (`:325`); fine at current scale, paginate server-side if scans hit 10⁵+ groups.
- [ ] LOW `crates/mo-store/src/migrate.rs:76,127` — `eprintln!`/`println!` in test-gated code only (verified); fine.

## Verified-secure (no action)

- SQL fully parameterized (`crates/mo-store/src/store.rs` — `params![]` throughout, no string-built SQL).
- No committed secrets; env use limited to paths/size.
- IPC capabilities minimal (`core:default` only); no fs/network plugin grants.
- `czkawka_core = "=12.0.1"` exact-pinned per ADR-12.

## Explicitly out of scope / accepted risk

- **fr-52 gap**: `exif_remove` command implements EXIF stripping but the sidebar's "Exif Remover" entry never calls it (no UI wiring). Feature is backend-complete, frontend-missing.
- **Undo-safety on sanitize/convert**: in-place renames and PNG→JPG conversions bypass the Operation-batch pipeline by design (same-directory renames, explicit `delete_originals` opt-in) — matches the Python-era contract; documented here rather than silently changed.
- **Silent `.ok()` on `app.emit`** (`run://progress` etc.): emitting to a dead webview is unrecoverable by design; ignoring is correct, listed only because the observability audit flagged it.

## Missed by pipeline, caught by blind review

Verified true against the code before logging (not averaged, not auto-trusted):

- [x] **BLOCKER `tool_sessions.rs:472→492`** — `tool_act_quarantine` takes the
  store Mutex, then `with_store` re-locks it: `std::sync::Mutex` is not
  reentrant → the Quarantine button deadlocks the whole app (all
  store-touching commands hang). Pipeline's correctness subagent reported a
  vague "potential deadlock pattern" and mislocated it; the blind review found
  the actual guaranteed one.
- [x] **BLOCKER undo not atomic** (`mo-domain/src/undo.rs`) — a mid-batch
  failure leaves earlier inverses applied and the batch still `executed`;
  retry then bricks with `ExternalModification`. Forward execution rolls back;
  the safety net doesn't. Pipeline missed this entirely.
- [x] **HIGH double-move from concatenated groups** — exact + perceptual stages can
  both claim one file; `validate_batch` checks destination uniqueness but never
  source uniqueness. The fix (`exact_group_paths`/`remaining_items` in
  `mo-tools/src/duplicates.rs:158-172`) exists as dead code — written, never
  wired.
- [x] **HIGH allowlist is lexical** (`organize.rs` — `is_within` is prefix
  comparison; `..` escapes it. Compounding: `Settings.tsx:103-104` tells users
  an empty allowlist "refuses sources" when the code allows everything.
- **HIGH dead crash-resume feature** — `save_checkpoint` has zero production
  callers, yet resume UI/IPC/DB surface all ship.
- [x] **MED stale `src-tauri/Cargo.lock`** — removed.
- Pipeline's audit also contained two factual errors (the two retractions
  above). Both surfaced only under the sanitized pass.

## Honest limit

The blind reviewer runs on the same underlying model as the pipeline; a
sanitized dispatch removes self-grading and framing bias but not model blind
spots. For a genuinely independent signal, paste samples of the finished code
into a brand-new session (fresh conversation, ideally different reviewer) and
ask the same cold-review question.

## Out-of-band note

Phase 5's blind review is saved verbatim at `.pipeline/blind-review.md`.


## Fix log (post-audit, blind-review order)

Applied 2026-08-16 on `cleanup/pipeline-2026-08-16`, in the blind review's
suggested order. Tests 66 → 77.

1. **Quarantine deadlock** — outer store lock dropped; structural regression
   test asserts the command body never locks the store directly.
2. **Atomic undo** — failed undo re-applies forward moves for inverses already
   taken; fail→rollback→retry test.
3. **IPC panics + double-move** — empty source_trees rejected at validation;
   all `[0]` indexing → `first()`; perceptual groups trimmed against
   exact-group claims (both detection sites); `validate_batch` rejects
   duplicate sources.
4. **Allowlist** — `is_within` canonicalizes (+ rejects `..` lexically);
   `ensure_allowed` applied to all 6 utility commands, tool_scan,
   health_check, empty_dirs_preview, get_thumbnail; startup warning when
   empty; Settings text corrected.
5. **CI + tests** — `.github/workflows/ci.yml` (clippy -D warnings, fmt
   --check, cargo test, tsc, vite build); `src-tauri/tests/command_layer.rs`
   (8 tests on the layer where bugs 1-3 lived).

Still open: scheduler-runner-or-remove, graceful shutdown, store-lock scope
during long scans, mutex poisoning, logging coverage, Convert.tsx
delete-originals wiring, dead checkpoint feature (see unchecked items above).
