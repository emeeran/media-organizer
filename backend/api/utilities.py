"""Utility endpoints: empty-folder cleanup (#1), library health check (#8),
filename sanitizer (#11). All allowlist-checked; mutating ones are preview-first."""

from __future__ import annotations

from pathlib import Path
from typing import Any

from fastapi import APIRouter
from pydantic import BaseModel, Field

from adapters.utilities import find_empty_dirs, preview_sanitize, remove_empty_dirs, run_sanitize
from domain.batch import _under_allowed_root
from domain.model import PathNotAllowed
from infra.runtime import _STATE

router = APIRouter()


def _roots_allowed(roots: list[str]) -> None:
    settings: Any = _STATE["settings"]
    if not settings.allowed_roots:
        return  # dev mode
    for r in roots:
        resolved = Path(r).expanduser().resolve()
        if not _under_allowed_root(
            resolved, Path(settings.allowed_roots[0]), settings.allowed_roots
        ):
            raise PathNotAllowed("root outside ALLOWED_ROOTS", details={"root": r})


# --- #1 empty-folder cleanup ------------------------------------------------ #


class EmptyDirsBody(BaseModel):
    roots: list[str] = Field(min_length=1)


@router.post("/cleanup/empty-dirs/preview", tags=["cleanup"])
def empty_dirs_preview(body: EmptyDirsBody) -> dict:
    _roots_allowed(body.roots)
    dirs = find_empty_dirs(body.roots)
    return {"count": len(dirs), "dirs": dirs}


class EmptyDirsRunBody(BaseModel):
    dirs: list[str] = Field(min_length=1)


@router.post("/cleanup/empty-dirs/run", tags=["cleanup"])
def empty_dirs_run(body: EmptyDirsRunBody) -> dict:
    settings: Any = _STATE["settings"]
    if settings.allowed_roots:
        _roots_allowed(body.dirs)
    removed = remove_empty_dirs(body.dirs)
    return {"removed": len(removed), "dirs": removed}


# --- #8 library health check ------------------------------------------------ #


class HealthCheckBody(BaseModel):
    roots: list[str] = Field(min_length=1)


@router.post("/utilities/health-check", tags=["utilities"])
def library_health(body: HealthCheckBody) -> dict:
    """Read-only: classify zero-byte and unreadable media files under roots."""
    import os

    from adapters.fingerprint import _try_import

    _roots_allowed(body.roots)
    image_module = _try_import("PIL.Image")
    av = _try_import("av")

    settings: Any = _STATE["settings"]
    photo_exts = {e.lower() for e in settings.photo_formats}
    video_exts = {e.lower() for e in settings.video_formats}

    zero_byte: list[str] = []
    unreadable: list[str] = []
    scanned = 0
    for root in body.roots:
        for dirpath, dirnames, filenames in os.walk(root):
            dirnames[:] = [d for d in dirnames if d != "dupes-found"]
            for fname in filenames:
                ext = fname.rsplit(".", 1)[-1].lower() if "." in fname else ""
                if ext not in photo_exts and ext not in video_exts:
                    continue
                full = str(Path(dirpath) / fname)
                scanned += 1
                try:
                    if os.path.getsize(full) == 0:
                        zero_byte.append(full)
                        continue
                    if ext in video_exts:
                        if av is not None:
                            with av.open(full):
                                pass
                    elif image_module is not None:
                        with image_module.open(full) as img:
                            img.verify()
                except Exception:
                    unreadable.append(full)
    return {
        "scanned": scanned,
        "zero_byte": zero_byte,
        "unreadable": unreadable,
    }


# --- #11 filename sanitizer -------------------------------------------------- #


class SanitizePreviewBody(BaseModel):
    roots: list[str] = Field(min_length=1)
    style: str = Field(pattern="^(lowercase|title_case|spaces_to_underscores)$")


@router.post("/sanitize/preview", tags=["sanitize"])
def sanitize_preview(body: SanitizePreviewBody) -> dict:
    _roots_allowed(body.roots)
    renames = preview_sanitize(body.roots, body.style)
    return {"count": len(renames), "renames": renames}


class SanitizeRunBody(BaseModel):
    renames: list[dict] = Field(min_length=1)


@router.post("/sanitize/run", tags=["sanitize"])
def sanitize_run(body: SanitizeRunBody) -> dict:
    settings: Any = _STATE["settings"]
    if settings.allowed_roots:
        _roots_allowed([r["path"] for r in body.renames])
    results = run_sanitize(body.renames)
    done = sum(1 for r in results if "done" in r)
    return {"renamed": done, "failed": len(results) - done, "results": results}
