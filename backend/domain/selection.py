from __future__ import annotations

from datetime import datetime

from domain.model import (
    DuplicateGroup,
    RetentionStrategy,
    _dt_ordinal,
    _Item,
    _parse_dt,
)


def elect_keeper(
    group: DuplicateGroup,
    strategy: RetentionStrategy,
    forced_keeper_path: str | None = None,
) -> _Item:
    """Return exactly one Keeper per group (FR-12) using the strategy (§8.2).

    ``Original``  → earliest capture date (mtime fallback), then min path.
    ``MostRecent``→ latest capture date (mtime fallback), then min path.
    ``Largest``   → greatest size; tie → earliest capture (mtime fallback), then min path.

    If ``forced_keeper_path`` is given and matches a group member, that member is
    returned directly — this is the user's manual keeper override (UI #8).
    """
    if forced_keeper_path is not None:
        for m in group.members:
            if m.path == forced_keeper_path:
                return m
    members = sorted(group.members, key=lambda m: m.path)

    def effective_date(m: _Item) -> datetime | None:
        return _parse_dt(m.capture_date) or _parse_dt(m.mtime)

    if strategy is RetentionStrategy.LARGEST:
        return min(
            members,
            key=lambda m: (
                -m.size_bytes,
                _dt_ordinal(effective_date(m)),
                m.path,
            ),
        )
    if strategy is RetentionStrategy.MOST_RECENT:
        return min(
            members,
            key=lambda m: (
                effective_date(m) is None,
                -_dt_ordinal(effective_date(m)),
                m.path,
            ),
        )
    # Original
    return min(
        members,
        key=lambda m: (
            effective_date(m) is None,
            _dt_ordinal(effective_date(m)),
            m.path,
        ),
    )
