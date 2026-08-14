from __future__ import annotations

from pathlib import Path

from domain.disposition import _norm_key, _resolve_collision, _split_name
from domain.model import (
    Operation,
    OperationKind,
    ValidationFailed,
)
from domain.organization import is_within
from domain.ports import FilesystemGateway


def resolve_existing_destinations(
    operations: list[Operation], gateway: FilesystemGateway
) -> list[Operation]:
    """Re-resolve MOVE destinations that already exist on disk at confirm time.

    The plan resolves collisions when it is built; destination files that
    appeared since then (e.g. leftovers from an interrupted earlier run) would
    otherwise fail validation. Instead of refusing, each conflicting destination
    is re-resolved with the plan-time collision grammar — `` (<c>)`` appended
    before the extension until unique within the batch and on disk — so the move
    proceeds into the existing folder without ever overwriting (NFR-3). Inverse
    sources follow the final destinations so undo still restores every file.
    """
    used: set[str] = set()  # case-folded keys (SMB destinations are case-insensitive)
    for op in sorted(operations, key=lambda o: o.seq):
        if op.kind is not OperationKind.MOVE or op.destination is None:
            continue
        dest = Path(op.destination)
        stem, ext_raw = _split_name(dest.name)
        filename = _resolve_collision(stem, ext_raw, dest.parent, used, gateway)
        new_destination = str(dest.parent / filename)
        if new_destination != op.destination:
            op.destination = new_destination
            op.inverse_source = new_destination
    return operations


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
            # (a) global destination uniqueness (FR-26/22, NFR-15) — case-folded:
            # SMB destinations are case-insensitive, so names differing only by
            # case would collide on disk despite differing as strings.
            key = _norm_key(op.destination)
            if key in destinations:
                raise ValidationFailed(
                    "duplicate destination",
                    details={
                        "destination": op.destination,
                        "sources": [destinations[key].source, op.source],
                    },
                )
            destinations[key] = op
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
        sources.add(_norm_key(op.source))

    for op in ops:
        if op.kind is OperationKind.MOVE and op.destination is not None:
            # NFR-15 invariant: destinations are disjoint from sources.
            if _norm_key(op.destination) in sources:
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


def execute_batch(
    ops: list[Operation],
    gateway: FilesystemGateway,
    on_progress=None,
) -> list[Operation]:
    """Apply MOVEs in seq order; on failure roll back via inverses (FR-29, NFR-3).

    Returns ops with the undo-safety snapshot (dest_size_at_exec /
    dest_fingerprint_at_exec) populated. Rollback is best-effort for already-applied
    moves. The gateway refuses to overwrite an existing destination (NFR-3).

    ``on_progress(done, total)`` is invoked after each applied move so the caller
    can surface live progress (SSE) during long batches.
    """
    ordered = sorted(ops, key=lambda o: o.seq)
    moves_total = sum(1 for op in ordered if op.kind is OperationKind.MOVE)
    moves_done = 0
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
            moves_done += 1
            if on_progress is not None:
                on_progress(moves_done, moves_total)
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
