from __future__ import annotations

import asyncio
import json
from collections.abc import Iterator
from pathlib import Path
from typing import Annotated, Any

from fastapi import APIRouter, Body, Request, status
from fastapi.responses import JSONResponse, Response, StreamingResponse
from pydantic import BaseModel, Field

from config import Settings
from domain.batch import (
    _under_allowed_root,
    execute_batch,
    resolve_existing_destinations,
    validate_batch,
)
from domain.model import (
    AlreadyExecuted,
    BatchRecord,
    BatchState,
    Error,
    InvalidKeeper,
    InvalidSourceTree,
    NotFound,
    NotPreviewed,
    OrganizerError,
    PathNotAllowed,
    ReportResponse,
    RunConfig,
    RunCreated,
    RunNotInMemory,
    RunPreview,
    RunState,
)
from domain.ports import Clock, FilesystemGateway
from infra.db import SqliteStores
from infra.ids import new_id as _new_id
from infra.jobs import JobManager
from infra.runtime import _STATE

router = APIRouter()


class KeepersBody(BaseModel):
    """Per-group keeper overrides for the replan endpoint (UI #8)."""

    overrides: dict[str, str] = Field(default_factory=dict)


@router.post("/runs", status_code=status.HTTP_202_ACCEPTED, tags=["runs"])
def create_run(config: RunConfig) -> RunCreated:
    """Create a Run and produce a non-destructive preview (FR-30, FR-38).

    Zero filesystem mutation: only DB plan rows are written (NFR-5).
    """
    jobs: JobManager = _STATE["jobs"]
    settings: Settings = _STATE["settings"]
    stores: SqliteStores = _STATE["stores"]
    clock: Clock = _STATE["clock"]

    # Validate every source tree (FR-1) and the destination root (§8.3/§8.4).
    for raw in config.source_trees:
        src = Path(raw)
        if not src.is_absolute():
            raise InvalidSourceTree(
                "source_tree must be an absolute path", details={"source_tree": raw}
            )
        if not src.exists() or not src.is_dir():
            raise InvalidSourceTree(
                "source_tree is not an existing directory", details={"source_tree": raw}
            )
        if not _under_allowed_root(src.resolve(), src.resolve(), settings.allowed_roots):
            raise PathNotAllowed("source_tree outside ALLOWED_ROOTS", details={"source_tree": raw})

    dest = config.destination_root or config.source_trees[0]
    dest_path = Path(dest)
    if not dest_path.is_absolute():
        raise InvalidSourceTree(
            "destination_root must be an absolute path", details={"destination_root": dest}
        )
    if not _under_allowed_root(dest_path.resolve(), dest_path.resolve(), settings.allowed_roots):
        raise PathNotAllowed(
            "destination_root outside ALLOWED_ROOTS", details={"destination_root": dest}
        )

    run_id = _new_id()
    stores.create_run(run_id, config.source_trees[0], config, clock.now_utc_iso())
    jobs.submit(run_id, config)
    return RunCreated(
        run_id=run_id,
        state=RunState.CREATED,
        source_tree=config.source_trees[0],
        source_trees=config.source_trees,
    )


@router.get("/runs/resumable", tags=["runs"])
def list_resumable() -> dict:
    """Checkpoints from interrupted fingerprint phases (crash-resume, #9)."""
    stores: SqliteStores = _STATE["stores"]
    checkpoints = stores.list_checkpoints()
    return {
        "checkpoints": [
            {
                "run_id": c["run_id"],
                "items": len(c.get("items", [])),
                "source_trees": c.get("config", {}).get("source_trees", []),
            }
            for c in checkpoints
        ]
    }


@router.get("/runs/{run_id}", tags=["runs"])
def get_run(run_id: str) -> Any:
    """Run status (progress while in flight, full preview when previewed)."""
    jobs: JobManager = _STATE["jobs"]
    stores: SqliteStores = _STATE["stores"]
    snap = jobs.snapshot(run_id)
    if snap is not None:
        with snap.lock:
            if snap.preview is not None and snap.state in {
                RunState.PREVIEWED,
                RunState.EXECUTING,
                RunState.EXECUTED,
                RunState.FAILED,
            }:
                return snap.preview.model_copy(update={"state": snap.state})
            if snap.state is RunState.FAILED and snap.error is not None:
                return JSONResponse(
                    status_code=status.HTTP_200_OK,
                    content={**snap.status_payload(), "error": snap.error.model_dump()},
                )
            return snap.status_payload()
    # Snapshot gone (e.g. process restart) — reconstruct from the durable plan.
    row = stores.get_run(run_id)
    if row is None:
        raise NotFound("unknown run", details={"run_id": run_id})
    preview = stores.get_preview(run_id)
    if preview is not None:
        return preview.model_copy(update={"state": RunState(row["state"])})
    return {"run_id": run_id, "state": row["state"], "source_tree": row["source_tree"]}


@router.get("/runs/{run_id}/events", tags=["runs"])
async def run_events(run_id: str, request: Request) -> StreamingResponse:
    """SSE ProgressEvent stream until a terminal state (FR-39)."""
    jobs: JobManager = _STATE["jobs"]

    async def event_stream() -> Iterator[bytes]:
        sent = 0
        guard = 0
        while guard < 36000:  # ~1 hour cap at 100ms cadence
            snap = jobs.snapshot(run_id)
            if snap is None:
                yield b'event: end\ndata: {"message":"unknown run"}\n\n'
                return
            with snap.lock:
                new_events = snap.events[sent:]
                terminal = snap.state in {
                    RunState.PREVIEWED,
                    RunState.EXECUTED,
                    RunState.FAILED,
                    RunState.DISCARDED,
                }
            for ev in new_events:
                yield f"data: {ev.model_dump_json()}\n\n".encode()
            sent += len(new_events)
            if terminal:
                yield b'event: end\ndata: {"state":"terminal"}\n\n'
                return
            if await request.is_disconnected():
                return
            await asyncio.sleep(0.1)
            guard += 1

    return StreamingResponse(event_stream(), media_type="text/event-stream")


@router.post("/runs/{run_id}/confirm", tags=["runs"])
def confirm_run(
    run_id: str,
    body: Annotated[
        dict | None, Body(description="Ignored; the plan is already persisted.")
    ] = None,
) -> BatchRecord:
    """Execute the persisted preview atomically + append History (FR-31/29/32)."""
    jobs: JobManager = _STATE["jobs"]
    stores: SqliteStores = _STATE["stores"]
    gateway: FilesystemGateway = _STATE["gateway"]
    clock: Clock = _STATE["clock"]

    run = stores.get_run(run_id)
    if run is None:
        raise NotFound("unknown run", details={"run_id": run_id})
    run_state = RunState(run["state"])
    if run_state is RunState.EXECUTED:
        raise AlreadyExecuted("run already executed; use undo to revert")
    if run_state is not RunState.PREVIEWED:
        raise NotPreviewed("run is not in the previewed state", details={"state": run_state.value})

    snap = jobs.snapshot(run_id)
    if snap is not None:
        with snap.lock:
            snap.state = RunState.EXECUTING
    stores.set_run_state(run_id, RunState.EXECUTING)

    operations = stores.load_operations(run_id)
    cfg = RunConfig(**json.loads(run["config_json"]))
    root = Path(cfg.destination_root or cfg.source_trees[0]).resolve()
    # Destination files that appeared since planning (e.g. leftovers from an
    # interrupted earlier run) are re-resolved with an appended " (<c>)" suffix
    # instead of failing validation — the move proceeds into the existing folder.
    resolve_existing_destinations(operations, gateway)

    # Live move progress: emit EXECUTING events (time-throttled) to the snapshot
    # so the SSE stream surfaces them; large batches otherwise look frozen.
    import time as _time

    _last_emit = 0.0

    def _emit_move_progress(done: int, total: int) -> None:
        nonlocal _last_emit
        now = _time.monotonic()
        if snap is not None and (now - _last_emit >= 0.25 or done == total):
            _last_emit = now
            snap.emit(RunState.EXECUTING, done, total, "moving files")

    # Re-validate before side effects (FR-28 AC1).
    try:
        validate_batch(operations, root, _STATE["settings"].allowed_roots, gateway)
        executed = execute_batch(operations, gateway, on_progress=_emit_move_progress)
    except OrganizerError:
        stores.set_run_state(
            run_id,
            RunState.FAILED,
            error=Error(code="validation_failed", message="pre-execution validation failed"),
        )
        if snap is not None:
            with snap.lock:
                snap.state = RunState.FAILED
        raise
    except Exception as exc:
        stores.set_run_state(
            run_id, RunState.FAILED, error=Error(code="execution_failed", message=str(exc))
        )
        if snap is not None:
            with snap.lock:
                snap.state = RunState.FAILED
        raise

    # Record History: allocate a globally-monotonic LIFO seq and append (FR-32).
    batch_id = _new_id()
    created_at = clock.now_utc_iso()
    executed_at = clock.now_utc_iso()
    seq = stores.next_batch_seq()
    batch = BatchRecord(
        batch_id=batch_id,
        run_id=run_id,
        seq=seq,
        state=BatchState.EXECUTED,
        created_at=created_at,
        executed_at=executed_at,
        operations=executed,
    )
    stores.append_batch(batch, executed)
    stores.set_run_state(run_id, RunState.EXECUTED, executed_at=executed_at)
    if snap is not None:
        with snap.lock:
            snap.state = RunState.EXECUTED
    return stores.get_batch(batch_id) or batch


@router.post("/runs/{run_id}/resume", tags=["runs"])
def resume_run(run_id: str) -> dict:
    """Resume a checkpointed run from the planning phase — no re-scan, no
    re-fingerprint (#9). 404 when no checkpoint exists."""
    jobs: JobManager = _STATE["jobs"]
    snap = jobs.resume(run_id)
    if snap is None:
        raise NotFound("no checkpoint for this run", details={"run_id": run_id})
    return {"run_id": run_id, "state": "planning"}


@router.delete("/runs/{run_id}/checkpoint", status_code=status.HTTP_204_NO_CONTENT, tags=["runs"])
def discard_checkpoint(run_id: str) -> Response:
    """Drop a stale checkpoint (user chose not to resume)."""
    stores: SqliteStores = _STATE["stores"]
    stores.delete_checkpoint(run_id)
    return Response(status_code=status.HTTP_204_NO_CONTENT)


@router.post("/runs/{run_id}/keepers", tags=["runs"], response_model=RunPreview)
def override_keepers(run_id: str, body: KeepersBody) -> RunPreview:
    """Override the auto-chosen keeper per group and recompute the plan (UI #8).

    Each ``overrides`` entry maps group_id → a member path to keep. The persisted
    preview is replaced; a subsequent confirm executes the overridden plan.
    """
    jobs: JobManager = _STATE["jobs"]
    stores: SqliteStores = _STATE["stores"]

    run = stores.get_run(run_id)
    if run is None:
        raise NotFound("unknown run", details={"run_id": run_id})
    if RunState(run["state"]) is not RunState.PREVIEWED:
        raise NotPreviewed("run is not in the previewed state", details={"state": run["state"]})

    snap = jobs.snapshot(run_id)
    if snap is None or snap.items is None or snap.groups is None or snap.config is None:
        raise RunNotInMemory(
            "run is no longer in memory; re-open the run to change keepers",
            details={"run_id": run_id},
        )

    overrides = body.overrides or {}
    if overrides:
        members_by_group = {
            g.group_id: set(g.member_paths) for g in (snap.preview.groups if snap.preview else [])
        }
        for gid, path in overrides.items():
            members = members_by_group.get(gid)
            if members is None:
                raise NotFound("unknown group", details={"group_id": gid})
            if path not in members:
                raise InvalidKeeper(
                    "keeper path is not a member of the group",
                    details={"group_id": gid, "keeper_path": path},
                )

    return jobs.replan(run_id, dict(overrides))


@router.get("/runs/{run_id}/report", tags=["runs"], response_model=ReportResponse)
def run_report(run_id: str) -> ReportResponse:
    """Skip/unreadable report (FR-6, NFR-14)."""
    jobs: JobManager = _STATE["jobs"]
    snap = jobs.snapshot(run_id)
    skipped = snap.skipped if snap is not None else []
    return ReportResponse(run_id=run_id, skipped=list(skipped))


@router.delete("/runs/{run_id}", status_code=status.HTTP_204_NO_CONTENT, tags=["runs"])
def discard_run(run_id: str) -> Response:
    """Discard a previewed-but-unconfirmed Run (FR-30). No filesystem effect."""
    stores: SqliteStores = _STATE["stores"]
    jobs: JobManager = _STATE["jobs"]
    run = stores.get_run(run_id)
    if run is None:
        raise NotFound("unknown run", details={"run_id": run_id})
    if RunState(run["state"]) is RunState.EXECUTED:
        raise AlreadyExecuted("run already executed; use undo to revert")
    jobs.cancel(run_id)  # signal a running pipeline to abort (#12); no-op if finished
    stores.delete_run(run_id)
    snap = jobs.snapshot(run_id)
    if snap is not None:
        with snap.lock:
            snap.state = RunState.DISCARDED
    return Response(status_code=status.HTTP_204_NO_CONTENT)
