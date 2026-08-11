"""SQLite persistence tests — FR-32, FR-33, FR-34, FR-36, FR-37; NFR-12.

SPEC §7/§8.6: history is append-only (a trigger aborts UPDATEs on ``operations``),
``batches.seq`` is globally monotonic + UNIQUE (LIFO), and the store is durable
across restarts (FR-36). Audit records carry each op and its inverse (NFR-12).
"""

from __future__ import annotations

import pytest
import sqlalchemy.exc
from sqlalchemy import text

from domain.model import BatchState, OperationKind, RunConfig
from infra.db import SqliteStores


def _seed_run(stores, run_id="r-1"):
    stores.create_run(run_id, "/src", RunConfig(source_tree="/src"), "2026-01-01T00:00:00Z")
    return run_id


# --- FR-33 / FR-34: monotonic, unique LIFO seq ----------------------------- #


def test_next_batch_seq_is_monotonic_fr33_fr34(stores, make_op, make_batch):
    """FR-33/34: next_batch_seq yields 1, 2, 3 … (globally monotonic LIFO)."""
    rid = _seed_run(stores)
    assert stores.next_batch_seq() == 1
    stores.append_batch(make_batch("b1", rid, 1, [make_op()]), [make_op()])
    assert stores.next_batch_seq() == 2
    stores.append_batch(make_batch("b2", rid, 2, [make_op()]), [make_op()])
    assert stores.next_batch_seq() == 3


def test_batch_seq_is_unique_fr33_fr34(stores, make_op, make_batch):
    """FR-33/34: a duplicate seq is rejected by the UNIQUE constraint."""
    rid = _seed_run(stores)
    stores.append_batch(make_batch("b1", rid, 1, [make_op()]), [make_op()])
    with pytest.raises(sqlalchemy.exc.IntegrityError):
        stores.append_batch(make_batch("b2", rid, 1, [make_op()]), [make_op()])  # reuse seq 1


# --- FR-37: append-only operations ---------------------------------------- #


def test_operations_are_append_only_fr37(stores, make_op):
    """FR-37: the trigger aborts any UPDATE of historical operations rows."""
    rid = _seed_run(stores)
    stores.persist_preview(rid, [], [make_op(seq=1, source="/src/a.jpg", destination="/dst/a.jpg")])
    with pytest.raises(sqlalchemy.exc.IntegrityError):
        with stores._engine.begin() as conn:
            conn.execute(
                text("UPDATE operations SET source=:s WHERE run_id=:r"),
                {"s": "/tampered", "r": rid},
            )


# --- FR-32 / NFR-12: append + audit retrieval ----------------------------- #


def test_append_and_get_batch_records_inverse_nfr12(stores, make_op, make_batch):
    """FR-32/NFR-12: a stored batch round-trips with each op's inverse for audit."""
    rid = _seed_run(stores)
    op = make_op(seq=1, source="/src/a.jpg", destination="/dst/a.jpg")
    stores.append_batch(make_batch("b1", rid, 1, [op]), [op])

    got = stores.get_batch("b1")
    assert got is not None
    assert got.seq == 1
    assert got.state is BatchState.EXECUTED
    got_op = got.operations[0]
    # NFR-12: an auditor can reconstruct every move and its inverse.
    assert got_op.inverse_kind is OperationKind.MOVE
    assert got_op.inverse_source == "/dst/a.jpg"
    assert got_op.inverse_destination == "/src/a.jpg"


def test_get_unknown_batch_returns_none_fr32(stores):
    """FR-32: unknown batch_id → None (endpoint maps this to 404)."""
    assert stores.get_batch("does-not-exist") is None


# --- FR-33 / FR-37: undo projection + LIFO resolution ---------------------- #


def test_mark_undone_excludes_from_latest_fr33_fr37(stores, make_op, make_batch):
    """FR-33/37: an undone batch is retained but excluded from undoLast target."""
    rid = _seed_run(stores)
    stores.append_batch(make_batch("b1", rid, 1, [make_op()]), [make_op()])
    assert stores.latest_executed_batch_id() == "b1"
    stores.mark_undone("b1", "2026-01-02T00:00:00Z")
    # Retained (FR-37) but no longer the latest executed-and-not-undone batch.
    assert stores.latest_executed_batch_id() is None
    assert stores.get_batch("b1").state is BatchState.UNDONE


def test_lifo_latest_resolves_highest_undone_seq_fr33_fr34(stores, make_op, make_batch):
    """FR-33/34: undoLast targets max(seq) among executed-and-not-undone batches."""
    rid = _seed_run(stores)
    stores.append_batch(make_batch("b1", rid, 1, [make_op()]), [make_op()])
    stores.append_batch(make_batch("b2", rid, 2, [make_op()]), [make_op()])
    assert stores.latest_executed_batch_id() == "b2"
    stores.mark_undone("b2", "2026-01-02T00:00:00Z")
    # After undoing the newest, the older executed batch becomes the target.
    assert stores.latest_executed_batch_id() == "b1"


# --- NFR-12: listing with state filter + pagination ----------------------- #


def test_list_and_total_with_state_filter_nfr12(stores, make_op, make_batch):
    """NFR-12: history list/total support state filtering + offset pagination."""
    rid = _seed_run(stores)
    stores.append_batch(make_batch("b1", rid, 1, [make_op()]), [make_op()])
    stores.append_batch(make_batch("b2", rid, 2, [make_op()]), [make_op()])
    stores.mark_undone("b2", "2026-01-02T00:00:00Z")

    assert stores.total() == 2
    assert stores.total(only_state=BatchState.EXECUTED) == 1
    assert stores.total(only_state=BatchState.UNDONE) == 1

    executed = stores.list_batches(limit=10, offset=0, only_state=BatchState.EXECUTED)
    assert [b.batch_id for b in executed] == ["b1"]
    # offset pagination
    paged = stores.list_batches(limit=1, offset=1)
    assert len(paged) == 1


# --- FR-36: durability across restart ------------------------------------- #


def test_history_survives_restart_fr36(tmp_path, make_op, make_batch):
    """FR-36 AC: after a process restart, history is read back from SQLite."""
    db = tmp_path / "restart.db"
    s1 = SqliteStores(db)
    rid = _seed_run(s1)
    s1.append_batch(make_batch("b1", rid, 1, [make_op()]), [make_op()])

    # Simulate a restart: a brand-new store object on the same DB file.
    s2 = SqliteStores(db)
    assert s2.total() == 1
    assert s2.latest_executed_batch_id() == "b1"
    assert s2.get_batch("b1").seq == 1
