from __future__ import annotations

from pathlib import Path

from domain.model import (
    Operation,
    OperationKind,
    ValidationFailed,
)
from domain.organization import is_within
from domain.ports import FilesystemGateway


def validate_batch(
    ops: list[Operation], root: Path, allowed_roots: list[str], gateway: FilesystemGateway
) -> None:
    """Pre-side-effect validation (FR-28). Raises ValidationFailed on any breach."""
    destinations: dict[str, Operation] = {}
    sources: set[str] = set()
    for op in ops:
        if op.kind is OperationKind.MOVE:
            if op.destination is None:
                raise ValidationFailed(f"MOVE op missing destination: {op.source}")
            # (a) global destination uniqueness (FR-26/22, NFR-15)
            if op.destination in destinations:
                raise ValidationFailed(
                    "duplicate destination",
                    details={
                        "destination": op.destination,
                        "sources": [destinations[op.destination].source, op.source],
                    },
                )
            destinations[op.destination] = op
            # (d) destination rooted under an allowed root
            if not _under_allowed_root(Path(op.destination), root, allowed_roots):
                raise ValidationFailed(
                    "destination outside allowed roots", details={"destination": op.destination}
                )
            # (c) well-formed inverse
            if (
                op.inverse_kind is not OperationKind.MOVE
                or not op.inverse_source
                or not op.inverse_destination
            ):
                raise ValidationFailed(f"ill-formed inverse for {op.source}")
        sources.add(op.source)

    for op in ops:
        if op.kind is OperationKind.MOVE and op.destination is not None:
            # NFR-15 invariant: destinations are disjoint from sources.
            if op.destination in sources:
                raise ValidationFailed(
                    "destination collides with a source path",
                    details={"destination": op.destination},
                )
            # (b) no collision with a pre-existing on-disk path (sources are disjoint,
            # so any existing file at a destination is a true conflict).
            if gateway.exists(op.destination):
                raise ValidationFailed(
                    "destination already exists on disk", details={"destination": op.destination}
                )


def _under_allowed_root(path: Path, root: Path, allowed_roots: list[str]) -> bool:
    if not allowed_roots:
        return True  # allowlist not configured (dev); production must set ALLOWED_ROOTS
    for allowed in allowed_roots:
        if is_within(path, Path(allowed)):
            return True
    return False


def execute_batch(ops: list[Operation], gateway: FilesystemGateway) -> list[Operation]:
    """Apply MOVEs in seq order; on failure roll back via inverses (FR-29, NFR-3).

    Returns ops with the undo-safety snapshot (dest_size_at_exec /
    dest_fingerprint_at_exec) populated. Rollback is best-effort for already-applied
    moves. The gateway refuses to overwrite an existing destination (NFR-3).
    """
    ordered = sorted(ops, key=lambda o: o.seq)
    applied: list[Operation] = []
    try:
        for op in ordered:
            if op.kind is OperationKind.KEEP:
                continue
            assert op.destination is not None
            gateway.move(op.source, op.destination)
            op.dest_size_at_exec = gateway.size(op.destination)
            op.dest_fingerprint_at_exec = gateway.quick_fingerprint(op.destination)
            applied.append(op)
    except Exception:
        # Roll back already-applied ops in reverse seq order (FR-29).
        for done in reversed(applied):
            try:
                # done.destination -> done.source (the inverse). Source was vacated
                # moments ago by the forward move, so moving back is safe here.
                gateway.move(done.destination, done.source)  # type: ignore[arg-type]
            except Exception:
                # Best-effort rollback; the failure is surfaced via the raised error.
                pass
        raise
    return ordered
