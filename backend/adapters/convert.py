"""PNG → JPG converter (Pillow-backed).

Destructive by design (the original PNG is deleted after the JPG is written and
verified non-empty), so callers MUST present a clear warning — there is no undo
for deletion (the app's undo only reverses moves). Per-file ordering guarantees
a failed encode leaves the PNG untouched.
"""

from __future__ import annotations

import os
from pathlib import Path

from adapters.fingerprint import _try_import
from domain.disposition import _norm_key, _split_name
from domain.model import UnsupportedFormat


class PngToJpgConverter:
    """Convert one PNG file to a JPG beside it, then remove the PNG.

    - quality 90, RGB conversion, EXIF bytes carried over when present
    - never overwrites: an existing/target-hogging JPG name gets " (2)" suffixes
      (case-folded comparison — SMB-safe)
    - the PNG is deleted only after the JPG exists and is non-empty
    """

    def __init__(self, quality: int = 90) -> None:
        self._quality = quality
        self._image = _try_import("PIL.Image")
        self._reserved: set[str] = set()  # names issued by THIS converter batch

    @property
    def available(self) -> bool:
        return self._image is not None

    def _unique_jpg_path(self, png: Path) -> Path:
        stem, _ = _split_name(png.name)
        # Case-insensitive view of the folder (SMB-safe): on a case-insensitive
        # FS, "a.jpg" and "A.JPG" are the same file. A real listing is the only
        # reliable check across both FS kinds.
        try:
            taken = {_norm_key(p) for p in os.listdir(png.parent)}  # bare names
        except OSError:  # pragma: no cover — unreadable dir falls back to exists()
            taken = set()
        candidate = png.with_name(f"{stem}.jpg")
        c = 2
        while (
            candidate.exists()
            or _norm_key(candidate.name) in taken  # compare bare name to bare names
            or _norm_key(candidate.name) in self._reserved
        ):
            candidate = png.with_name(f"{stem} ({c}).jpg")
            c += 1
        self._reserved.add(_norm_key(candidate.name))
        return candidate

    def convert(self, path: str) -> str:
        """Convert ``path`` (a .png) → sibling .jpg; returns the JPG path.

        Raises UnsupportedFormat when Pillow is missing; re-raises decode/encode
        errors (the PNG is untouched in that case).
        """
        if self._image is None:
            raise UnsupportedFormat("Pillow not installed; PNG→JPG conversion unavailable")
        Image = self._image
        png = Path(path).expanduser().resolve()
        if png.suffix.lower() != ".png":
            raise UnsupportedFormat(f"not a PNG: {png.name}")

        jpg_path = self._unique_jpg_path(png)
        exif_bytes = None
        with Image.open(png) as img:
            img.load()
            exif_bytes = img.info.get("exif")
            rgb = img.convert("RGB")
            params: dict = {"format": "JPEG", "quality": self._quality}
            if exif_bytes:
                params["exif"] = exif_bytes
            rgb.save(jpg_path, **params)

        # Verify before deleting the original — a failed/empty write keeps the PNG.
        if not jpg_path.exists() or jpg_path.stat().st_size == 0:  # pragma: no cover
            raise RuntimeError(f"JPG write failed for {png.name}")
        os.remove(png)
        return str(jpg_path)


class HeicToJpgConverter(PngToJpgConverter):
    """HEIC/HEIF → JPG — same safety shape as the PNG converter (#3).

    Registers the pillow_heif opener once so Pillow can decode .heic/.heif;
    EXIF carried over; original deleted only after a verified write.
    """

    _heif_registered = False

    def __init__(self, quality: int = 90) -> None:
        super().__init__(quality)
        if not HeicToJpgConverter._heif_registered:
            pillow_heif = _try_import("pillow_heif")
            if pillow_heif is not None:
                pillow_heif.register_heif_opener()
            HeicToJpgConverter._heif_registered = True
        self._heif = _try_import("pillow_heif")

    def convert(self, path: str) -> str:
        if self._image is None or self._heif is None:
            raise UnsupportedFormat(
                "Pillow/pillow_heif not installed; HEIC→JPG conversion unavailable"
            )
        src = Path(path).expanduser().resolve()
        if src.suffix.lower() not in (".heic", ".heif"):
            raise UnsupportedFormat(f"not a HEIC/HEIF: {src.name}")

        jpg_path = self._unique_jpg_path(src)
        with self._image.open(src) as img:
            img.load()
            exif_bytes = img.info.get("exif")
            rgb = img.convert("RGB")
            params: dict = {"format": "JPEG", "quality": self._quality}
            if exif_bytes:
                params["exif"] = exif_bytes
            rgb.save(jpg_path, **params)

        if not jpg_path.exists() or jpg_path.stat().st_size == 0:  # pragma: no cover
            raise RuntimeError(f"JPG write failed for {src.name}")
        os.remove(src)
        return str(jpg_path)
