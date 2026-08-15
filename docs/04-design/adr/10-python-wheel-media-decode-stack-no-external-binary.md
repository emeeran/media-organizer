# ADR 10: Python-wheel media decode stack (streaming, no external binary)

- **Status:** Superseded by ADR 14 (Rust decode stack)
- **Date:** 2026-08-12
- **Resolves deferred item:** Media-decode dependency strategy (supports Q1/Q11; NFR-9/NFR-11)
- **Requirements:** FR-3, FR-6, FR-8, FR-10, NFR-9, NFR-11, NFR-14

## Context

Detection and metadata extraction require decoding photos and videos (ADR 03). Two non-functional
requirements tightly constrain *how* that decode happens:

- **NFR-9 (memory boundedness):** processing a multi-GB video must not raise peak RSS with file
  size — whole-file buffering is forbidden. Decode must be frame-at-a-time streaming.
- **NFR-11 (portability):** the tool must run on Linux, macOS, and Windows with OS-agnostic path
  handling. Any dependency that needs a separately-installed system binary breaks "just works"
  installs on one or more OSes.

Historically the obvious tool for video is `ffmpeg`, but invoking it means either spawning a
subprocess (opaque memory behavior, parsing overhead) or assuming a system-installed binary
(portability hazard). The same problem applies to HEIF (libheif) and RAW (LibRaw).

**Decision drivers:**

- NFR-9 (bounded RSS via streaming) and NFR-11 (cross-OS wheels).
- FR-3 (the supported-format set), FR-10 (video keyframe/container signatures).
- NFR-14 (a missing decoder must not abort the Run — it is reported and skipped).
- NFR-13 (decoders sit behind ports, never in the domain).

## Decision

Use a **`uv`-managed Python-wheel decode stack** — every decoder ships as a wheel that bundles
its native libraries, so **no external system binary is required** for default operation:

| Format family | Decoder | Package | Bundled native lib |
| ------------- | ------- | ------- | ------------------ |
| jpg/png/webp | Pillow | `pillow` | — |
| heic | pillow-heif | `pillow-heif` | libheif (in wheel) |
| RAW (cr2/nef/arw/dng/rw2) | rawpy | `rawpy` *(opt-in)* | LibRaw (in wheel) |
| video (mp4/mov/mkv/avi/m4v/webm) | PyAV | `av` | FFmpeg libs (in wheel) |

**Streaming is mandated, not optional.** Video decode uses **PyAV's** `av.container` frame
iterators — not a spawned `ffmpeg` subprocess — yielding decoded frames one at a time. The
fingerprinter holds at most one decoded frame plus its 32×32/8×8 thumbnails, so peak RSS is
bounded by a fixed per-frame working set independent of file size (NFR-9 AC). This explicitly
*supersedes* any "e.g. `ffmpeg`" phrasing: the decode stack stays entirely inside the
`uv`-managed Python environment on all three OSes (NFR-11).

RAW is **opt-in** (`include_raw`, default off — A12) because LibRaw is heavy and most users do
not need it. If a host lacks a compatible wheel for any optional decoder, that format is
reported as `unsupported` and skipped (FR-6, NFR-14) — the Run never aborts. All decoders live
behind the `Fingerprinter` / `MetadataReader` ports (ADR 07), keeping the domain pure.

## Consequences

**Positive:**

- "Just works" on Linux/macOS/Windows via `uv` — no `brew install ffmpeg`, no system libheif
  (NFR-11). This is the single biggest installability win.
- Frame-at-a-time streaming satisfies NFR-9 verifiably (peak RSS ≤ 512 MiB on the largest
  reference video, SPEC §11).
- Missing-decoder-as-skip (FR-6/NFR-14) means a wheel gap on an unusual platform degrades
  gracefully instead of crashing.
- Wheels are isolated behind ports, so a decoder swap (e.g. a different RAW backend) is local.

**Negative:**

- Wheel size: `av`/`rawpy`/`pillow-heif` pull in bundled native libs (tens of MB each), and
  platform wheels may lag upstream releases or be absent on niche platforms (then that format is
  skipped per above).
- Slightly less control than a hand-tuned `ffmpeg` invocation; acceptable since we only need
  keyframe thumbnails + metadata, not transcoding (out of scope — REQUIREMENTS §6).
- Bundled libs mean security fixes require a wheel bump rather than a system-package update.

**Risks & mitigations:**

- *Missing wheel on a host* → graceful skip (FR-6/NFR-14), never an abort; documented as the
  supported-platform behavior.
- *Memory regression* → NFR-9 is a measured target with an RSS-sampling harness (SPEC §11).
- *Decoder CVEs* → tracked as dependencies via `uv`; `uv sync`/lockfile keeps them pinned and
  updatable.

## Alternatives Considered

### Option A — Spawn `ffmpeg` as a subprocess
Shell out to a system or bundled `ffmpeg` binary for video.

- **Pros:** Mature; full control of decode options.
- **Cons:** Requires `ffmpeg` present on PATH (NFR-11 portability hazard on Windows especially);
  subprocess + stdout/pipe parsing overhead; harder to bound/stream memory cleanly; opaque errors.
  **Rejected** in favor of PyAV (which is FFmpeg, but as a wheel with a Python streaming API).

### Option B — System-installed native libraries (apt/brew libheif, LibRaw, ffmpeg)
Assume OS package managers provide the native libs and bind to them.

- **Pros:** Smaller wheels; reuses system packages.
- **Cons:** Breaks "just works" cross-OS installs (NFR-11); three different install stories per
  OS; version skew between system lib and Python binding. **Rejected.**

### Option C — Cloud / remote decode API
Upload media (or send paths) to a decode service.

- **Cons:** Directly violates NFR-7 (content leaves the machine) and NFR-6 (offline), and pays
  upload bandwidth for multi-GB videos (NFR-9/8). **Rejected.**

### Option D — Decode whole files into memory
Buffer each file fully before hashing.

- **Cons:** Violates NFR-9 for multi-GB videos (peak RSS grows with file size). **Rejected.**

## Compliance trace

FR-3 (supported-format set via configurable decoders), FR-6/NFR-14 (missing decoder → skip, not
abort), FR-8/FR-10 (decode to compute perceptual signatures), NFR-9 (streaming, bounded RSS),
NFR-11 (cross-OS wheels, no external binary), NFR-13 (decoders behind ports). Implemented in
SPEC §8.1.5, §6, §11.
