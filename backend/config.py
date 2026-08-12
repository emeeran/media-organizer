from __future__ import annotations

import os
from pathlib import Path

from pydantic import BaseModel, ConfigDict, Field

from domain.model import (
    _DEFAULT_PHOTO_FORMATS,
    _DEFAULT_RAW_FORMATS,
    _DEFAULT_SIDECAR_FORMATS,
    _DEFAULT_VIDEO_FORMATS,
)


def _env_list(name: str, default: list[str]) -> list[str]:
    raw = os.environ.get(name)
    if raw is None or raw.strip() == "":
        return list(default)
    return [item.strip().lower() for item in raw.split(",") if item.strip()]


def _env_bool(name: str, default: bool) -> bool:
    raw = os.environ.get(name)
    if raw is None:
        return default
    return raw.strip().lower() in {"1", "true", "yes", "on"}


def _env_int(name: str, default: int) -> int:
    raw = os.environ.get(name)
    if raw is None or raw.strip() == "":
        return default
    return int(raw.strip())


def _env_float(name: str, default: float) -> float:
    raw = os.environ.get(name)
    if raw is None or raw.strip() == "":
        return default
    return float(raw.strip())


class Settings(BaseModel):
    """Server-level settings (SPEC §10). Sourced from the environment.

    ``ALLOWED_ROOTS`` is the path allowlist (§12): when non-empty, every
    ``source_tree`` and computed destination must resolve under one of its roots
    or the request is refused with ``403``. When empty the allowlist is not
    enforced (development convenience) — production deployments MUST set it.
    """

    model_config = ConfigDict(frozen=True)

    history_db_path: Path = Field(
        default=Path.home() / ".media-organizer" / "history.db",
        description="SQLite history file (CQ3, FR-36).",
    )
    allowed_roots: list[str] = Field(default_factory=list, description="Path allowlist (§12).")
    photo_formats: list[str] = Field(default_factory=lambda: list(_DEFAULT_PHOTO_FORMATS))
    video_formats: list[str] = Field(default_factory=lambda: list(_DEFAULT_VIDEO_FORMATS))
    raw_formats: list[str] = Field(default_factory=lambda: list(_DEFAULT_RAW_FORMATS))
    include_raw_default: bool = False  # A12
    sidecar_formats: list[str] = Field(default_factory=lambda: list(_DEFAULT_SIDECAR_FORMATS))
    sidecar_relocation_default: bool = True  # A13
    photo_phash_threshold: int = 6  # NFR-1/NFR-2
    photo_ahash_threshold: int = 2
    photo_histogram_correlation: float = 0.98
    video_duration_tolerance: float = 0.02
    video_keyframe_match_ratio: float = 0.9
    video_color_histogram_correlation: float = 0.95
    video_keyframe_sample_count: int = 10  # NFR-9
    progress_emit_every: int = 50  # FR-39
    thumbnail_size: int = 240  # FR-40 (UI thumbnails)
    frontend_dist: Path = Field(
        default=Path(__file__).resolve().parent / "frontend" / "dist",
        description="Built React SPA served at / (absent → SPA not served, API still works).",
    )


def load_settings() -> Settings:
    """Build Settings from the environment with §10 defaults."""
    db_raw = os.environ.get("HISTORY_DB_PATH")
    roots_raw = os.environ.get("ALLOWED_ROOTS")
    return Settings(
        history_db_path=(
            Path(db_raw).expanduser() if db_raw else Path.home() / ".media-organizer" / "history.db"
        ),
        allowed_roots=[r.strip() for r in roots_raw.split("|") if r.strip()] if roots_raw else [],
        photo_formats=_env_list("DEFAULT_PHOTO_FORMATS", _DEFAULT_PHOTO_FORMATS),
        video_formats=_env_list("DEFAULT_VIDEO_FORMATS", _DEFAULT_VIDEO_FORMATS),
        raw_formats=_env_list("DEFAULT_RAW_FORMATS", _DEFAULT_RAW_FORMATS),
        include_raw_default=_env_bool("INCLUDE_RAW_DEFAULT", False),
        sidecar_formats=_env_list("SIDECAR_FORMATS", _DEFAULT_SIDECAR_FORMATS),
        sidecar_relocation_default=_env_bool("SIDECAR_RELOCATION_DEFAULT", True),
        photo_phash_threshold=_env_int("PHOTO_PHASH_THRESHOLD", 6),
        photo_ahash_threshold=_env_int("PHOTO_AHASH_THRESHOLD", 2),
        photo_histogram_correlation=_env_float("PHOTO_HISTOGRAM_CORRELATION", 0.98),
        video_duration_tolerance=_env_float("VIDEO_DURATION_TOLERANCE", 0.02),
        video_keyframe_match_ratio=_env_float("VIDEO_KEYFRAME_MATCH_RATIO", 0.9),
        video_color_histogram_correlation=_env_float("VIDEO_COLOR_HISTOGRAM_CORRELATION", 0.95),
        video_keyframe_sample_count=_env_int("VIDEO_KEYFRAME_SAMPLE_COUNT", 10),
        progress_emit_every=_env_int("PROGRESS_EMIT_EVERY", 50),
        thumbnail_size=_env_int("THUMBNAIL_SIZE", 240),
        frontend_dist=(
            Path(fe_raw).expanduser()
            if (fe_raw := os.environ.get("FRONTEND_DIST"))
            else Path(__file__).resolve().parent / "frontend" / "dist"
        ),
    )
