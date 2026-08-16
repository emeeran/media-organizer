# ADR 12: czkawka_core as the scanning/detection engine

- **Status:** Accepted
- **Date:** 2026-08-16
- **Extends:** ADR 03 (two-stage perceptual signature)
- **Requirements:** FR-8..11, FR-42..44

## Context

The legacy detector (MD5 exact dupes; two-stage DCT-pHash + aHash + histogram for
photos; keyframe-pHash for videos) works but is single-digit-threads Python and
re-fingerprints everything on every run. czkawka is the reference open-source
duplicate finder: blake3 + 4KB prehash + on-disk cache, rayon-parallel, perceptual
image hashing, and 12 additional filesystem hygiene tools.

## Decision

- Depend on **`czkawka_core = "=12.0.1"`** (exact pin; 11→12 restructured the API
  and 11.x drags gstreamer/ffmpeg via `vid_dup_finder_lib`). MSRV 1.94.1 —
  `rust-toolchain.toml` enforces the floor.
- **License boundary:** czkawka_core is MIT. Krokiet (the Slint GUI) is GPL-3.0 —
  we replicate its UX *concepts* (tool sidebar, three path lists, grouped colored
  results, selection-rules entry bar) with original code, assets, and markup.
  Zero GPL code or assets enter this repository.
- `mo-tools` is the **only** crate that sees czkawka types. Results are converted
  to our `DuplicateGroupPreview` model (groups re-sorted by first-member path —
  czkawka iteration order is not contractual; NFR-4 determinism is ours).
- **Sensitivity mapping** (documented behavior change): `Balanced-Strict →
  Similarity::VeryHigh`, `Balanced → High`, `Balanced-Loose → Medium`; acceptance
  is corpus precision/recall (NFR-1/NFR-2), not signature equivalence with the
  legacy matcher.
- czkawka 12 detects similar videos by **audio fingerprint** (pure Rust:
  symphonia + rusty-chromaprint). Silent/altered-audio videos may be missed; the
  detection stage stays pluggable (`mo-runner`) for an ffmpeg frame-hash fallback.

## Consequences

- Exact dupe detection gains a persistent hash cache — re-scans of unchanged
  libraries skip hashing entirely (the biggest practical speedup).
- Reference folders arrive as a first-class concept (protect the originals tree).
- The legacy `detector.py`/`fingerprint.py` retire at cutover.
