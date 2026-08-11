"""Execute + Undo tests — FR-29, FR-31, FR-33, FR-34, FR-35; NFR-3.

These exercise the REAL ``OSFilesystemGateway`` on temp files (the sole mutation
site, BC-8): atomic execute with rollback (FR-29), undo under LIFO (FR-33/34),
and the two undo-safety refusals — external modification (FR-35) and original
source-path occupancy (NFR-3).
"""

from __future__ import annotations

import pytest

from domain.batch import execute_batch
from domain.model import (
    BatchState,
    DestinationOccupied,
    ExternalModification,
    HistoryEmpty,
    LifoViolation,
    RunConfig,
    SourcePathOccupied,
)
from domain.undo import undo_batch


def _seed_run(stores, run_id="r-1"):
    stores.create_run(run_id, "/src", RunConfig(source_tree="/src"), "2026-01-01T00:00:00Z")
    return run_id


# --- FR-29 / NFR-3: atomic execute ----------------------------------------- #


def test_execute_batch_applies_moves_and_records_snapshot_fr29_fr35(make_tree, make_op, os_gateway):
    """FR-29: execute applies MOVEs in seq order; FR-35 snapshots are captured."""
    root = make_tree()
    src = root / "s.jpg"
    src.write_bytes(b"hello")
    dst = root / "out" / "d.jpg"
    op = make_op(seq=1, source=str(src), destination=str(dst))

    executed = execute_batch([op], os_gateway)

    assert not src.exists()
    assert dst.exists() and dst.read_bytes() == b"hello"
    # FR-35 prerequisites stored at execute time for later undo-safety checks.
    assert executed[0].dest_size_at_exec == len(b"hello")
    assert executed[0].dest_fingerprint_at_exec is not None


def test_execute_batch_rolls_back_on_failure_fr29_nfr3(make_tree, make_op, os_gateway):
    """FR-29/NFR-3: a mid-batch failure rolls back already-applied moves in reverse."""
    root = make_tree()
    (root / "out").mkdir()
    s1 = root / "s1.jpg"
    s1.write_bytes(b"a")
    s2 = root / "s2.jpg"
    s2.write_bytes(b"b")
    pre_existing = root / "out" / "y.jpg"
    pre_existing.write_bytes(b"pre")  # collides with op2's destination
    x = root / "out" / "x.jpg"

    op1 = make_op(seq=1, source=str(s1), destination=str(x))
    op2 = make_op(seq=2, source=str(s2), destination=str(pre_existing))

    with pytest.raises(DestinationOccupied):
        execute_batch([op1, op2], os_gateway)

    # op1 was applied then rolled back; op2 never moved.
    assert s1.exists() and s1.read_bytes() == b"a"
    assert not x.exists()
    assert s2.exists()
    assert pre_existing.read_bytes() == b"pre"  # intact


# --- FR-33 / NFR-3: undoLast happy path ----------------------------------- #


def test_undo_last_reverts_moves_fr33_nfr3(
    make_tree, make_op, make_batch, stores, os_gateway, fixed_clock
):
    """FR-33/NFR-3: undoLast inverts the latest batch and moves files back."""
    root = make_tree()
    src = root / "s.jpg"
    src.write_bytes(b"hello")
    dst = root / "quarantine" / "d.jpg"
    op = make_op(seq=1, source=str(src), destination=str(dst))

    executed = execute_batch([op], os_gateway)  # src -> dst
    rid = _seed_run(stores)
    seq = stores.next_batch_seq()
    stores.append_batch(make_batch("b1", rid, seq, executed), executed)

    result = undo_batch("", stores, os_gateway, fixed_clock, require_latest=False)

    assert result.state is BatchState.UNDONE
    assert src.exists() and src.read_bytes() == b"hello"
    assert not dst.exists()


# --- FR-35: external modification refusal --------------------------------- #


def test_undo_refuses_external_modification_fr35(
    make_tree, make_op, make_batch, stores, os_gateway, fixed_clock
):
    """FR-35 AC: if the destination changed since execute, undo is refused + file intact."""
    root = make_tree()
    src = root / "s.jpg"
    src.write_bytes(b"hello")
    dst = root / "quarantine" / "d.jpg"
    op = make_op(seq=1, source=str(src), destination=str(dst))

    executed = execute_batch([op], os_gateway)
    rid = _seed_run(stores)
    stores.append_batch(make_batch("b1", rid, stores.next_batch_seq(), executed), executed)

    dst.write_bytes(b"changed-by-someone")  # external modification

    with pytest.raises(ExternalModification):
        undo_batch("", stores, os_gateway, fixed_clock, require_latest=False)
    assert dst.exists()  # left intact, not moved back


# --- NFR-3: original source-path occupancy refusal ------------------------ #


def test_undo_refuses_when_source_path_occupied_nfr3(
    make_tree, make_op, make_batch, stores, os_gateway, fixed_clock
):
    """NFR-3/§8.6: if the original source path is now occupied, undo is refused."""
    root = make_tree()
    src = root / "s.jpg"
    src.write_bytes(b"hello")
    dst = root / "quarantine" / "d.jpg"
    op = make_op(seq=1, source=str(src), destination=str(dst))

    executed = execute_batch([op], os_gateway)
    rid = _seed_run(stores)
    stores.append_batch(make_batch("b1", rid, stores.next_batch_seq(), executed), executed)

    src.write_bytes(b"a new capture landed here")  # occupy the original source path

    with pytest.raises(SourcePathOccupied):
        undo_batch("", stores, os_gateway, fixed_clock, require_latest=False)
    assert src.read_bytes() == b"a new capture landed here"  # occupant intact
    assert dst.exists()  # not moved back


# --- FR-34 / FR-33: LIFO discipline + empty history ------------------------ #


def test_undo_specific_requires_latest_fr34(stores, make_op, make_batch, os_gateway, fixed_clock):
    """FR-34 AC: undo(batch_id) refuses unless batch_id is the latest non-undone."""
    rid = _seed_run(stores)
    stores.append_batch(make_batch("b1", rid, 1, [make_op()]), [make_op()])
    stores.append_batch(make_batch("b2", rid, 2, [make_op()]), [make_op()])

    # b1 is not the latest (b2 is) → refused before any filesystem touch.
    with pytest.raises(LifoViolation):
        undo_batch("b1", stores, os_gateway, fixed_clock, require_latest=True)


def test_undo_last_empty_history_fr33(stores, os_gateway, fixed_clock):
    """FR-33: undoLast on an empty history ⇒ HistoryEmpty."""
    _seed_run(stores)  # run exists, but no batches
    with pytest.raises(HistoryEmpty):
        undo_batch("", stores, os_gateway, fixed_clock, require_latest=False)
