"""Confirm-time destination re-resolution — "move into an existing folder; if a
file already exists, append to the file name" instead of failing validation.

Leftovers in the quarantine dir (e.g. from an interrupted earlier run) must not
block a new Move: conflicting destinations get the plan-time collision suffix
(" (<c>)" before the extension), inverses stay correct for undo, and the
pre-existing file is never overwritten.
"""

from __future__ import annotations

from pathlib import Path

from domain.batch import execute_batch, resolve_existing_destinations, validate_batch
from domain.model import OperationKind


def _conflicting_op(make_op, tmp_path: Path):
    """A MOVE op whose destination file already exists on disk."""
    dest_dir = tmp_path / "dupes-found"
    dest_dir.mkdir(exist_ok=True)
    (dest_dir / "a dupe-1.jpg").write_bytes(b"pre-existing leftover")
    return make_op(
        seq=1, source=str(tmp_path / "a.jpg"), destination=str(dest_dir / "a dupe-1.jpg")
    )


def test_existing_destination_gets_suffix(make_op, os_gateway, tmp_path):
    op = _conflicting_op(make_op, tmp_path)
    resolve_existing_destinations([op], os_gateway)
    assert op.destination.endswith("a dupe-1 (2).jpg")
    # Inverse follows the final destination so undo restores correctly.
    assert op.inverse_source == op.destination
    assert op.inverse_destination == op.source


def test_free_destination_unchanged(make_op, os_gateway, tmp_path):
    dest_dir = tmp_path / "dupes-found"
    dest_dir.mkdir()
    op = make_op(seq=1, source=str(tmp_path / "a.jpg"), destination=str(dest_dir / "a dupe-1.jpg"))
    resolve_existing_destinations([op], os_gateway)
    assert op.destination.endswith("a dupe-1.jpg")  # no conflict → untouched


def test_resolve_uses_higher_suffix_when_two_conflicts(make_op, os_gateway, tmp_path):
    dest_dir = tmp_path / "dupes-found"
    dest_dir.mkdir()
    (dest_dir / "a dupe-1.jpg").write_bytes(b"one")
    (dest_dir / "a dupe-1 (2).jpg").write_bytes(b"two")
    op = make_op(seq=1, source=str(tmp_path / "a.jpg"), destination=str(dest_dir / "a dupe-1.jpg"))
    resolve_existing_destinations([op], os_gateway)
    assert op.destination.endswith("a dupe-1 (3).jpg")


def test_resolve_then_validate_execute_roundtrip(make_op, os_gateway, tmp_path):
    """The full confirm path: a pre-existing conflict no longer fails validation;
    the move lands beside it under an appended name and nothing is overwritten."""
    op = _conflicting_op(make_op, tmp_path)
    (tmp_path / "a.jpg").write_bytes(b"new content")

    resolve_existing_destinations([op], os_gateway)
    root = tmp_path.resolve()
    validate_batch([op], root, [], os_gateway)  # must NOT raise now
    executed = execute_batch([op], os_gateway)

    dest_dir = tmp_path / "dupes-found"
    assert (dest_dir / "a dupe-1.jpg").read_bytes() == b"pre-existing leftover"  # untouched
    assert (dest_dir / "a dupe-1 (2).jpg").read_bytes() == b"new content"  # moved beside it
    assert not (tmp_path / "a.jpg").exists()
    assert executed[0].kind is OperationKind.MOVE


def test_two_ops_same_destination_both_resolve(make_op, os_gateway, tmp_path):
    """Batch-internal collisions (two ops targeting one name) also re-resolve."""
    dest_dir = tmp_path / "dupes-found"
    dest_dir.mkdir()
    a = make_op(seq=1, source=str(tmp_path / "a.jpg"), destination=str(dest_dir / "x dupe-1.jpg"))
    b = make_op(seq=2, source=str(tmp_path / "b.jpg"), destination=str(dest_dir / "x dupe-1.jpg"))
    resolve_existing_destinations([a, b], os_gateway)
    assert len({a.destination, b.destination}) == 2
    assert {Path(a.destination).name, Path(b.destination).name} == {
        "x dupe-1.jpg",
        "x dupe-1 (2).jpg",
    }
