from __future__ import annotations

from fastapi import APIRouter

from domain.model import BatchRecord, NotFound
from domain.undo import undo_batch
from infra.db import SqliteStores
from infra.runtime import _STATE

router = APIRouter()


@router.post("/undo/last", tags=["undo"])
def undo_last() -> BatchRecord:
    """undoLast under LIFO (FR-33, NFR-3)."""
    return undo_batch(
        "", _STATE["stores"], _STATE["gateway"], _STATE["clock"], require_latest=False
    )


@router.post("/undo/{batch_id}", tags=["undo"])
def undo_specific(batch_id: str) -> BatchRecord:
    """Undo a specific batch under LIFO (FR-34)."""
    stores: SqliteStores = _STATE["stores"]
    if stores.get_batch(batch_id) is None:
        raise NotFound("unknown batch", details={"batch_id": batch_id})
    return undo_batch(batch_id, stores, _STATE["gateway"], _STATE["clock"], require_latest=True)
