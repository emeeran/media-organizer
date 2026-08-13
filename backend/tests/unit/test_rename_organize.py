"""Organize-by-extension + rename schemes — items 9.3 / 9.4 / 9.5 / 9.6.

Covers the new ``OrganizationMode.BY_EXTENSION`` (Photos/Videos/RAW/Other) and
the rename schemes applied to retained files: by date (9.6), by location (9.4),
by custom name (9.5), with 2-digit per-group increments, composing with the
folder mode, and rename-in-place. Also pins the dupe ``dupe-N`` + flat
``dupes-found/`` behavior (items 8.3/8.4) against a rename run, and exercises
the offline ``OfflineGeocoder`` (``reverse_place`` + 50 km cap).
"""

from __future__ import annotations

from pathlib import PurePath

import pytest

from adapters.geocode import OfflineGeocoder
from domain.detector import form_duplicate_groups
from domain.disposition import plan_operations
from domain.model import MediaKind, OperationKind, OrganizationMode, RenameScheme

GEO = OfflineGeocoder()


def _write(root, rel, content=b"x"):
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(content)
    return str(p)


def _plan(root, items, config, os_gateway):
    groups = form_duplicate_groups(items, config)
    ops = plan_operations(items, groups, config, root, os_gateway, GEO)
    return ops


# --- 9.3: organize by extension (category folders) ------------------------- #


def test_byextension_categories_93(make_tree, make_item, run_cfg, os_gateway):
    """Item 9.3: photos→Photos/, videos→Videos/, RAW→RAW/."""
    root = make_tree()
    items = [
        make_item(_write(root, "a.jpg"), key="k1"),
        make_item(_write(root, "b.mp4"), key="k2", media_kind=MediaKind.VIDEO),
        make_item(_write(root, "c.cr2"), key="k3"),  # RAW photo
    ]
    cfg = run_cfg(source_tree=str(root), organization_mode=OrganizationMode.BY_EXTENSION)
    ops = {op.source: op for op in _plan(root, items, cfg, os_gateway)}
    assert PurePath(ops[str(root / "a.jpg")].destination).parent.name == "Photos"
    assert PurePath(ops[str(root / "b.mp4")].destination).parent.name == "Videos"
    assert PurePath(ops[str(root / "c.cr2")].destination).parent.name == "RAW"


# --- 9.6: rename by date --------------------------------------------------- #


def test_rename_by_date_96(make_tree, make_item, run_cfg, os_gateway):
    """Item 9.6: two files dated 2026-10-13 → 'Oct 13 2026 01/02.jpg'."""
    root = make_tree()
    a = _write(root, "a.jpg")
    b = _write(root, "b.jpg")
    items = [
        make_item(a, key="k1", capture="2026-10-13T09:00:00"),
        make_item(b, key="k2", capture="2026-10-13T10:00:00"),
    ]
    cfg = run_cfg(source_tree=str(root), rename_scheme=RenameScheme.DATE)
    names = sorted(PurePath(op.destination).name for op in _plan(root, items, cfg, os_gateway))
    assert names == ["Oct 13 2026 01.jpg", "Oct 13 2026 02.jpg"]


def test_rename_by_date_per_group_increment(make_tree, make_item, run_cfg, os_gateway):
    """Increment restarts per date group."""
    root = make_tree()
    dates = ["2026-10-13", "2026-10-13", "2026-10-14", "2026-10-14"]
    items = [
        make_item(_write(root, f"{c}.jpg"), key=f"k{i}", capture=dates[i] + "T09:00:00")
        for i, c in enumerate("abcd")
    ]
    cfg = run_cfg(source_tree=str(root), rename_scheme=RenameScheme.DATE)
    names = sorted(PurePath(op.destination).name for op in _plan(root, items, cfg, os_gateway))
    assert names == [
        "Oct 13 2026 01.jpg",
        "Oct 13 2026 02.jpg",
        "Oct 14 2026 01.jpg",
        "Oct 14 2026 02.jpg",
    ]


# --- 9.4: rename by location ----------------------------------------------- #


def test_rename_by_location_94(make_tree, make_item, run_cfg, os_gateway):
    """Item 9.4: NYC GPS → 'New York City - New York 01.jpg'; no-GPS keeps name."""
    root = make_tree()
    nyc = make_item(_write(root, "nyc.jpg"), key="k1", lat=40.7128, lon=-74.0060)
    nogps = make_item(_write(root, "plain.jpg"), key="k2")  # no GPS → not renamed
    cfg = run_cfg(source_tree=str(root), rename_scheme=RenameScheme.LOCATION)
    ops = {op.source: op for op in _plan(root, [nyc, nogps], cfg, os_gateway)}
    assert PurePath(ops[nyc.path].destination).name == "New York City - New York 01.jpg"
    # No-GPS file is unchanged in place → KEEP (no rename).
    assert ops[nogps.path].kind is OperationKind.KEEP


def test_rename_by_location_unknown_keeps_name(make_tree, make_item, run_cfg, os_gateway):
    """A GPS point > 50 km from any city resolves to None → file keeps its name."""
    root = make_tree()
    mid_ocean = make_item(_write(root, "sea.jpg"), key="k1", lat=0.0, lon=0.0)
    cfg = run_cfg(source_tree=str(root), rename_scheme=RenameScheme.LOCATION)
    ops = {op.source: op for op in _plan(root, [mid_ocean], cfg, os_gateway)}
    assert ops[mid_ocean.path].kind is OperationKind.KEEP  # no rename, in place


# --- 9.5: rename by custom name -------------------------------------------- #


def test_rename_by_custom_95(make_tree, make_item, run_cfg, os_gateway):
    """Item 9.5: custom name 'Trip' → 'Trip 01/02.jpg'."""
    root = make_tree()
    items = [make_item(_write(root, f"{c}.jpg"), key=f"k{i}") for i, c in enumerate("ab")]
    cfg = run_cfg(
        source_tree=str(root), rename_scheme=RenameScheme.CUSTOM, rename_custom_name="Trip"
    )
    names = sorted(PurePath(op.destination).name for op in _plan(root, items, cfg, os_gateway))
    assert names == ["Trip 01.jpg", "Trip 02.jpg"]


# --- compose: folder mode + rename ----------------------------------------- #


def test_rename_composes_with_bydate(make_tree, make_item, run_cfg, os_gateway):
    """Rename composes with the folder mode: date folders AND renamed files."""
    root = make_tree()
    a = make_item(_write(root, "a.jpg"), key="k1", capture="2026-10-13T09:00:00")
    cfg = run_cfg(
        source_tree=str(root),
        organization_mode=OrganizationMode.BY_DATE,
        rename_scheme=RenameScheme.DATE,
    )
    op = next(iter(_plan(root, [a], cfg, os_gateway)))
    assert op.kind is OperationKind.MOVE
    assert "2026" in PurePath(op.destination).parts  # date folder
    assert PurePath(op.destination).name == "Oct 13 2026 01.jpg"  # renamed


def test_rename_inplace_creates_move(make_tree, make_item, run_cfg, os_gateway):
    """InPlace + rename → a MOVE (rename) in the same directory."""
    root = make_tree()
    a = make_item(_write(root, "a.jpg"), key="k1", capture="2026-10-13T09:00:00")
    cfg = run_cfg(source_tree=str(root), rename_scheme=RenameScheme.DATE)
    op = next(iter(_plan(root, [a], cfg, os_gateway)))
    assert op.kind is OperationKind.MOVE
    assert PurePath(op.destination).parent == PurePath(a.path).parent
    assert PurePath(op.destination).name == "Oct 13 2026 01.jpg"


# --- 8.3/8.4 regression: dupes keep dupe-N even under rename --------------- #


def test_dupes_keep_dupe_label_under_rename_83_84(make_tree, make_item, run_cfg, os_gateway):
    """Items 8.3/8.4: dupes are still labeled dupe-N + flattened when renaming."""
    root = make_tree()
    a = _write(root, "a.jpg")  # keeper (earliest)
    b = _write(root, "b.jpg")  # dupe
    items = [
        make_item(a, key="dup", capture="2026-10-13T08:00:00"),
        make_item(b, key="dup", capture="2026-10-13T12:00:00"),
    ]
    cfg = run_cfg(source_tree=str(root), rename_scheme=RenameScheme.DATE)
    dupe_op = next(op for op in _plan(root, items, cfg, os_gateway) if op.source == b)
    assert dupe_op.dupe_label == "dupe-1"
    assert PurePath(dupe_op.destination).name == "b dupe-1.jpg"  # NOT the date rename
    assert PurePath(dupe_op.destination).parent.name == "dupes-found"  # flat


# --- OfflineGeocoder ------------------------------------------------------- #


@pytest.mark.parametrize(
    "lat,lon,city,region,country",
    [
        (40.7128, -74.0060, "New York City", "New York", "US"),
        (51.5074, -0.1278, "London", "England", "GB"),
    ],
)
def test_offline_geocoder_reverse_place(lat, lon, city, region, country):
    place = GEO.reverse_place(lat, lon)
    assert place is not None
    assert place.city == city
    assert place.region == region
    assert place.country == country


def test_offline_geocoder_far_returns_none():
    """A point > 50 km from any city resolves to None (FR-19 AC2)."""
    assert GEO.reverse_place(0.0, 0.0) is None  # mid-ocean, 577 km to nearest
    assert GEO.reverse(-80.0, -170.0) is None
