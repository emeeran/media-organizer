"""Config / Settings tests — FR-3, NFR-10, A12.

SPEC §10: server-level settings come from the environment with documented
defaults; ``ALLOWED_ROOTS`` is the path allowlist (§12). Defaults implement the
A12 format admission and the NFR-10 minimal, documented surface.
"""

from __future__ import annotations

import app
from config import load_settings


def _reload_settings(monkeypatch, **env):
    """load_settings() reading a controlled environment (module-level app)."""
    for key in (
        "DEFAULT_PHOTO_FORMATS",
        "DEFAULT_VIDEO_FORMATS",
        "DEFAULT_RAW_FORMATS",
        "INCLUDE_RAW_DEFAULT",
        "SIDECAR_FORMATS",
        "SIDECAR_RELOCATION_DEFAULT",
        "PHOTO_PHASH_THRESHOLD",
        "PROGRESS_EMIT_EVERY",
        "ALLOWED_ROOTS",
        "HISTORY_DB_PATH",
    ):
        monkeypatch.delenv(key, raising=False)
    for key, value in env.items():
        monkeypatch.setenv(key, value)
    return load_settings()


def test_defaults_match_spec_a12(monkeypatch):
    """FR-3/A12: the bundled default format sets match SPEC §4.2/§10."""
    s = _reload_settings(monkeypatch)
    assert s.photo_formats == ["jpg", "jpeg", "png", "heic", "webp"]
    assert s.video_formats == ["mp4", "mov", "mkv", "avi", "m4v", "webm"]
    assert s.raw_formats == ["cr2", "nef", "arw", "dng", "rw2"]
    assert s.sidecar_formats == ["xmp", "aae", "on1", "on2", "mie"]


def test_raw_is_opt_in_by_default(monkeypatch):
    """FR-3/A12: RAW ingestion is opt-in (include_raw_default=False)."""
    s = _reload_settings(monkeypatch)
    assert s.include_raw_default is False


def test_sidecar_relocation_default_true(monkeypatch):
    """A13/FR-27: sidecar relocation is on by default."""
    s = _reload_settings(monkeypatch)
    assert s.sidecar_relocation_default is True


def test_detection_threshold_defaults(monkeypatch):
    """NFR-1/NFR-2: the §11 calibrated defaults are the shipped values."""
    s = _reload_settings(monkeypatch)
    assert s.photo_phash_threshold == 6
    assert s.photo_ahash_threshold == 2
    assert s.photo_histogram_correlation == 0.98
    assert s.video_duration_tolerance == 0.02
    assert s.video_keyframe_match_ratio == 0.9
    assert s.video_color_histogram_correlation == 0.95
    assert s.video_keyframe_sample_count == 10


def test_progress_cadence_default(monkeypatch):
    """FR-39: progress emission cadence default."""
    s = _reload_settings(monkeypatch)
    assert s.progress_emit_every == 50


def test_env_overrides(monkeypatch):
    """NFR-10: every documented setting is overridable via the environment."""
    s = _reload_settings(
        monkeypatch,
        DEFAULT_PHOTO_FORMATS="jpg, tiff",
        INCLUDE_RAW_DEFAULT="true",
        PHOTO_PHASH_THRESHOLD="9",
        PROGRESS_EMIT_EVERY="10",
        ALLOWED_ROOTS="/var/media|/home/em/Pictures",
    )
    assert s.photo_formats == ["jpg", "tiff"]  # parsed + lower-cased + trimmed
    assert s.include_raw_default is True
    assert s.photo_phash_threshold == 9
    assert s.progress_emit_every == 10
    assert s.allowed_roots == ["/var/media", "/home/em/Pictures"]


def test_settings_module_is_settings_frozen(monkeypatch):
    """NFR-10: Settings is a frozen value object (no accidental mutation)."""
    s = _reload_settings(monkeypatch)
    # model_config frozen=True → attribute assignment is rejected by Pydantic.
    raised = False
    try:
        s.photo_phash_threshold = 1  # type: ignore[misc]
    except Exception:
        raised = True
    assert raised, "Settings must be frozen (NFR-10)"


def test_app_imports_without_native_decoders():
    """NFR-13: app.py must import & build with only its declared dependencies.

    Pillow/PyAV/rawpy are optional wheels; a hard top-level import would have
    failed at collection time in this decoder-less environment.
    """
    assert app.app is not None
    assert app.create_app is not None
