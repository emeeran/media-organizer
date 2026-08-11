from __future__ import annotations

from datetime import UTC, datetime


class SystemClock:
    """Wall-clock UTC ISO-8601 timestamps (§3.2)."""

    def now_utc_iso(self) -> str:
        return datetime.now(UTC).replace(microsecond=0).isoformat().replace("+00:00", "Z")


class FixedClock:
    """Deterministic clock for tests (§3.3)."""

    def __init__(self, iso: str) -> None:
        self._iso = iso

    def now_utc_iso(self) -> str:
        return self._iso
