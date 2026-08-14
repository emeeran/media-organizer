"""Media thumbnail endpoint (FR-40, SPEC §5.13) — the sole pixel-serving surface.

Serves server-resized JPEG thumbnails of files that resolve under a non-empty
``ALLOWED_ROOTS``, loopback-only. Never serves full-size bytes or paths outside
the allowlist. Pillow is imported lazily so the app still imports without wheels.

Generated thumbnails are cached on disk (keyed by path + mtime + size) so repeat
browses don't re-decode; a changed source (new mtime) misses and regenerates.
"""

from __future__ import annotations

import hashlib
from io import BytesIO
from pathlib import Path
from typing import Annotated, Any

from fastapi import APIRouter, Query, Response

from adapters.fingerprint import _try_import
from domain.model import MediaUnsupported, PathNotAllowed, UnreadableMedia
from infra.runtime import _STATE

router = APIRouter()


def _under_any_allowed_root(resolved: Path, allowed_roots: list[str]) -> bool:
    """True iff ``resolved`` is at/under a configured allowed root (§12).

    An empty allowlist is treated as *not* allowed for thumbnail serving — we
    refuse rather than serve an arbitrary local file (FR-40 AC3).
    """
    if not allowed_roots:
        return False
    for raw in allowed_roots:
        root = Path(raw).expanduser().resolve()
        if resolved == root or root in resolved.parents:
            return True
    return False


def _cache_path(settings: Any, resolved: Path, mtime: float, target: int) -> Path | None:
    """On-disk thumbnail cache location keyed by path+mtime+size (best-effort)."""
    try:
        cache_dir = Path(settings.history_db_path).parent / "thumbs"
    except (AttributeError, TypeError):
        return None
    key = hashlib.sha1(f"{resolved}|{mtime}|{target}".encode()).hexdigest()[:16]
    return cache_dir / f"{key}.jpg"


def _video_first_frame_jpeg(video: Path, target: int, image_module: Any) -> bytes:
    """Extract the first decodable video frame via PyAV → JPEG bytes (#2).

    Falls back to MediaUnsupported when PyAV is absent — callers surface that as
    a 415 and the UI shows the ▶ placeholder, same as before.
    """
    av = _try_import("av")
    if av is None:
        raise MediaUnsupported("PyAV not installed; video thumbnails unavailable")
    import io

    with av.open(str(video)) as container:
        stream = container.streams.video[0]
        for frame in container.decode(stream):
            img = frame.to_image()  # PIL Image
            img = img.convert("RGB")
            img.thumbnail((target, target))
            buf = io.BytesIO()
            img.save(buf, format="JPEG", quality=85)
            return buf.getvalue()
    raise MediaUnsupported("no decodable video frame", details={"path": str(video)})


@router.get("/media/thumb", tags=["media"])
def media_thumb(
    path: Annotated[str, Query(description="Absolute local path of a media item (FR-40).")],
    size: Annotated[int | None, Query(ge=16, le=1024, description="Max dimension px.")] = None,
) -> Response:
    """Return a server-resized JPEG thumbnail under ALLOWED_ROOTS (FR-40, §5.13)."""
    settings: Any = _STATE["settings"]
    resolved = Path(path).expanduser().resolve()

    if not _under_any_allowed_root(resolved, settings.allowed_roots):
        raise PathNotAllowed(
            "path outside ALLOWED_ROOTS (or allowlist empty)", details={"path": path}
        )

    target = size or settings.thumbnail_size

    # Disk-cache hit (keyed on source mtime → stale-safe). Best-effort: any FS
    # error just falls through to a fresh decode.
    cache: Path | None = None
    try:
        cache = _cache_path(settings, resolved, resolved.stat().st_mtime, target)
    except OSError:
        pass
    if cache is not None and cache.exists():
        try:
            return Response(
                content=cache.read_bytes(),
                media_type="image/jpeg",
                headers={"Cache-Control": "private, max-age=3600"},
            )
        except OSError:
            pass  # corrupt/unreadable cache entry → regenerate

    image_module = _try_import("PIL.Image")
    if image_module is None:  # pragma: no cover — host without the wheel
        raise MediaUnsupported("Pillow not installed; thumbnail unavailable")

    video_exts_lower = {ext.lower() for ext in settings.video_formats}
    is_video = resolved.suffix.lower().lstrip(".") in video_exts_lower

    try:
        if is_video:
            data = _video_first_frame_jpeg(resolved, target, image_module)
        else:
            with image_module.open(resolved) as img:
                img = img.convert("RGB")
                img.thumbnail((target, target))
                buf = BytesIO()
                img.save(buf, format="JPEG", quality=85)
                data = buf.getvalue()
    except Exception as exc:  # decode failure → 422 (FR-40 AC4), never a 500
        raise UnreadableMedia("thumbnail decode failed", details={"path": path}) from exc

    # Write-through (best-effort); concurrent writes of the same key are idempotent.
    if cache is not None:
        try:
            cache.parent.mkdir(parents=True, exist_ok=True)
            cache.write_bytes(data)
        except OSError:
            pass

    return Response(
        content=data,
        media_type="image/jpeg",
        headers={"Cache-Control": "private, max-age=3600"},
    )
