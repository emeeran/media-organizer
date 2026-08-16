# Phase 2 Refactor Plan (dry run) — 2026-08-16

All changes behavior-preserving. Subagent findings verified by grep in the main
thread before inclusion; two claims rejected (see bottom).

## Unit A — mo-domain: dead duplicate function
- `crates/mo-domain/src/batch.rs:143-181` — **delete `execute_batch`** (non-atomic
  variant). Zero callers workspace-wide (only `execute_batch_atomic` is used, by
  `mo-runner/pipeline.rs:428`). The non-atomic variant silently *lacks* rollback —
  keeping it around is a footgun, deleting it removes ~40 lines.

## Unit B — mo-tools: dedupe helpers + dead code
- `epoch_to_iso` duplicated in `duplicates.rs:190` and `files_scans.rs:289` → one
  copy in `params.rs`, imported by both.
- `to_pathbufs` duplicated in `duplicates.rs:21` and `files_scans.rs:32` → same.
- `params.rs:53-62` — **delete `From<&DuplicateEntry> for FlatEntry`** (never called).
- `tool_id.rs:22` — **delete `VideoOptimizer` variant** (never implemented; descope
  recorded in ADR-11; keep a one-line comment noting the descope).
- `duplicates.rs` inline cancelled-error construction → use `files_scans`-style
  `cancelled_err()` helper (shared into `params.rs`).

## Unit C — src-tauri: dead fields + duplicated preview builder
- `tool_sessions.rs:30-31` — **delete `tool` field** from `ToolSession` (M7 shipped;
  never read; `#[allow(dead_code)]` masks it).
- `tool_sessions.rs:302-326` — `group_preview_of` is byte-identical in behavior to
  `mo_runner::pipeline::group_preview` → call the pipeline one, delete the copy.
- `settings.rs` `thumbnail_cache_dir` — **keep** (used at `lib.rs:32`); drop the
  stale `#[allow(dead_code)]` + "lands in M5" comment instead.

## Unit D — ui: dead code + duplication
- `api.ts` — **delete dead exports** `cancelRun` (no caller; `handleCancel` uses
  `discardRun`), `exifRemove`, `toolDiscard`. Keep the Rust commands themselves
  (exif_remove is a flagged FR-52 gap; tool_discard is wired in lib.rs).
- `components/results/HealthDashboard.tsx` — **move to trash2review** (never
  rendered; its CSS `.health-*` block in styles.css moves with it).
- `basename` ×5, `humanSize` ×3, `formatDate` ×3 duplicated across
  Convert/MovePlan/GroupGallery/Tools/report → one copy each in a tiny
  `ui/src/format.ts`, imported everywhere.
- `PathConfigPanel.tsx:85-108` — delete `dropTarget` state + `void` suppression lines.
- `App.tsx:174-177` — `referencePaths` memo (always-empty set): keep prop, inline
  `new Set()` at the call site? No — simpler: keep the memo but delete the comment
  noise around it. (Prop is part of GroupedResults contract for reference-folder
  support; empty until tool sessions populate it.)

## Unit E — stale comments (no code change)
- Milestone markers M3/M4/M5/M7 in comments (all shipped): rewrite to describe
  current behavior, not history.
- "port of backend/…" provenance comments: **keep** — they carry FR/§ traceability
  into the spec docs, which is this repo's explicit convention (CLAUDE.md).
- "instead of SSE" / "old fetch client" migration narration in api.ts/App.tsx:
  trim to present tense.

## Rejected subagent suggestions (with reasons)
1. "Inline `UndoStore` trait" — REJECTED: the trait's non-Sync bound is the load-
   bearing reason it exists (rusqlite guard interplay, undo.rs:10-26). Inlining to
   HistoryStore would reintroduce the Sync compile failure it was created to solve.
2. "Remove `thumbnail_cache_dir` field" — REJECTED: used in lib.rs:32.
3. "Remove exif_remove Rust command for having no UI caller" — REJECTED: implements
   FR-52; missing UI is a product gap → AUDIT.md, not deletion.
