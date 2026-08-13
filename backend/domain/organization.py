from __future__ import annotations

import re
from pathlib import Path

from domain.model import (
    DateGranularity,
    MediaKind,
    OrganizationMode,
    _Item,
    _parse_dt,
)
from domain.ports import Geocoder


def is_within(child: Path, root: Path) -> bool:
    """True iff ``child`` resolves to ``root`` or a descendant of it (FR-5, §12)."""
    try:
        c = child.resolve(strict=False)
        r = root.resolve(strict=False)
    except (OSError, RuntimeError):
        return False
    if c == r:
        return True
    try:
        c.relative_to(r)
    except ValueError:
        return False
    return True


_SAFE_SEGMENT = re.compile(r"[^A-Za-z0-9._\- ]")


def sanitize_segment(name: str) -> str:
    """Make a place/name OS-safe for a single path segment (NFR-11)."""
    cleaned = _SAFE_SEGMENT.sub("_", name).strip().strip(".")
    # Collapse runs of whitespace; trim length to a safe bound.
    cleaned = re.sub(r"\s+", " ", cleaned)
    return (cleaned or "unknown")[:120]


def _date_parts(date_str: str | None) -> tuple[str, str, str] | None:
    dt = _parse_dt(date_str)
    if dt is None:
        return None
    return (f"{dt.year:04d}", f"{dt.month:02d}", f"{dt.day:02d}")


def organize_destination(
    item: _Item,
    root: Path,
    mode: OrganizationMode,
    granularity: DateGranularity,
    geocoder: Geocoder,
    raw_formats: list[str] | tuple[str, ...] = (),
) -> Path:
    """Compute the retained-file destination directory (§8.3). InPlace keeps path."""
    if mode is OrganizationMode.IN_PLACE:
        return Path(item.path).parent  # FR-20

    if mode is OrganizationMode.BY_EXTENSION:  # item 9.3: Photos/ Videos/ RAW/ Other
        ext = Path(item.path).suffix.lower().lstrip(".")
        raw_exts = {e.lower() for e in raw_formats}
        if item.media_kind is MediaKind.VIDEO:
            return root / "Videos"
        if ext in raw_exts:
            return root / "RAW"
        if item.media_kind is MediaKind.PHOTO:
            return root / "Photos"
        return root / "Other"

    if mode is OrganizationMode.BY_DATE:  # FR-18, A7
        parts = _date_parts(item.capture_date) or _date_parts(item.mtime)
        if parts is None:
            return root / "_unknown_date"
        year, month, day = parts
        if granularity is DateGranularity.YEAR:
            return root / year
        if granularity is DateGranularity.DAY:
            return root / year / f"{year}-{month}" / f"{year}-{month}-{day}"
        return root / year / f"{year}-{month}"  # month (default)

    # ByLocation (FR-19, A8)
    if item.latitude is not None and item.longitude is not None:
        place = geocoder.reverse(item.latitude, item.longitude)
        if place:
            return root / sanitize_segment(place)
    return root / "_unknown_location"
