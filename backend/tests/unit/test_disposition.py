"""Disposition & quarantine tests — FR-22, FR-23, FR-24, FR-25, FR-26, FR-27.

SPEC §8.4: ``plan_operations`` numbers dupes, flatten-relocates them to the
quarantine dir, resolves filename collisions, relocates sidecars, and
disambiguates organization-side collisions. Built over real temp files so the
gateway's on-disk ``exists``/``list_dir`` behave realistically.
"""

from __future__ import annotations

from pathlib import PurePath

from adapters.geocode import OfflineGeocoder
from domain.detector import form_duplicate_groups
from domain.disposition import plan_operations
from domain.model import OperationKind, OrganizationMode

GEO = OfflineGeocoder()


def _write(root, rel, content=b"x"):
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(content)
    return str(p)


def _plan(root, items, config, os_gateway):
    groups = form_duplicate_groups(items, config)
    ops = plan_operations(items, groups, config, root, os_gateway, GEO)
    return groups, ops


# --- FR-23 / FR-24: dupe numbering + grammar ------------------------------- #


def test_dupe_numbering_per_group_path_sorted_fr23_fr24(make_tree, make_item, run_cfg, os_gateway):
    """FR-23/24 AC: non-keepers labeled dupe-1, dupe-2 … in path order (A4)."""
    root = make_tree()
    paths = [_write(root, "a.jpg"), _write(root, "b.jpg"), _write(root, "c.jpg")]
    items = [make_item(p, key="dup") for p in paths]
    _, ops = _plan(root, items, run_cfg(source_tree=str(root)), os_gateway)

    moves = {op.source: op for op in ops if op.kind is OperationKind.MOVE}
    keeps = {op.source: op for op in ops if op.kind is OperationKind.KEEP}

    # FR-12: exactly one keeper (min path under Original + absent dates).
    assert keeps[paths[0]].is_keeper is True
    b, c = moves[paths[1]], moves[paths[2]]
    assert b.dupe_label == "dupe-1"
    assert c.dupe_label == "dupe-2"
    # FR-23 grammar: "<stem> dupe-<n>.<ext>"
    assert PurePath(b.destination).name == "b dupe-1.jpg"
    assert PurePath(c.destination).name == "c dupe-2.jpg"
    # FR-25: flatten — quarantined directly under dupes-found/, no subdir prefix.
    assert PurePath(b.destination).parent.name == "dupes-found"


def test_dupes_relocated_regardless_of_mode_fr21(make_tree, make_item, run_cfg, os_gateway):
    """FR-20/21: duplicates are quarantined even under ByDate; keeper is organized."""
    root = make_tree()
    a = _write(root, "a.jpg")  # earliest capture → keeper
    b = _write(root, "b.jpg")  # dupe
    items = [
        make_item(a, key="dup", capture="2026-03-10T08:00:00"),
        make_item(b, key="dup", capture="2026-03-15T08:00:00"),
    ]
    cfg = run_cfg(source_tree=str(root), organization_mode=OrganizationMode.BY_DATE)
    _, ops = _plan(root, items, cfg, os_gateway)

    keeper_op = next(op for op in ops if op.source == a)
    dupe_op = next(op for op in ops if op.source == b)
    # Keeper organized into the date bucket (FR-18), no dupe label.
    assert keeper_op.is_keeper is True
    assert keeper_op.dupe_label is None
    assert "2026" in PurePath(keeper_op.destination).parts
    # Dupe quarantined regardless of mode (FR-21).
    assert dupe_op.is_keeper is False
    assert dupe_op.dupe_label == "dupe-1"
    assert PurePath(dupe_op.destination).parent.name == "dupes-found"


# --- FR-26: quarantine collision resolution -------------------------------- #


def test_quarantine_collision_counter_fr26(make_tree, make_item, run_cfg, os_gateway):
    """FR-26 AC: a pre-existing conflicting file → ' (<c>)' counter from 2."""
    root = make_tree()
    _write(root, "a.jpg")
    _write(root, "b.jpg")
    # Pre-create exactly the name the dupe would take.
    _write(root, "dupes-found/b dupe-1.jpg", b"pre-existing")
    items = [
        make_item(str(root / "a.jpg"), key="dup"),
        make_item(str(root / "b.jpg"), key="dup"),
    ]
    _, ops = _plan(root, items, run_cfg(source_tree=str(root)), os_gateway)
    dupe_op = next(op for op in ops if op.source.endswith("b.jpg"))
    assert PurePath(dupe_op.destination).name == "b dupe-1 (2).jpg"


# --- FR-27 / A13: sidecar relocation --------------------------------------- #


def test_sidecar_relocated_with_dupe_fr27(make_tree, make_item, run_cfg, os_gateway):
    """FR-27 AC1: a companion sidecar is moved alongside its dupe (default on)."""
    root = make_tree()
    _write(root, "a.jpg")
    _write(root, "b.jpg")
    _write(root, "b.xmp")  # sidecar companion of the dupe
    items = [
        make_item(str(root / "a.jpg"), key="dup"),
        make_item(str(root / "b.jpg"), key="dup"),
    ]
    _, ops = _plan(root, items, run_cfg(source_tree=str(root)), os_gateway)
    sidecar_ops = [op for op in ops if op.kind is OperationKind.MOVE and op.source.endswith(".xmp")]
    assert len(sidecar_ops) == 1
    assert PurePath(sidecar_ops[0].destination).name == "b dupe-1.xmp"


def test_sidecar_relocation_disabled_fr27_ac2(make_tree, make_item, run_cfg, os_gateway):
    """FR-27 AC2: with sidecar_relocation=false, only the media file moves."""
    root = make_tree()
    _write(root, "a.jpg")
    _write(root, "b.jpg")
    _write(root, "b.xmp")
    items = [
        make_item(str(root / "a.jpg"), key="dup"),
        make_item(str(root / "b.jpg"), key="dup"),
    ]
    cfg = run_cfg(source_tree=str(root), sidecar_relocation=False)
    _, ops = _plan(root, items, cfg, os_gateway)
    assert not any(op.source.endswith(".xmp") for op in ops)


# --- FR-22 / A15: organization-side collision ------------------------------ #


def test_organization_collision_counter_fr22(make_tree, make_item, run_cfg, os_gateway):
    """FR-22 AC: two retained files resolving to the same dest → ' (<c>)' on the keeper name."""
    root = make_tree()
    _write(root, "sub1/x.jpg")
    _write(root, "sub2/x.jpg")
    items = [
        make_item(str(root / "sub1/x.jpg"), key="k1", capture="2026-03-15T08:00:00"),
        make_item(str(root / "sub2/x.jpg"), key="k2", capture="2026-03-15T08:00:00"),
    ]
    cfg = run_cfg(source_tree=str(root), organization_mode=OrganizationMode.BY_DATE)
    _, ops = _plan(root, items, cfg, os_gateway)
    names = sorted(PurePath(op.destination).name for op in ops if op.kind is OperationKind.MOVE)
    assert names == ["x (2).jpg", "x.jpg"]
    # Both land in the same date bucket.
    for op in ops:
        if op.kind is OperationKind.MOVE:
            assert PurePath(op.destination).parent.name == "2026-03"


# --- FR-28 / NFR-4: deterministic seq ordering ----------------------------- #


def test_operations_have_deterministic_seq_order_nfr4(make_tree, make_item, run_cfg, os_gateway):
    """NFR-4: ops carry 1-based seq ordered by source path (deterministic plan)."""
    root = make_tree()
    paths = [_write(root, "a.jpg"), _write(root, "b.jpg")]
    items = [make_item(p, key="dup") for p in paths]
    _, ops = _plan(root, items, run_cfg(source_tree=str(root)), os_gateway)
    assert [op.seq for op in ops] == list(range(1, len(ops) + 1))
    assert [op.source for op in ops] == sorted(op.source for op in ops)
