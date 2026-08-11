"""Duplicate detection tests — FR-8, FR-9, FR-10, FR-11; NFR-1, NFR-2, NFR-4.

Covers the two-stage perceptual matcher (§8.1.1 photos, §8.1.2 videos), group
formation (§8.1.3), and determinism (§8.1.4 / §3.3). Built directly over
``photos_equivalent`` / ``videos_equivalent`` / ``form_duplicate_groups`` so the
suite is independent of the optional Pillow/PyAV decoders.
"""

from __future__ import annotations

from domain.detector import (
    form_duplicate_groups,
    hamming_bits,
    pearson_correlation,
    photos_equivalent,
    videos_equivalent,
)
from domain.model import ContentFingerprint, MediaKind, _Item

# --- Fingerprint builders (precise control over matcher detail) ------------- #


def _photo(phash: int, ahash: int, w: int = 100, h: int = 100, hist=None):
    hist = hist if hist is not None else [1.0] * 64
    return ContentFingerprint(
        signature=f"ph:{phash};ah:{ahash};dim:{w}x{h}",
        media_kind=MediaKind.PHOTO,
        detail={"phash": phash, "ahash": ahash, "w": w, "h": h, "histogram": hist},
    )


def _vid(duration, keyframes, color_histogram, n=None):
    n = n if n is not None else len(keyframes)
    return ContentFingerprint(
        signature=f"vid:dur:{duration};n:{n}",
        media_kind=MediaKind.VIDEO,
        detail={
            "duration": duration,
            "n": n,
            "keyframes": keyframes,
            "color_histogram": color_histogram,
        },
    )


# --- FR-8: photo two-stage matcher ----------------------------------------- #


def test_photos_resave_is_duplicate_fr8_ac1():
    """FR-8 AC1: a re-save/re-encode preserves dims+pHash+aHash+histogram ⇒ dup."""
    a = _photo(0b1010, 0b1)
    b = _photo(0b1010, 0b1)
    assert photos_equivalent(a, b, phash_threshold=6, ahash_threshold=2, histogram_correlation=0.98)


def test_photos_crop_rejected_on_dimensions_fr8_ac2():
    """FR-8 AC2: a crop changes dimensions ⇒ rejected at Stage 1."""
    a = _photo(0b1010, 0b1, w=100, h=100)
    b = _photo(0b1010, 0b1, w=90, h=90)
    assert not photos_equivalent(
        a, b, phash_threshold=6, ahash_threshold=2, histogram_correlation=0.98
    )


def test_photos_phash_above_threshold_rejected_fr8_ac2():
    """FR-8 AC2 / AC3: fine pixel differences (burst) exceed the pHash gate."""
    a = _photo(0, 0b1)
    b = _photo(0xFFFFFFFFFFFFFFFF, 0b1)  # 64 bits differ — distinct capture
    assert not photos_equivalent(
        a, b, phash_threshold=6, ahash_threshold=2, histogram_correlation=0.98
    )


def test_photos_stage1_pass_stage2_fail_not_equivalent_nfr1():
    """NFR-1: a candidate passing Stage 1 but failing Stage 2 is NOT a dup.

    Conservative conjunction — when in doubt, do not flag (precision dominates).
    """
    a = _photo(0b1010, 0b1, hist=_one_hot(0))
    b = _photo(0b1010, 0b1, hist=_one_hot(1))  # same dims+pHash, shifted histogram
    assert not photos_equivalent(
        a, b, phash_threshold=6, ahash_threshold=2, histogram_correlation=0.98
    )


def test_photos_ahash_gate_is_independent_fr8():
    """FR-8 Stage 2a: equal dims+pHash+histogram but aHash above gate ⇒ reject."""
    a = _photo(0b1010, 0b1)
    b = _photo(0b1010, 0xFFFFFFFFFFFFFFFF)  # aHash 63 bits off
    assert not photos_equivalent(
        a, b, phash_threshold=6, ahash_threshold=2, histogram_correlation=0.98
    )


def _one_hot(index: int, length: int = 64) -> list[float]:
    v = [0.0] * length
    v[index] = 1.0
    return v


# --- FR-10: video two-stage matcher ---------------------------------------- #


def test_videos_resave_is_duplicate_fr10():
    """FR-10 AC: re-encoded video shares keyframes+duration+color ⇒ duplicate."""
    a = _vid(10.0, [0x111, 0x222, 0x333], [1.0] * 24)
    b = _vid(10.0, [0x111, 0x222, 0x333], [1.0] * 24)
    assert videos_equivalent(
        a,
        b,
        duration_tolerance=0.02,
        keyframe_match_ratio=0.9,
        phash_threshold=6,
        color_correlation=0.95,
    )


def test_videos_duration_outside_tolerance_rejected_fr10():
    """FR-10 Stage 1: duration difference beyond ±2% ⇒ reject."""
    a = _vid(10.0, [0x111, 0x222, 0x333], [1.0] * 24)
    b = _vid(11.0, [0x111, 0x222, 0x333], [1.0] * 24)  # 10% off
    assert not videos_equivalent(
        a,
        b,
        duration_tolerance=0.02,
        keyframe_match_ratio=0.9,
        phash_threshold=6,
        color_correlation=0.95,
    )


def test_videos_keyframe_match_ratio_rejected_fr10():
    """FR-10 Stage 2a: <90% keyframes matching ⇒ reject."""
    a = _vid(10.0, [0x111, 0x222, 0x333], [1.0] * 24)
    b = _vid(10.0, [0x111, 0x222, 0xFFFFFFFF], [1.0] * 24)  # 2/3 match
    assert not videos_equivalent(
        a,
        b,
        duration_tolerance=0.02,
        keyframe_match_ratio=0.9,
        phash_threshold=6,
        color_correlation=0.95,
    )


def test_videos_color_histogram_gate_rejected_fr10():
    """FR-10 Stage 2b: low keyframe color-histogram correlation ⇒ reject."""
    a = _vid(10.0, [0x111, 0x222, 0x333], _one_hot(0, 24))
    b = _vid(10.0, [0x111, 0x222, 0x333], _one_hot(1, 24))  # keyframes all match
    assert not videos_equivalent(
        a,
        b,
        duration_tolerance=0.02,
        keyframe_match_ratio=0.9,
        phash_threshold=6,
        color_correlation=0.95,
    )


def test_videos_zero_duration_rejected_fr10():
    """FR-10: a video with no readable duration is never matched (defensive)."""
    a = _vid(0.0, [0x111], [1.0] * 24, n=1)
    b = _vid(0.0, [0x111], [1.0] * 24, n=1)
    assert not videos_equivalent(
        a,
        b,
        duration_tolerance=0.02,
        keyframe_match_ratio=0.9,
        phash_threshold=6,
        color_correlation=0.95,
    )


# --- FR-9 / FR-11 / NFR-1 / NFR-4: group formation -------------------------- #


def test_singleton_never_forms_group_fr9(run_cfg, make_item):
    """FR-9 AC2: a unique file (singleton bucket) produces no group."""
    items = [make_item("/x/a.jpg", key="solo")]
    groups = form_duplicate_groups(items, run_cfg())
    assert groups == []


def test_two_equivalent_form_one_group_fr9(run_cfg, make_item):
    """FR-9 AC1: ≥2 equivalent items form exactly one group (FR-12: one keeper)."""
    items = [
        make_item("/x/a.jpg", key="dup"),
        make_item("/x/b.jpg", key="dup"),
    ]
    groups = form_duplicate_groups(items, run_cfg())
    assert len(groups) == 1
    assert sorted(m.path for m in groups[0].members) == ["/x/a.jpg", "/x/b.jpg"]


def test_group_members_sorted_by_path_fr11(run_cfg, make_item):
    """FR-11/NFR-4: within a group, members are lexicographically path-sorted."""
    items = [
        make_item("/x/c.jpg", key="dup"),
        make_item("/x/a.jpg", key="dup"),
        make_item("/x/b.jpg", key="dup"),
    ]
    groups = form_duplicate_groups(items, run_cfg())
    assert len(groups) == 1
    assert [m.path for m in groups[0].members] == ["/x/a.jpg", "/x/b.jpg", "/x/c.jpg"]


def test_grouping_is_order_independent_fr11_nfr4(run_cfg, make_item):
    """FR-11/NFR-4: the duplicate partition is stable regardless of input order."""
    base = [
        make_item("/x/a.jpg", key="g1"),
        make_item("/x/b.jpg", key="g1"),
        make_item("/x/c.jpg", key="g2"),
        make_item("/x/d.jpg", key="g2"),
        make_item("/x/e.jpg", key="solo"),
    ]

    def partition(order):
        groups = form_duplicate_groups([base[i] for i in order], run_cfg())
        return sorted([tuple(sorted(m.path for m in g.members)) for g in groups])

    order_a = [0, 1, 2, 3, 4]
    order_b = [4, 3, 2, 1, 0]
    order_c = [2, 0, 4, 1, 3]
    assert partition(order_a) == partition(order_b) == partition(order_c)
    assert partition(order_a) == [("/x/a.jpg", "/x/b.jpg"), ("/x/c.jpg", "/x/d.jpg")]


def test_cross_kind_never_grouped_fr10(run_cfg, make_item):
    """FR-10: detection is media-kind-aware; a photo and a video never group."""
    items = [
        make_item("/x/a.jpg", key="shared", media_kind=MediaKind.PHOTO),
        make_item("/x/a.mp4", key="shared", media_kind=MediaKind.VIDEO),
    ]
    assert form_duplicate_groups(items, run_cfg()) == []


def test_stage2_confirm_prevents_false_group_nfr1(run_cfg):
    """NFR-1: items sharing a signature but failing Stage 2 are NOT grouped."""
    # Same signature string, but matcher detail differs (dimensions) → Stage 1 fails.
    fp_a = _photo(0b1010, 0b1, w=100, h=100)
    fp_b = _photo(0b1010, 0b1, w=80, h=80)
    fp_b = ContentFingerprint(
        signature=fp_a.signature,  # force same bucket
        media_kind=MediaKind.PHOTO,
        detail=fp_b.detail,
    )
    items = [
        _Item(
            path="/x/a.jpg",
            media_kind=MediaKind.PHOTO,
            size_bytes=10,
            capture_date=None,
            mtime=None,
            latitude=None,
            longitude=None,
            signature=fp_a.signature,
            fingerprint=fp_a,
        ),
        _Item(
            path="/x/b.jpg",
            media_kind=MediaKind.PHOTO,
            size_bytes=10,
            capture_date=None,
            mtime=None,
            latitude=None,
            longitude=None,
            signature=fp_b.signature,
            fingerprint=fp_b,
        ),
    ]
    assert form_duplicate_groups(items, run_cfg()) == []


def test_hamming_and_pearson_helpers_fr8():
    """FR-8: primitives the matcher depends on behave correctly at the edges."""
    assert hamming_bits(0, 0) == 0
    assert hamming_bits(0, 0xFFFFFFFFFFFFFFFF) == 64
    assert pearson_correlation([1.0, 2.0, 3.0], [1.0, 2.0, 3.0]) == 1.0
    # Unequal lengths / empty → 0.0 (defensive, never crashes the matcher).
    assert pearson_correlation([], []) == 0.0
    assert pearson_correlation([1.0], [1.0, 2.0]) == 0.0
