from __future__ import annotations

from domain.model import (
    BatchRecord,
    ExternalModification,
    HistoryEmpty,
    LifoViolation,
    OperationKind,
    SourcePathOccupied,
)
from domain.ports import Clock, FilesystemGateway, HistoryStore


def undo_batch(
    batch_id: str,
    stores: HistoryStore,
    gateway: FilesystemGateway,
    clock: Clock,
    *,
    require_latest: bool,
) -> BatchRecord:
    """Invert a batch under LIFO discipline (FR-33/34/35, NFR-3).

    ``require_latest=True`` enforces that ``batch_id`` is the most-recent
    non-undone batch (undo-specific, FR-34); ``False`` is the undoLast path which
    resolves the latest internally (FR-33).
    """
    if require_latest:
        latest = stores.latest_executed_batch_id()
        if latest is None:
            raise HistoryEmpty("no executed batch to undo")
        if batch_id != latest:
            raise LifoViolation(
                "batch is not the latest non-undone batch",
                details={"requested": batch_id, "latest": latest},
            )
        target_id = batch_id
    else:
        target_id = stores.latest_executed_batch_id()
        if target_id is None:
            raise HistoryEmpty("no executed batch to undo")

    batch = stores.get_batch(target_id)
    if batch is None:
        raise LifoViolation("batch not found", details={"batch_id": target_id})

    # Apply inverses in reverse seq order with FR-35 safety checks.
    for op in sorted(batch.operations, key=lambda o: -o.seq):
        if op.kind is OperationKind.KEEP or op.destination is None:
            continue
        # FR-35: external-modification check on the current destination.
        if not gateway.exists(op.destination):
            raise ExternalModification(
                "destination no longer exists", details={"destination": op.destination}
            )
        current_fp = gateway.quick_fingerprint(op.destination)
        current_size = gateway.size(op.destination)
        if (op.dest_size_at_exec is not None and current_size != op.dest_size_at_exec) or (
            op.dest_fingerprint_at_exec is not None and current_fp != op.dest_fingerprint_at_exec
        ):
            raise ExternalModification(
                "destination changed since execute", details={"destination": op.destination}
            )
        # NFR-3 / §8.6: original source path must still be free.
        if gateway.exists(op.source):
            raise SourcePathOccupied(
                "original source path is occupied", details={"source": op.source}
            )
        gateway.move(op.destination, op.source)

    at = clock.now_utc_iso()
    stores.mark_undone(target_id, at)
    updated = stores.get_batch(target_id)
    assert updated is not None
    return updated
