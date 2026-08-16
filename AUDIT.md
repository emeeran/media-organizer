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

- [ ] `src-tauri/src/utilities.rs:14-197` — **allowlist bypass**: `convert_preview`, `convert_run`, `sanitize_preview`, `sanitize_run`, `empty_dirs_run`, `exif_remove` accept arbitrary paths from the webview with no `allowed_roots` check. Only `create_run` (`commands.rs:339`) validates. A compromised webview reads/writes anywhere the user can. — *Trust boundary violated; same class as ADR-15 was written to close.*
- [ ] `src-tauri/src/tool_sessions.rs:112-118` — `tool_scan` validates non-empty dirs but **not against allowed_roots**: full-filesystem enumeration via any scan tool.
- [ ] `src-tauri/src/commands.rs:844` (`get_thumbnail`) — arbitrary path read attempt; image-decode errors double as a file-existence oracle. Validate against allowlist.
- [ ] No CI (verified: no `.github/`, no `.gitlab-ci.yml`) — nothing runs the 66-test suite on push/PR. Add a workflow running `make lint && make test`.

## High priority

- [ ] `src-tauri/src/settings.rs:38-44` + `commands.rs:37-40` — empty `MEDIA_ORG_ALLOWED_ROOTS` = allow everything, silently. Fail-secure default (deny) or at minimum log a loud warning at startup + document in README.
- [ ] `src-tauri/src/utilities.rs:241-260` — `get_schedule`/`put_schedule` persist config that **nothing executes**. Misleading API: either implement the runner (tokio interval submitting preview-only runs) or remove the commands + UI until real.
- [ ] `src-tauri/src/lib.rs:96` — `.run(|_,_| {})`: no shutdown handling. Long scans are OS-killed; tool-session threads orphaned. Acceptable for v1 (crash-resume checkpoints exist) but document it as accepted risk or wire `RunEvent::Exit`.
- [ ] `src-tauri/src/tool_sessions.rs:461` — `members[0]` indexing panics on an empty selection group (selected_group is built from a filtered set — verify invariant or `.first()`).
- [ ] `src-tauri/src/commands.rs:71` — `config.source_trees[0]` panics if empty; `validate_source_trees` returns first so it's currently unreachable, but the indexing is one refactor away from a panic. Use `.first()`.
- [ ] Test coverage cliff: the domain/store/tools layers are tested; **zero tests exercise the Tauri command layer** (31 commands) — the exact layer where the allowlist bypass lives.
- [ ] `src-tauri/src/thumbnail.rs:76-77` — cache write failures silently dropped (`let _ =`). Thumbnails silently degrade; log at warn.

## Medium / Low

- [ ] MED `src-tauri/src/thumbnail.rs:100,112` — ffmpeg arg injection: filenames starting with `-` are parsed as options. Prefix paths with `./` or pass `-i` before the path explicitly.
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

## Out-of-band note

Phase 5's blind review (`blind-review.md`) may flag items this audit missed;
see its "Missed by pipeline" section after reconciliation.
