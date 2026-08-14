from __future__ import annotations

from collections.abc import Callable

from domain.model import ContentFingerprint, DuplicateGroup, MediaKind, RunConfig, _Item
from domain.ports import FilesystemGateway


def hamming_bits(a: int, b: int) -> int:
    """Hamming distance between two integer hashes (§8.1.1)."""
    return bin((a ^ b) & 0xFFFFFFFFFFFFFFFF).count("1")


def pearson_correlation(x: list[float], y: list[float]) -> float:
    """Pearson correlation of two equal-length vectors (§8.1.1 histogram gate)."""
    n = len(x)
    if n == 0 or n != len(y):
        return 0.0
    sx = sum(x)
    sy = sum(y)
    m1 = sx / n
    m2 = sy / n
    num = sum((xi - m1) * (yi - m2) for xi, yi in zip(x, y, strict=True))
    dx = sum((xi - m1) ** 2 for xi in x)
    dy = sum((yi - m2) ** 2 for yi in y)
    denom = (dx * dy) ** 0.5
    if denom == 0:
        # Zero variance (constant vector): identical ⇒ perfectly correlated (1.0),
        # otherwise undefined ⇒ 0.0. Handles uniform-image duplicates (§8.1.1).
        return 1.0 if x == y else 0.0
    return num / denom


def photos_equivalent(
    a: ContentFingerprint,
    b: ContentFingerprint,
    *,
    phash_threshold: int,
    ahash_threshold: int,
    histogram_correlation: float,
) -> bool:
    """Two-stage photo matcher (§8.1.1). Conservative conjunction (NFR-1)."""
    da, db = a.detail, b.detail
    if (da.get("w"), da.get("h")) != (db.get("w"), db.get("h")):
        return False
    if hamming_bits(int(da["phash"]), int(db["phash"])) > phash_threshold:
        return False  # Stage 1
    if hamming_bits(int(da["ahash"]), int(db["ahash"])) > ahash_threshold:
        return False  # Stage 2a
    corr = pearson_correlation(list(da["histogram"]), list(db["histogram"]))
    return corr >= histogram_correlation  # Stage 2b


def videos_equivalent(
    a: ContentFingerprint,
    b: ContentFingerprint,
    *,
    duration_tolerance: float,
    keyframe_match_ratio: float,
    phash_threshold: int,
    color_correlation: float,
) -> bool:
    """Two-stage video matcher over sampled keyframes (§8.1.2)."""
    da, db = a.detail, b.detail
    dur_a, dur_b = float(da.get("duration") or 0), float(db.get("duration") or 0)
    if dur_a <= 0 or dur_b <= 0:
        return False
    if abs(dur_a - dur_b) / max(dur_a, dur_b) > duration_tolerance:
        return False  # Stage 1
    if da.get("n") != db.get("n"):
        return False
    kf_a, kf_b = list(da["keyframes"]), list(db["keyframes"])
    matching = sum(
        1
        for x, y in zip(kf_a, kf_b, strict=True)
        if hamming_bits(int(x), int(y)) <= phash_threshold
    )
    if matching / len(kf_a) < keyframe_match_ratio:
        return False  # Stage 2a
    corr = pearson_correlation(list(da["color_histogram"]), list(db["color_histogram"]))
    return corr >= color_correlation  # Stage 2b


def exact_duplicate_groups(
    items: list[_Item],
    gateway: FilesystemGateway,
    id_provider: Callable[[], str] | None = None,
) -> tuple[list[DuplicateGroup], set[str]]:
    """Group byte-identical items via full-file md5 — no perceptual pass needed.

    Returns (groups, member_paths). Byte-identity is a stronger signal than any
    perceptual hash, so exact groups skip the fingerprint/decode stage entirely
    (the NAS-backup case: thousands of copies never hit Pillow/PyAV).
    """
    by_hash: dict[tuple[str, str, str], list[_Item]] = {}
    for it in items:
        h = _full_file_md5(gateway, it.path)
        by_hash.setdefault((it.media_kind.value, str(it.size_bytes), h), []).append(it)

    groups: list[DuplicateGroup] = []
    member_paths: set[str] = set()
    idx = 0
    for (kind_val, _size, _h), members in by_hash.items():
        if len(members) < 2:
            continue
        idx += 1
        members = sorted(members, key=lambda m: m.path)
        member_paths.update(m.path for m in members)
        groups.append(
            DuplicateGroup(
                group_id=(id_provider() if id_provider else f"exact-{idx:06d}"),
                signature=f"md5:{idx}",
                media_kind=MediaKind(kind_val),
                members=members,
            )
        )
    groups.sort(key=lambda g: g.members[0].path)
    return groups, member_paths


def _full_file_md5(gateway: FilesystemGateway, path: str) -> str:
    """Streamed full-file md5 (exact means exact — not the 64 KiB quick fingerprint)."""
    import hashlib

    md5 = hashlib.md5()  # nosec: B324 — dupe bucketing, not cryptographic
    with open(path, "rb") as f:  # noqa: SIM115 — gateway has no read; fine here
        for chunk in iter(lambda: f.read(1 << 20), b""):
            md5.update(chunk)
    return md5.hexdigest()


def form_duplicate_groups(
    items: list[_Item],
    config: RunConfig,
    id_provider: Callable[[], str] | None = None,
) -> list[DuplicateGroup]:
    """Group items into duplicate clusters via the two-stage matcher (§8.1.3).

    Bucketing uses the canonical signature, then a confirm pass removes pairs that
    fail Stage 2 (NFR-1). Cross-kind comparison is never attempted (FR-10).
    """
    # First pass: candidate buckets by (kind, signature).
    candidates: dict[tuple[str, str], list[_Item]] = {}
    for it in items:
        candidates.setdefault((it.media_kind.value, it.signature), []).append(it)

    def uf_find(parent: list[int], i: int) -> int:
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    def uf_union(parent: list[int], i: int, j: int) -> None:
        ri, rj = uf_find(parent, i), uf_find(parent, j)
        if ri != rj:
            parent[ri] = rj

    groups: list[DuplicateGroup] = []
    idx = 0
    for (kind_val, sig), members in candidates.items():
        if len(members) < 2:
            continue
        members_sorted = sorted(members, key=lambda m: m.path)
        # Confirm pass: union-find over members that pass the two-stage matcher.
        parent = list(range(len(members_sorted)))

        for i in range(len(members_sorted)):
            for j in range(i + 1, len(members_sorted)):
                mi, mj = members_sorted[i], members_sorted[j]
                if mi.media_kind is MediaKind.PHOTO:
                    equiv = photos_equivalent(
                        mi.fingerprint,
                        mj.fingerprint,
                        phash_threshold=config.photo_phash_threshold,
                        ahash_threshold=config.photo_ahash_threshold,
                        histogram_correlation=config.photo_histogram_correlation,
                    )
                else:
                    equiv = videos_equivalent(
                        mi.fingerprint,
                        mj.fingerprint,
                        duration_tolerance=config.video_duration_tolerance,
                        keyframe_match_ratio=config.video_keyframe_match_ratio,
                        phash_threshold=config.photo_phash_threshold,
                        color_correlation=config.video_color_histogram_correlation,
                    )
                if equiv:
                    uf_union(parent, i, j)

        clusters: dict[int, list[_Item]] = {}
        for i, m in enumerate(members_sorted):
            clusters.setdefault(uf_find(parent, i), []).append(m)
        for cluster in clusters.values():
            if len(cluster) < 2:
                continue
            idx += 1
            groups.append(
                DuplicateGroup(
                    group_id=(id_provider() if id_provider else f"g-{idx:06d}"),
                    signature=sig,
                    media_kind=MediaKind(kind_val),
                    members=sorted(cluster, key=lambda m: m.path),
                )
            )
    # Deterministic group order by member path (NFR-4).
    groups.sort(key=lambda g: g.members[0].path)
    return groups
