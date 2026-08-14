"""Read-only application settings (audit item #18).

Exposes the active runtime config (allowed_roots, thumbnail size, history DB) so
the Settings tab can show what the running backend actually allows. Never mutates
— loopback-only; ``ALLOWED_ROOTS`` stays env-driven at startup.
"""

from __future__ import annotations

import os

from fastapi import APIRouter

from infra.runtime import _STATE

router = APIRouter()


@router.get("/settings", tags=["settings"])
def get_settings() -> dict:
    settings = _STATE["settings"]
    return {
        "allowed_roots": list(settings.allowed_roots),
        "thumbnail_size": settings.thumbnail_size,
        "history_db_path": str(settings.history_db_path),
        "port": int(os.environ.get("MEDIA_ORG_ACTUAL_PORT", "8765")),
    }
