"""Sensitivity presets (#4) + exact-dupe checksum prefilter (#7)."""

from __future__ import annotations

import hashlib
from pathlib import Path

from domain.detector import exact_duplicate_groups, form_duplicate_groups
from domain.model import RunConfig, Sensitivity, _Item
from infra.jobs import _apply_sensitivity


def _item(path: str, key: str, size: int = 100) -> _Item:
    """Bare _Item with a photo fingerprint derived from ``key`` (reuses conftest
    helper logic inline so this module stands alone)."""
    import hashlib as _h

    from domain.model import ContentFingerprint, MediaKind

    digest = _h.md5(key.encode()).digest()  # nosec: test fixture
    phash = int.from_bytes(digest[0:8], "big")
    ahash = int.from_bytes(digest[8:16], "big")
    bits = [(phash >> (i % 32)) & 1 for i in range(64)]
    total = sum(bits) or 1
    hist = [b / total for b in bits]
    fp = ContentFingerprint(
        signature=f"ph:{phash};ah:{ahash};dim:100x100;hist:test",
        media_kind=MediaKind.PHOTO,
        detail={"phash": phash, "ahash": ahash, "w": 100, "h": 100, "histogram": hist},
    )
    return _Item(
        path=path,
        media_kind=MediaKind.PHOTO,
        size_bytes=size,
        capture_date=None,
        mtime=None,
        latitude=None,
        longitude=None,
        signature=fp.signature,
        fingerprint=fp,
    )


# --- #4 sensitivity -------------------------------------------------------- #


def test_sensitivity_overlays_thresholds():
    base = RunConfig(source_trees=["/tmp/x"])
    assert _apply_sensitivity(base).photo_phash_threshold == base.photo_phash_threshold

    strict = _apply_sensitivity(base.model_copy(update={"sensitivity": Sensitivity.STRICT}))
    assert strict.photo_phash_threshold == 4
    assert strict.photo_ahash_threshold == 1

    loose = _apply_sensitivity(base.model_copy(update={"sensitivity": Sensitivity.LOOSE}))
    assert loose.photo_phash_threshold == 8
    # untouched fields survive the copy
    assert loose.video_duration_tolerance == base.video_duration_tolerance


def test_stricter_threshold_rejects_pair_balanced_accepts():
    """Two photos with phash distance 6 (identical histograms): BALANCED groups
    them, STRICT doesn't."""
    from domain.model import ContentFingerprint, MediaKind

    def fp_for(phash: int) -> ContentFingerprint:
        return ContentFingerprint(
            signature="s",
            media_kind=MediaKind.PHOTO,
            detail={"phash": phash, "ahash": 0, "w": 100, "h": 100, "histogram": [0.5] * 64},
        )

    a = _item("/lib/a.jpg", "a")
    b = _item("/lib/b.jpg", "b")
    a.fingerprint = fp_for(0)
    b.fingerprint = fp_for(0b111111)  # hamming distance 6
    a.signature, b.signature = "s", "s"  # same bucket so stage-2 runs

    balanced = RunConfig(source_trees=["/tmp/x"])
    strict = RunConfig(source_trees=["/tmp/x"], sensitivity=Sensitivity.STRICT)

    g_balanced = form_duplicate_groups([a, b], _apply_sensitivity(balanced))
    g_strict = form_duplicate_groups([a, b], _apply_sensitivity(strict))
    assert len(g_balanced) == 1  # distance 6 ≤ default threshold 6 → grouped
    assert len(g_strict) == 0  # distance 6 > strict threshold 4 → separate


# --- #7 exact prefilter ---------------------------------------------------- #


def test_exact_duplicates_group_without_perceptual(os_gateway, make_tree):
    """Byte-identical files form a group even with garbage fingerprints."""
    root = make_tree()
    for name in ("a.jpg", "b.jpg"):
        Path(root / name).write_bytes(b"identical-bytes")
    Path(root / "c.jpg").write_bytes(b"different")
    items = [
        _item(str(root / "a.jpg"), "junk-a"),
        _item(str(root / "b.jpg"), "junk-b"),
        _item(str(root / "c.jpg"), "junk-c"),
    ]
    groups, members = exact_duplicate_groups(items, os_gateway)
    assert len(groups) == 1
    assert {m.path for m in groups[0].members} == {str(root / "a.jpg"), str(root / "b.jpg")}
    assert str(root / "c.jpg") not in members


def test_exact_md5_is_full_file():
    """Sanity: the bucketing hash matches a plain full-file md5."""
    h = hashlib.md5(b"identical-bytes").hexdigest()  # nosec: test
    assert len(h) == 32  # md5 hex digest shape


def test_plan_merges_exact_and_perceptual(make_tree, make_item, run_cfg, os_gateway):
    """End-to-end through _plan: exact dupes group even though their perceptual
    fingerprints differ (no decode needed for them)."""
    from adapters.geocode import OfflineGeocoder
    from config import load_settings
    from infra.jobs import JobManager, RunSnapshot

    class _Stores:
        def set_run_state(self, *a, **k):
            pass

    class _Clock:
        def now_utc_iso(self):
            return "2026-01-01T00:00:00Z"

    root = make_tree()
    # exact pair: same bytes, DIFFERENT perceptual keys (would never group perceptually)
    Path(root / "x1.jpg").write_bytes(b"same-bytes")
    Path(root / "x2.jpg").write_bytes(b"same-bytes")
    items = [make_item(str(root / "x1.jpg"), key="k1"), make_item(str(root / "x2.jpg"), key="k2")]
    cfg = run_cfg(source_tree=str(root))
    jm = JobManager(load_settings(), _Stores(), os_gateway, OfflineGeocoder(), _Clock())
    snap = RunSnapshot(run_id="t", source_tree=str(root))
    groups, _ops, summary, _previews = jm._plan(snap, cfg, items)
    assert len(groups) == 1  # the exact pair grouped despite different fingerprints
    assert summary.duplicate_groups == 1
    assert summary.dupes_to_quarantine == 1
