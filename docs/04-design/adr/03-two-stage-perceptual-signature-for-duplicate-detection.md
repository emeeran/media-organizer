# ADR 03: Two-stage perceptual signature for duplicate detection

- **Status:** Extended by ADR 12 (czkawka_core engine; corpus-calibrated mapping)
- **Date:** 2026-08-12
- **Resolves deferred item:** Q1 / Q11 — Concrete detection signature
- **Requirements:** FR-8, FR-9, FR-10, FR-11, NFR-1, NFR-2, NFR-9

## Context

This is the **core algorithmic decision** of the product. Assumption A1 defines a Duplicate
as *content-equivalent* files: resaves and re-encodes (same pixels/frames, different bytes)
**are** duplicates; crops, edits, and burst shots are **not**. The dominant quality attribute
is precision (NFR-1 ≥ 99.9%, with **zero** false positives on the crops/edits/bursts subset) —
quarantining a unique memory is the most severe defect class. Recall must still reach ≥ 95%
so that byte-different resaves/re-encodes are caught (NFR-2).

These two goals are in tension: a method strict enough to reject crops/edits/bursts must still
tolerate lossless-to-lossy re-encoding and container changes (`.mp4` → `.mkv`, FR-10 AC). A
single similarity measure cannot cleanly separate "same content, different bytes" from
"similar content, genuinely different."

**Decision drivers:**

- FR-8 AC1/AC2/AC3 (re-saves = dup; crop/edit = not; burst = not).
- FR-10 (media-kind-aware: videos compared on keyframe/container signatures, not bytes).
- NFR-1 vs NFR-2 (precision must dominate recall; the conjunction must be conservative).
- NFR-9 (video decode must stream; signatures must be computable one frame at a time).

## Decision

Use a **two-stage perceptual matcher** with an explicit, conservative conjunction, computed
behind the `Fingerprinter` port (NFR-13). Two items are duplicates **iff all** gates pass.

**Photo signature** (per SPEC §8.1.1), computed from a streaming-decoded 32×32 grayscale
thumbnail: a DCT `phash`, an 8×8 `ahash`, a 64-bin L1-normalized luminance histogram, and
exact decoded `(width, height)`.

- *Stage 1 (candidate):* **exact same dimensions** AND `Hamming(phash) ≤ 6`.
- *Stage 2 (confirm):* `Hamming(ahash) ≤ 2` AND `histogram correlation ≥ 0.98`.

**Video signature** (per SPEC §8.1.2): container `duration`, and an ordered vector of `phash`es
from N=10 evenly-spaced keyframes (streamed via PyAV, ADR 10), plus a coarse per-frame color
histogram.

- *Stage 1 (candidate):* `|Δduration| / max(duration) ≤ 0.02` AND same N.
- *Stage 2 (confirm):* ≥ 90% of temporally-aligned keyframes match (`Hamming ≤ 6`), AND
  keyframe color-histogram correlation ≥ 0.95.

Cross-kind (photo vs video) comparison is never attempted (FR-10). Group formation buckets by
`(media_kind, signature)`; members are sorted by path before election/labeling so the result is
order-independent and deterministic (FR-11, NFR-4).

**Why the conjunction is conservative (NFR-1):** a candidate that passes Stage 1 but fails
Stage 2 is **not** flagged. Exact-dimension gating rejects crops at Stage 1; histogram/aHash
shifts reject edits and the fine pixel-structure differences of burst shots at Stage 2; while
resaves/re-encodes preserve dimensions, pHash, aHash, and histograms, so genuine duplicates
survive both stages (NFR-2). All six thresholds are config (SPEC §4.2/§10) and calibrated
against the reference corpus (SPEC §11).

## Consequences

**Positive:**

- Precision and recall targets become independently tunable: Stage 1 controls recall (what gets
  considered), Stage 2 enforces precision (what gets confirmed). The all-gates conjunction makes
  the matcher biased toward *not* flagging — exactly the NFR-1 posture.
- Perceptual (not cryptographic) hashing catches the byte-different duplicates that motivate the
  product (FR-8 AC1, FR-10).
- Bounded, frame-at-a-time computation keeps peak RSS independent of file size (NFR-9, ADR 10).
- Deterministic sorting → byte-identical plans for identical inputs (NFR-4).

**Negative:**

- O(n²) pairwise comparison within a bucket is bounded only by grouping on signature first;
  very large identical-signature buckets could be slow. Mitigated by the exact-dimension gate
  and histogram pre-bucketing; library scale is bounded by NFR-8.
- Thresholds are empirical; precision/recall depend on the reference corpus (SPEC §11). The
  defaults are *calibrated*, not guessed, but corpus drift could shift either metric.
- pHash/aHash can miss duplicates that have been heavily re-encoded with resolution change
  (recall risk) — accepted because precision dominates, and such cases are out of A1's "same
  pixels/frames" scope.

**Risks & mitigations:**

- *False positives* → conservative conjunction + exact-dimension gate + zero-FP test on the
  crops/edits/bursts subset (NFR-1 AC).
- *Tuning drift* → thresholds surfaced as config; `make perf-precision` regression harness
  (SPEC §11).

## Alternatives Considered

### Option A — Cryptographic / byte hash only (SHA of file content)
Exact byte-equality.

- **Pros:** Zero false positives; trivial; very fast.
- **Cons:** Fails NFR-2 entirely — re-saves and re-encodes (the entire point of A1) change bytes
  and would be missed. **Rejected** (violates FR-8 AC1).

### Option B — Single perceptual hash (pHash alone)
One pHash distance threshold.

- **Pros:** Simplest perceptual method; fast.
- **Cons:** Cannot separate crops/edits/bursts from re-saves reliably with one signal → either
  poor precision or poor recall. Burst shots and mild edits often fall within a pHash distance
  that also admits resaves, so NFR-1 (zero FPs on near-misses) is not achievable. **Rejected.**

### Option C — Learned embedding similarity (e.g. CLIP / image-vector nearest-neighbour)
Embed media into a vector space and use cosine similarity with a threshold.

- **Pros:** Strong "looks alike" signal; can generalize.
- **Cons:** Contradicts the requirement: equivalence is **content-equivalence** (A1), explicitly
  *not* soft visual similarity (REQUIREMENTS §6 negative requirement). Embeddings would flag
  burst shots and similar-but-distinct scenes — the precise failure mode NFR-1 forbids. Also adds
  a large model dependency (bytes on disk, CPU/GPU, egress risk for NFR-7). **Rejected.**

### Option D — Full decode + pixel/frame diff
Decode entire files and compare raw pixels/frames.

- **Pros:** Highest fidelity.
- **Cons:** Violates NFR-9 (whole-file buffering for multi-GB videos) and NFR-8 (too slow at
  10 k-item scale). **Rejected.**

## Compliance trace

FR-8 (duplicate definition via content-equivalence), FR-9 (group formation ≥ 2), FR-10
(media-kind-aware video signature), FR-11 (deterministic detection), NFR-1 (precision ≥ 99.9%,
zero FPs on near-misses), NFR-2 (recall ≥ 95%), NFR-9 (streaming, bounded RSS). Implemented in
SPEC §8.1, §11.
