VERDICT: PASS

# Spec Review — Media Organizer (SPEC.md vs REQUIREMENTS.md)

**Reviewer:** Senior Spec Reviewer (pipeline gatekeeper)
**Date:** 2026-08-11
**Artifacts:** `docs/02-spec/SPEC.md` cross-checked against `docs/01-requirements/REQUIREMENTS.md`
**Review type:** Re-review. A prior gatekeeper pass (same date) returned **FAIL** on five
blocking issues (B1–B5) and five non-blocking observations (N1–N5). This pass verifies those
issues are resolved and re-runs the completeness / consistency / feasibility / security checks
from scratch.

---

## Summary

The spec is **approved**. Every prior blocking issue has been concretely resolved (evidence
cited per item below), every prior non-blocking observation has been addressed, and a fresh
independent review confirms the document is complete, internally consistent in its core logic,
feasible, and security-sound. The remaining items found in this pass are minor and
non-blocking — they are recommendations for the implementer, not gates.

The spec traces **all 39 FRs and all 15 NFRs** (§14), closes **all eight** REQUIREMENTS §8
deferred items with concrete, non-placeholder decisions (§1.1), operationalizes **A1–A15**,
and enforces every REQUIREMENTS §6 negative requirement (§13). The dominant precision/safety
attribute is honored throughout: preview → confirm → atomic-execute → reversible-undo, with
no side effects before confirmation.

---

## Prior Blocking Issues — Resolution Verified

### B1 — §8.2 `Original`/`MostRecent` tie-break contradiction → RESOLVED

The earlier contradiction (prose inserting **size** as a second-level tie-break, conflicting
with the table and FR-13 AC2) is gone. §8.2 now states one and only one chain and explicitly
disowns the offending term: *"`size` is **not** a tie-break for `Original`/`MostRecent` — it
has no basis in FR-13/14/16; the table and this prose state one and only one chain."* The chain
is now: capture date (`Original` = earliest / `MostRecent` = latest) → mtime fallback when
capture date is absent (A2/A3, **FR-13 AC2**) → lexicographic path ascending (FR-16). Table and
prose agree. Verified consistent with FR-13/14/16 and A2/A3.

### B2 — §14 coverage matrix mis-citations → RESOLVED

All four rows are repointed to their actual locations and re-verified against each section's
stated scope:

| Row | Now cites | Verified |
| --- | --------- | -------- |
| FR-1 | §9 step 1 (Scan recursive walk) | ✓ §9 step 1 is "Scan (FR-1/2/3/4/5/6)" |
| FR-2 | §9 step 1 (format admission) | ✓ |
| FR-6 | §4.4 `SkippedItem`, §5.6, §9 | ✓ |
| NFR-14 | §9 / §12 (non-aborting) | ✓ |

Spot-checks of the remaining 50 rows found no further scope-mismatch.

### B3 — Security: loopback binding → RESOLVED

§2.1 now **mandates** loopback-only binding as a hard requirement, not a default:
"*the service binds **loopback exclusively** — `127.0.0.1` and/or `[::1]` … This is a mandate,
not a default to be overridden.*" §12 reiterates that loopback binding **is** the access-control
boundary (there is no auth layer) and explicitly accepts local-path disclosure in payloads under
that binding. The mutating endpoint is confined to `POST /runs/{id}/confirm` behind
`ALLOWED_ROOTS`. The deployment posture of a destructive, path-disclosing service is no longer
ambiguous.

### B4 — Media-decode stack feasibility → RESOLVED

§8.1.5 now names the full decode stack as `uv`-managed wheels — Pillow (jpg/png/webp),
pillow-heif (HEIC, default), rawpy (RAW, opt-in), PyAV (video, streaming) — with a streaming
contract tying it to NFR-9 (≤ one decoded frame + thumbnails resident) and cross-OS wheel
availability for NFR-11. It explicitly supersedes the earlier "e.g. `ffmpeg`" wording in §8.1.2
("video decode uses **PyAV** (`av`), not a spawned `ffmpeg` subprocess"). Missing-wheel hosts
degrade to `unsupported`/skip (FR-6, NFR-14). NFR-9's attainability is now verifiable from the
spec.

### B5 — Undo source-path reoccupation → RESOLVED

§8.6 adds an explicit undo-time guard: before inverting a MOVE, the gateway asserts the original
`source` path is **still empty**; if occupied, undo is refused with `code: source_path_occupied`,
the destination is left intact, and no `undo_events` row is appended. The API surfaces this as a
documented `409` on `POST /undo/last` and `POST /undo/{batch_id}` (§5.8/§5.9). This closes the
NFR-3 reversibility gap without overwriting a file the tool did not create.

---

## Prior Non-blocking Observations — Addressed

- **N1** (Stage-2 thresholds not tunable): `photo_ahash_threshold`, `photo_histogram_correlation`,
  and `video_color_histogram_correlation` are now in `RunConfig` (§4.2) and Settings (§10), so §11
  calibration can tune the full matcher for NFR-1/NFR-2.
- **N2** (`confirming` missing from lifecycle): the §2.3 diagram now shows
  `confirming → executing → executed`, matching `RunState`.
- **N3** (symlink handling): §9 step 1 now dereferences symlinks via `Path.resolve()`, skips
  escape-the-root targets as `unsupported`, and bounds symlink loops via tracked real paths
  (NFR-14).
- **N4** (`DELETE /runs/{run_id}` trace): now traced under FR-30 in the §14 matrix.
- **N5** (exact-dimension gate vs recall): §11 reference corpus subset (a) is scoped to
  *dimension-preserving* resaves/re-encodes, so the Stage-1 gate admits them and NFR-2 recall is
  demonstrably met.

---

## Independent Checks (this pass)

### Completeness — PASS
All FR-1…FR-39 and NFR-1…NFR-15 map to ≥ 1 implementing section (§14), verified against section
scopes. No requirement is unaddressed. All eight REQUIREMENTS §8 deferred items close in §1.1;
A1–A15 are operationalized; all six §6 negative requirements are enforced in §13.

### Consistency with requirements (FR/NFR IDs) — PASS
Core algorithms cite their driving FR/NFR at each decision point. Spot-verifications of the
load-bearing ACs all hold:
- FR-24 AC1 (group c/a/b, a=Keeper → b=`dupe-1`, c=`dupe-2`): §8.4 step 1 sorts non-keepers by
  path ascending from 1 — matches.
- FR-18 AC (2026-03-15, default granularity → `2026/2026-03/`): §8.3 `ByDate` month bucket —
  matches.
- FR-22/26 ACs (` (2)` disambiguation, ` dupe-{n}` label): §8.4 step 3/5 grammar — matches.
- FR-30 AC (snapshot diff identical after preview): §5.2/§8.6 enforce zero mutation pre-confirm.
- FR-31/FR-29/FR-32/FR-37 (confirm→atomic-execute→append-only history): §5.5/§7.2/§8.5/§8.6 —
  consistent, including the `tr_no_update_operations` trigger and append-only `undo_events` ledger.

### Feasibility — PASS
The two-stage, conjunction-based matcher (§8.1) is a defensible high-precision design aligned
with NFR-1's "when in doubt, do not flag"; the exact-dimension Stage-1 gate is consistent with
A1 ("same pixels/frames"). Streaming PyAV decode makes the NFR-9 RSS bound (≤ 512 MiB over ≥ 2
GiB videos, §11) achievable. Provisional NFR-8 (10 k items ≤ 10 min) and NFR-1/NFR-2 (≥ 99.9 %
precision, ≥ 95 % recall) are made testable via the §11 reference machine/corpus and
`make perf-*` harnesses with calibrated, config-surfaced tunables.

### Security — PASS
Loopback-only binding (§2.1/§12) is the access-control boundary for a destructive service;
`ALLOWED_ROOTS` fail-closed (default `[]`) gates both `source_tree` and computed destinations
(§10/§12); no egress (offline geocoder, §6/§8.3/§12); no secrets in code (§12); atomic execute
with inverse rollback and FR-35 fingerprint + `source_path_occupied` undo-safety guards (§8.5/§8.6).

---

## Non-blocking Observations (recommendations for the implementer; do not gate)

- **O1 — Two stale cross-references in the §1.1 decision table.** The CQ1 row cites "§8.4" but
  the offline-geocoder decision lives in §8.3 (and the `Geocoder` port §6); the FR-22/26
  collision-token row cites "§8.2, §8.5" but the grammar is specified in §8.4 step 3/5. Substance
  is correct elsewhere — fix the pointers for audit cleanliness.
- **O2 — Compact OpenAPI block (§5.12)** renders `/runs/{run_id}` twice (GET and DELETE as
  separate keys). Illustrative only — §5.3/§5.7 specify each operation clearly — but a single
  path key with both verbs would be valid OpenAPI 3.1.
- **O3 — Mixed-metadata keeper election edge case.** §8.2's mtime-fallback phrasing ("when
  capture date is absent **for the members under comparison**") leaves the mixed case (some
  members have a capture date, some do not) implicit. No AC exercises it and NFR-4 determinism is
  unaffected (any fixed rule is deterministic), but stating the rule (e.g. absent-capture-date
  members sort last, then by mtime) would remove all doubt.
- **O4 — NFR-8 parallelism strategy.** §9 models a Run as a single `asyncio.Task`; CPU-bound
  fingerprinting of 10 000 items (with video frame decode) likely needs a process pool to meet
  the 10-minute provisional target. Not forbidden by the spec — worth one sentence in §9/§11.
- **O5 — Offline geocoder dataset provenance.** §6/§8.3 commit to a bundled cities dataset behind
  the `Geocoder` port but do not name the dataset or its license. Acceptable to defer to the
  adapter/ADR; flag it as an implementation task.
- **O6 — Cross-run concurrency.** The spec is silent on two concurrent Runs over overlapping
  trees. Global LIFO (§7.2 `batches.seq`) is correct across runs; cross-run FS contention is an
  edge case for a local single-user tool but worth a one-line note.

---

## Conclusion

All five prior blocking issues (B1–B5) are resolved with verifiable fixes, all prior
non-blocking observations (N1–N5) are addressed, and an independent re-review finds the spec
complete, consistent, feasible, and secure. The residual O1–O6 items are minor and non-blocking.

**The gate is cleared.** Proceed to `make code` and `make tests`. The implementer is encouraged
to pick up O1–O6 opportunistically; none of them require re-running `make review`.
