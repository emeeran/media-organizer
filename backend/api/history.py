from __future__ import annotations

from typing import Annotated

from fastapi import APIRouter, Query

from domain.model import BatchRecord, BatchState, HistoryList, NotFound
from infra.db import SqliteStores
from infra.runtime import _STATE

router = APIRouter()


@router.get("/history", tags=["history"], response_model=HistoryList)
def list_history(
    limit: Annotated[int, Query(ge=1, le=1000)] = 100,
    offset: Annotated[int, Query(ge=0)] = 0,
    state_filter: Annotated[BatchState | None, Query(alias="state")] = None,
) -> HistoryList:
    stores: SqliteStores = _STATE["stores"]
    batches = stores.list_batches(limit=limit, offset=offset, only_state=state_filter)
    return HistoryList(batches=batches, total=stores.total(only_state=state_filter))


@router.get("/history/{batch_id}", tags=["history"], response_model=BatchRecord)
def get_history(batch_id: str) -> BatchRecord:
    stores: SqliteStores = _STATE["stores"]
    batch = stores.get_batch(batch_id)
    if batch is None:
        raise NotFound("unknown batch", details={"batch_id": batch_id})
    return batch
