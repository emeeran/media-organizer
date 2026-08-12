"""Media thumbnail endpoint (FR-40, SPEC §5.13) — the sole pixel-serving surface.

Serves server-resized JPEG thumbnails of files that resolve under a non-empty
``ALLOWED_ROOTS``, loopback-only. Never serves full-size bytes or paths outside
the allowlist. Pillow is imported lazily so the app still imports without wheels.
"""

from __future__ import annotations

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

    video_exts = {ext.lower() for ext in settings.video_formats}
    if resolved.suffix.lower().lstrip(".") in video_exts:
        raise MediaUnsupported("video thumbnails are not supported", details={"path": path})

    image_module = _try_import("PIL.Image")
    if image_module is None:  # pragma: no cover — host without the wheel
        raise MediaUnsupported("Pillow not installed; thumbnail unavailable")

    target = size or settings.thumbnail_size
    try:
        with image_module.open(resolved) as img:
            img = img.convert("RGB")
            img.thumbnail((target, target))
            buf = BytesIO()
            img.save(buf, format="JPEG", quality=85)
            data = buf.getvalue()
    except Exception as exc:  # decode failure → 422 (FR-40 AC4), never a 500
        raise UnreadableMedia("thumbnail decode failed", details={"path": path}) from exc

    return Response(
        content=data,
        media_type="image/jpeg",
        headers={"Cache-Control": "private, max-age=300"},
    )
