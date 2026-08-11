"""Keeper election tests — FR-12, FR-13, FR-14, FR-15, FR-16.

SPEC §8.2: for each duplicate group exactly one Keeper is elected. Strategy
key + deterministic fallback chain (capture date → mtime → lexicographic path).
"""

from __future__ import annotations

from domain.model import DuplicateGroup, MediaKind, RetentionStrategy
from domain.selection import elect_keeper


def _group(items):
    return DuplicateGroup(
        group_id="g-000001",
        signature="sig",
        media_kind=MediaKind.PHOTO,
        members=list(items),
    )


def _keeper(items, strategy):
    return elect_keeper(_group(items), strategy).path


# --- FR-12: exactly one keeper -------------------------------------------- #


def test_exactly_one_keeper_returned_fr12(make_item):
    """FR-12 AC: elect_keeper returns a single member of the group."""
    items = [make_item("/x/a.jpg", key="k"), make_item("/x/b.jpg", key="k")]
    keeper = elect_keeper(_group(items), RetentionStrategy.ORIGINAL)
    assert keeper in items
    # Idempotent: the same input always elects the same member.
    again = elect_keeper(_group(items), RetentionStrategy.ORIGINAL)
    assert again.path == keeper.path


# --- FR-13: Original = earliest capture (mtime fallback) ------------------- #


def test_original_keeps_earliest_capture_fr13(make_item):
    """FR-13 AC1: Original elects the earliest capture date."""
    items = [
        make_item("/x/old.jpg", key="k", capture="2026-01-01T08:00:00"),
        make_item("/x/new.jpg", key="k", capture="2026-06-01T08:00:00"),
    ]
    assert _keeper(items, RetentionStrategy.ORIGINAL) == "/x/old.jpg"


def test_original_mtime_fallback_fr13_ac2(make_item):
    """FR-13 AC2: when capture is absent, earliest mtime is the fallback."""
    items = [
        make_item("/x/a.jpg", key="k", capture=None, mtime="2026-03-01T08:00:00"),
        make_item("/x/b.jpg", key="k", capture=None, mtime="2026-01-01T08:00:00"),
    ]
    assert _keeper(items, RetentionStrategy.ORIGINAL) == "/x/b.jpg"


# --- FR-14: MostRecent = latest capture (mtime fallback) ------------------- #


def test_most_recent_keeps_latest_capture_fr14(make_item):
    """FR-14: MostRecent elects the latest capture date."""
    items = [
        make_item("/x/old.jpg", key="k", capture="2026-01-01T08:00:00"),
        make_item("/x/new.jpg", key="k", capture="2026-06-01T08:00:00"),
    ]
    assert _keeper(items, RetentionStrategy.MOST_RECENT) == "/x/new.jpg"


def test_most_recent_mtime_fallback_fr14(make_item):
    """FR-14: latest mtime when capture is absent."""
    items = [
        make_item("/x/a.jpg", key="k", mtime="2026-03-01T08:00:00"),
        make_item("/x/b.jpg", key="k", mtime="2026-06-01T08:00:00"),
    ]
    assert _keeper(items, RetentionStrategy.MOST_RECENT) == "/x/b.jpg"


# --- FR-15: Largest = greatest size --------------------------------------- #


def test_largest_keeps_greatest_size_fr15(make_item):
    """FR-15: Largest elects the greatest size_bytes."""
    items = [
        make_item("/x/small.jpg", key="k", size=100),
        make_item("/x/big.jpg", key="k", size=9999),
    ]
    assert _keeper(items, RetentionStrategy.LARGEST) == "/x/big.jpg"


def test_largest_size_tie_breaks_to_earliest_capture_fr15(make_item):
    """FR-15 tie-break: equal sizes → earliest capture date wins."""
    items = [
        make_item("/x/a.jpg", key="k", size=500, capture="2026-06-01T08:00:00"),
        make_item("/x/b.jpg", key="k", size=500, capture="2026-01-01T08:00:00"),
    ]
    assert _keeper(items, RetentionStrategy.LARGEST) == "/x/b.jpg"


# --- FR-16: final tie-break is lexicographic path ascending ---------------- #


def test_path_is_final_tiebreak_original_fr16(make_item):
    """FR-16 AC: when dates are equal/absent, min lexicographic path wins."""
    items = [
        make_item("/x/zebra.jpg", key="k", capture=None, mtime=None),
        make_item("/x/apple.jpg", key="k", capture=None, mtime=None),
    ]
    assert _keeper(items, RetentionStrategy.ORIGINAL) == "/x/apple.jpg"


def test_path_is_final_tiebreak_most_recent_fr16(make_item):
    """FR-16: MostRecent also falls back to min path when dates are absent."""
    items = [
        make_item("/x/zebra.jpg", key="k", capture=None, mtime=None),
        make_item("/x/apple.jpg", key="k", capture=None, mtime=None),
    ]
    assert _keeper(items, RetentionStrategy.MOST_RECENT) == "/x/apple.jpg"


def test_size_not_a_tiebreak_for_date_strategies_fr16(make_item):
    """FR-16: size is NOT a tie-break for Original/MostRecent (SPEC §8.2 note)."""
    items = [
        make_item("/x/a.jpg", key="k", capture="2026-01-01T08:00:00", size=1),
        make_item("/x/b.jpg", key="k", capture="2026-01-01T08:00:00", size=99999),
    ]
    # Equal capture dates → min path wins regardless of size disparity.
    assert _keeper(items, RetentionStrategy.ORIGINAL) == "/x/a.jpg"
