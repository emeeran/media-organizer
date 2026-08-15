# ADR 14: Rust media decode stack

- **Status:** Accepted
- **Date:** 2026-08-16
- **Supersedes:** ADR 10 (Python-wheel media stack, no external binary)

## Context

Python used Pillow + pillow-heif + rawpy + PyAV. Rust equivalents differ in
coverage; czkawka_core already drags in the best-in-class decoders as
dependencies, so we inherit most of the stack for free.

## Decision

| Concern | Crate | Notes |
|---|---|---|
| EXIF/GPS | `kamadak-exif` | pure Rust; JPEG/TIFF (HEIF when enabled) |
| Images | `image` 0.25 | decode/resize/PNG→JPG converter |
| RAW | `rawler` (via czkawka dep) | CR2/NEF/ARW/DNG/RW2 — no C library |
| HEIC | czkawka feature `heif` → `libheif-rs` | **release builds only**; dev degrades to metadata-only + placeholder, file listed in `skipped` (FR-6) — never a crash |
| Geocoding | `reverse_geocoder` | same GeoNames cities dataset, offline (CQ1) |
| Video thumbnails | `ffmpeg-sidecar` | spawns system ffmpeg; optional at runtime (placeholder when absent); deb declares `Depends: ffmpeg` |
| Video similarity | none needed | czkawka 12 is pure Rust (ADR-12) |

## Consequences

- ffmpeg is an optional runtime dep for thumbnails only — not bundled, no 60 MB
  in the installer.
- HEIC decode requires `libheif-dev` at build time, hence the release-only gate.
- PNG `eXIf` chunk carry-over in the converter is descoped (rare); HEIC→JPG
  carries EXIF.
