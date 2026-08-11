from __future__ import annotations

import importlib
from typing import Any

from domain.model import ContentFingerprint, MediaKind, UnsupportedFormat


def _try_import(name: str) -> Any | None:
    try:
        # import_module returns the named submodule itself (e.g. PIL.Image),
        # unlike __import__ which returns the top-level package.
        return importlib.import_module(name)
    except Exception:  # pragma: no cover — depends on host wheels
        return None


class PillowFingerprinter:
    """Photo Fingerprinter using Pillow (§8.1.1). Raises UnsupportedFormat if absent."""

    def __init__(self) -> None:
        self._pil = _try_import("PIL.Image")
        if self._pil is None:
            self._pil = None

    def fingerprint(self, path: str, media_kind: MediaKind) -> ContentFingerprint:
        if self._pil is None:
            raise UnsupportedFormat("Pillow not installed; photo decode unavailable")
        Image = self._pil  # PIL.Image module
        with Image.open(path) as img:
            width, height = img.size
            gray = img.convert("L")
            small32 = gray.resize((32, 32))  # area-average
            small8 = gray.resize((8, 8))
            hist = gray.histogram()  # 256 bins
        pixels32 = list(small32.getdata())
        # DCT-based pHash: 32x32 → 8x8 low-freq, threshold at median.
        phash = self._dct_phash(pixels32)
        # aHash: 8x8 mean threshold.
        pixels8 = list(small8.getdata())
        avg = sum(pixels8) / 64.0
        ahash = 0
        for i, px in enumerate(pixels8):
            if px >= avg:
                ahash |= 1 << i
        # 64-bin L1-normalized luminance histogram.
        bucket = len(hist) / 64.0
        h64 = [0.0] * 64
        for i, v in enumerate(hist):
            h64[min(63, int(i // bucket))] += v
        total = sum(h64) or 1.0
        h64 = [v / total for v in h64]
        signature = f"ph:{phash};ah:{ahash};dim:{width}x{height};hist:{_short_hist(h64)}"
        return ContentFingerprint(
            signature=signature,
            media_kind=MediaKind.PHOTO,
            detail={"phash": phash, "ahash": ahash, "w": width, "h": height, "histogram": h64},
        )

    @staticmethod
    def _dct_phash(pixels: list[int]) -> int:
        # 32x32 DCT → keep top-left 8x8 → threshold at median.
        import math

        n = 32
        # Build 32x32 matrix of floats.
        matrix = [[float(pixels[r * n + c]) for c in range(n)] for r in range(n)]

        def dct_1d(vec: list[float]) -> list[float]:
            out = [0.0] * n
            for k in range(n):
                s = 0.0
                for t in range(n):
                    s += vec[t] * math.cos(math.pi * (2 * t + 1) * k / (2 * n))
                out[k] = s
            return out

        # DCT on rows then columns.
        rows = [dct_1d(matrix[r]) for r in range(n)]
        cols = [dct_1d([rows[r][c] for r in range(n)]) for c in range(n)]
        block = [[cols[c][r] for c in range(8)] for r in range(8)]
        flat = [block[r][c] for r in range(8) for c in range(8)]
        # Exclude DC term (index 0) from the median for stability.
        vals = sorted(flat[1:])
        median = vals[len(vals) // 2]
        phash = 0
        for i, v in enumerate(flat[1:]):
            if v > median:
                phash |= 1 << i
        return phash


class PyAVFingerprinter:
    """Video Fingerprinter using PyAV streaming keyframe decode (§8.1.2, NFR-9)."""

    def __init__(self, sample_count: int = 10) -> None:
        self._av = _try_import("av")
        self._sample_count = sample_count

    def fingerprint(self, path: str, media_kind: MediaKind) -> ContentFingerprint:
        av = self._av
        if av is None:
            raise UnsupportedFormat("PyAV not installed; video decode unavailable")
        container = av.open(path)
        try:
            stream = container.streams.video[0]
            duration = float(stream.duration * stream.time_base) if stream.duration else 0.0
            n = self._sample_count
            target_times = [i / n * duration for i in range(n)] if duration > 0 else [0.0] * n
            keyframes: list[int] = []
            color_hists: list[list[float]] = []
            seek_idx = 0
            for frame in container.decode(stream):
                t = frame.time or 0.0
                if seek_idx >= len(target_times):
                    break
                if t >= target_times[seek_idx]:
                    img = frame.to_image().convert("L")
                    small32 = img.resize((32, 32))
                    pixels32 = list(small32.getdata())
                    keyframes.append(PillowFingerprinter._dct_phash(pixels32))
                    color_hists.append(_color_hist(frame.to_image()))
                    seek_idx += 1
            while len(keyframes) < n:  # pad if too few frames decoded
                keyframes.append(0)
                color_hists.append([0.0] * 24)
            avg_color = [sum(col[i] for col in color_hists) / n for i in range(24)]
            signature = (
                f"vid:dur:{duration:.3f};n:{n};kf:{'-'.join(str(k) for k in keyframes)};"
                f"chist:{_short_hist(avg_color)}"
            )
            return ContentFingerprint(
                signature=signature,
                media_kind=MediaKind.VIDEO,
                detail={
                    "duration": duration,
                    "n": n,
                    "keyframes": keyframes,
                    "color_histogram": avg_color,
                },
            )
        finally:
            container.close()


def _color_hist(img: Any) -> list[float]:
    """8-bin-per-channel color histogram averaged across RGB (24 values)."""
    rgb = img.convert("RGB")
    bands = rgb.split()
    out: list[float] = []
    for band in bands:
        hist = band.histogram()  # 256 bins
        bucket = 256 / 8.0
        h8 = [0.0] * 8
        for i, v in enumerate(hist):
            h8[min(7, int(i // bucket))] += v
        total = sum(h8) or 1.0
        out.extend(v / total for v in h8)
    return out


def _short_hist(values: list[float]) -> str:
    return ",".join(f"{v:.4f}" for v in values)
