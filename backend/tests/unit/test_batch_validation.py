"""Operation-batch validation tests — FR-28, NFR-15.

SPEC §8.5: ``validate_batch`` asserts, before any side effect, that the batch
is collision-free and well-formed. Failure ⇒ refuse and change nothing
(FR-28 AC1). NFR-15: the global invariant that makes execution order-independent.
"""

from __future__ import annotations

import pytest

from domain.batch import validate_batch
from domain.model import OperationKind, ValidationFailed


def _write(root, rel, content=b"x"):
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(content)
    return str(p)


def test_valid_batch_passes_fr28(make_tree, make_op, os_gateway):
    """FR-28: a well-formed, collision-free batch validates without error."""
    root = make_tree()
    ops = [
        make_op(seq=1, source=str(root / "a.jpg"), destination=str(root / "x.jpg")),
        make_op(seq=2, source=str(root / "b.jpg"), destination=str(root / "y.jpg")),
    ]
    validate_batch(ops, root, [], os_gateway)  # no exception


def test_keep_ops_are_not_validated_as_moves_fr28(make_tree, make_op, os_gateway):
    """FR-28: KEEP ops (destination None) are exempt from MOVE checks."""
    root = make_tree()
    ops = [
        make_op(seq=1, kind=OperationKind.KEEP, source=str(root / "a.jpg")),
        make_op(seq=2, source=str(root / "b.jpg"), destination=str(root / "y.jpg")),
    ]
    validate_batch(ops, root, [], os_gateway)


def test_duplicate_destination_rejected_fr28_nfr15(make_tree, make_op, os_gateway):
    """FR-28/NFR-15: two MOVEs resolving to the same destination ⇒ reject."""
    root = make_tree()
    ops = [
        make_op(seq=1, source=str(root / "a.jpg"), destination=str(root / "x.jpg")),
        make_op(seq=2, source=str(root / "b.jpg"), destination=str(root / "x.jpg")),
    ]
    with pytest.raises(ValidationFailed):
        validate_batch(ops, root, [], os_gateway)


def test_destination_colliding_with_source_rejected_nfr15(make_tree, make_op, os_gateway):
    """NFR-15: a destination equal to another op's source ⇒ reject (disjoint sets)."""
    root = make_tree()
    ops = [
        make_op(seq=1, source=str(root / "a.jpg"), destination=str(root / "b.jpg")),
        make_op(seq=2, source=str(root / "b.jpg"), destination=str(root / "c.jpg")),
    ]
    with pytest.raises(ValidationFailed):
        validate_batch(ops, root, [], os_gateway)


def test_destination_existing_on_disk_rejected_fr28(make_tree, make_op, os_gateway):
    """FR-28 AC1: a destination already occupied on disk ⇒ reject before moving."""
    root = make_tree()
    _write(root, "x.jpg")  # pre-existing conflict
    ops = [make_op(seq=1, source=str(root / "a.jpg"), destination=str(root / "x.jpg"))]
    with pytest.raises(ValidationFailed):
        validate_batch(ops, root, [], os_gateway)


def test_ill_formed_inverse_rejected_fr28(make_tree, make_op, os_gateway):
    """FR-28: every MOVE must carry a well-formed inverse (here: inverse_kind≠MOVE)."""
    root = make_tree()
    ops = [
        make_op(
            seq=1,
            source=str(root / "a.jpg"),
            destination=str(root / "x.jpg"),
            inverse_kind=OperationKind.KEEP,  # ill-formed for a MOVE
        )
    ]
    with pytest.raises(ValidationFailed):
        validate_batch(ops, root, [], os_gateway)


def test_destination_outside_allowed_roots_rejected_nfr11_sec12(make_tree, make_op, os_gateway):
    """§12/NFR-11: with an allowlist set, a destination escaping it ⇒ reject."""
    root = make_tree()
    ops = [make_op(seq=1, source=str(root / "a.jpg"), destination="/etc/evil.jpg")]
    with pytest.raises(ValidationFailed):
        validate_batch(ops, root, [str(root)], os_gateway)


def test_validation_failure_changes_nothing_fr28_ac1(make_tree, make_op, os_gateway):
    """FR-28 AC1: a refused batch must not create the destination on disk."""
    root = make_tree()
    _write(root, "x.jpg")
    ops = [make_op(seq=1, source=str(root / "a.jpg"), destination=str(root / "x.jpg"))]
    with pytest.raises(ValidationFailed):
        validate_batch(ops, root, [], os_gateway)
    # Nothing was moved/created beyond the pre-existing file.
    assert (root / "x.jpg").exists()
    assert not (root / "a.jpg").exists()
