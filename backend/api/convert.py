"""PNG → JPG conversion endpoints.

- POST /convert/preview: list convertible PNGs under a source tree (no effects)
- POST /convert/run: convert + delete originals (DESTRUCTIVE, not undoable)

Both enforce ALLOWED_ROOTS on every path. Conversion is synchronous; per-file
errors are reported inline and never abort the batch.
"""

from __future__ import annotations

from pathlib import Path
from typing import Any

from fastapi import APIRouter
from pydantic import BaseModel, Field

from adapters.convert import HeicToJpgConverter, PngToJpgConverter
from domain.batch import _under_allowed_root
from domain.model import PathNotAllowed
from infra.runtime import _STATE

router = APIRouter()


class ConvertPreviewBody(BaseModel):
    source_tree: str = Field(description="Absolute folder to scan for PNGs.")


class ConvertRunBody(BaseModel):
    paths: list[str] = Field(min_length=1, description="Absolute PNG paths to convert.")
    quality: int = Field(default=90, ge=10, le=100)


def _allowlist_ok(resolved: Path) -> bool:
    settings: Any = _STATE["settings"]
    if not settings.allowed_roots:
        return True  # dev mode (tests): allowlist not configured
    return _under_allowed_root(resolved, Path(settings.allowed_roots[0]), settings.allowed_roots)


@router.post("/convert/preview", tags=["convert"])
def convert_preview(body: ConvertPreviewBody) -> dict:
    """List every .png under ``source_tree`` (recursive). Zero side effects."""
    settings: Any = _STATE["settings"]
    src = Path(body.source_tree).expanduser().resolve()
    fallback = Path(settings.allowed_roots[0]) if settings.allowed_roots else src
    if not _under_allowed_root(src, fallback, settings.allowed_roots):
        raise PathNotAllowed(
            "source outside ALLOWED_ROOTS", details={"source_tree": body.source_tree}
        )
    if not src.is_dir():
        raise PathNotAllowed(
            "source_tree is not a directory", details={"source_tree": body.source_tree}
        )

    pngs = {str(p) for pattern in ("*.png", "*.PNG") for p in src.rglob(pattern) if p.is_file()}
    heics = {
        str(p)
        for pattern in ("*.heic", "*.HEIC", "*.heif", "*.HEIF")
        for p in src.rglob(pattern)
        if p.is_file()
    }
    paths = sorted(pngs | heics)
    return {"count": len(paths), "paths": paths}


@router.post("/convert/run", tags=["convert"])
def convert_run(body: ConvertRunBody) -> dict:
    """Convert each PNG to a sibling JPG (quality), then DELETE the original.

    DESTRUCTIVE and not undoable — callers must warn. Per-file failures are
    reported and skip that file (its PNG is left untouched).
    """
    png_converter = PngToJpgConverter(quality=body.quality)
    heic_converter = HeicToJpgConverter(quality=body.quality)
    results: list[dict] = []
    converted = failed = 0
    for raw in body.paths:
        resolved = Path(raw).expanduser().resolve()
        entry: dict = {"source": raw}
        try:
            if not _allowlist_ok(resolved):
                raise PathNotAllowed("path outside ALLOWED_ROOTS", details={"path": raw})
            suffix = resolved.suffix.lower()
            if suffix in (".heic", ".heif"):
                entry["jpg"] = heic_converter.convert(str(resolved))
            else:
                entry["jpg"] = png_converter.convert(str(resolved))
            converted += 1
        except Exception as exc:  # per-file failure never aborts the batch
            failed += 1
            entry["error"] = str(exc)
        results.append(entry)
    return {"converted": converted, "failed": failed, "results": results}
