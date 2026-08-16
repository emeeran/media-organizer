# Blind Review (Phase 5) — verbatim, unedited

Dispatched context-blind: fresh subagent, sanitized prompt (ordinary cold
due-diligence framing, no mention of the pipeline/cleanup/audit). Its output
below is exactly as returned.

---

# Due-diligence review: media-organizer @ `cleanup/pipeline-2026-08-16`

**Bottom line:** the domain core (plan → validate → execute → history → undo) is genuinely well-designed and unit-tested, but the shell around it is where the bodies are buried. I found **two crash/deadlock bugs and one non-atomic undo path that their own audit missed**, plus a shipped-but-dead "crash resume" feature and a dead DB subsystem. The repo ships as v1.0.0 with a committed audit (`AUDIT.md`) that itself declares "Not ready" with unchecked blocker boxes — and that audit contains at least two factual errors. No CI. `main` is 10 commits behind and does not contain the product.

---

## Critical — new findings (not in their AUDIT.md)

**1. `tool_act_quarantine` deadlocks the entire app — guaranteed, on the normal path.**
`src-tauri/src/tool_sessions.rs:472` takes `state.store.lock()` (`let _guard = ...`), then at `:491-500` calls `state.with_store(...)`, which locks the **same** `std::sync::Mutex` again (`commands.rs:309-311`). `std::sync::Mutex` is not reentrant; I verified the primitive hangs (repro exited 124). Clicking "Quarantine selected" in any standalone tool tab hangs that IPC call forever — and since the mutex is never released, **every** store-touching command (undo, history, `get_run` DB fallback, presets) hangs too. App-wide freeze requiring kill. The quarantine button is the primary destructive action in the tools UI; it cannot ever have worked.

**2. `create_run` with empty `source_trees` panics — reachable from IPC.**
`src-tauri/src/commands.rs:68-71`: `validate_source_trees` iterates `config.source_trees` (empty → loop body never runs → `Ok`), then `destination_root.clone().unwrap_or_else(|| config.source_trees[0].clone())` indexes `[0]` → panic. AUDIT.md claims this is "currently unreachable" — wrong; validation never requires non-empty. The UI guards it (`ui/src/App.tsx:344`), but the IPC surface is the trust boundary per their own ADR-15; any webview JS (or a stale preset) crashes the process. Same unguarded index at `commands.rs:216` and `mo-runner/src/manager.rs:51`.

**3. Undo is not atomic — a mid-batch failure bricks the undo.**
`crates/mo-domain/src/undo.rs:63-101`: inverses are applied op-by-op with per-op validation. If op 7 of 10 fails, ops 10-8 are already moved back, the error returns, and the batch stays `executed`. Retry then fails immediately on op 10 with `ExternalModification`. No rollback, no per-op progress record. Forward execution has rollback (`batch.rs:181-193`); the safety net does not.

**4. Combined "Duplicates" tool can plan two moves for the same source.**
`src-tauri/src/tool_sessions.rs:193-204` and `commands.rs:140-177` concatenate exact + perceptual groups. A byte-identical pair is also a perceptual match → same file keeper in one group, dupe in another. `validate_batch` (`batch.rs:107`) never checks source uniqueness — only destination. The exclusion helpers exist and are dead code: `crates/mo-tools/src/duplicates.rs:158-172` (zero callers). Someone wrote the fix, never wired it.

**5. The path allowlist is lexical — `..` and symlinks walk straight through it.**
`crates/mo-domain/src/organize.rs:12-19` (`is_within`) is prefix-comparison, no canonicalization. `is_within("/root/../../etc/x", "/root")` → true. Two divergent copies of the empty-means-allow helper (`commands.rs:37-44`, `batch.rs:134-141`). The Settings UI says the opposite of the truth — `ui/src/components/Settings.tsx:103-104` renders "sources refused" when the code allows everything.

**6. "Convert & delete originals" never deletes originals.**
`ui/src/components/Convert.tsx:142-153` modal promises deletion; `ui/src/api.ts:154-158` never passes `delete_originals`, Rust default `false`. Also `Convert.tsx:58` says "PNG/HEIC → JPG" while `convert_preview` matches only `.png`.

**7. Crash-resume (#9) is theater: nothing ever writes a checkpoint.**
`pipeline::save_checkpoint` (`mo-runner/src/pipeline.rs:452-475`) has **zero production callers**. Yet `list_resumable`, `resume_run` (84 lines), checkpoint CRUD, and the resume banner UI all exist. Dead feature end-to-end.

## High

**8.** Store mutex held across entire runs (`commands.rs:96`→`:245`) — undo/history/presets frozen during scans. Same in `confirm_run:471`.
**9.** Allowlist bypass cluster confirmed still open (utilities `_state`, tool_scan, thumbnails).
**10.** Zero tests on the src-tauri command layer where bugs #1/#2/#4 live. No CI.
**11.** Mutex poisoning: 54 lock().unwrap() sites; one panic bricks all subsequent commands.

## Medium

**12.** `let _ =` on set_run_state/delete_checkpoint — preview persisted stale silently.
**13.** Cancellation detected via string matching ("cancelled" in message).
**14.** `health_check` duplicates broken-files list into "unreadable"; "scanned" sums findings, not files.
**15.** Three error contracts across sibling utilities (convert per-file, exif aborts-all, sanitize silent).
**16.** Dead subsystems: DB tool-sessions (~120 lines + 2 tables, unused — registry is in-memory), `SharedStore`, `media_items` table, `run_report`/`get_history_entry`/`undo_batch`-by-id unexposed.
**17.** `resume_run` snapshot never registered in RunManager → keeper overrides after resume fail.
**18.** Rollback best-effort failures unlogged.
**19.** CSP null; thumbnail cache-write failures silent.

## Seams

`_state` underscore params on security-relevant commands; abandoned reasoning in `files_scans.rs:371-376` ("No — instead…"); `commands.rs:145-147` (`let exact_count…; let _ = exact_count;`); duplicated JSX blocks `App.tsx:687-708` vs `:756-777`; `CLAUDE.md` describes the deleted Python stack; `src-tauri/Cargo.lock` stale duplicate; AUDIT.md references blind-review.md before it existed; AUDIT.md's ffmpeg-injection item is wrong (`-i` precedes the path — not injectable) and its "unreachable" claim is wrong.

## Solid

batch validation + collision grammar; undo safety checks; parameterized SQL + append-only trigger test; czkawka isolation + exact pin; detection corpus test; minimal IPC capabilities.
