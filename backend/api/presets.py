"""Saved RunConfig presets (#5) + database maintenance (#6) + scheduled scans (#12)."""

from __future__ import annotations

from typing import Any

from fastapi import APIRouter
from pydantic import BaseModel, Field

from domain.model import NotFound, RunConfig
from infra.runtime import _STATE

router = APIRouter()


# --- #5 presets -------------------------------------------------------------- #


class PresetBody(BaseModel):
    config: RunConfig


@router.get("/presets", tags=["presets"])
def list_presets() -> dict:
    stores: Any = _STATE["stores"]
    return {"presets": stores.list_presets()}


@router.put("/presets/{name}", tags=["presets"])
def save_preset(name: str, body: PresetBody) -> dict:
    stores: Any = _STATE["stores"]
    clock: Any = _STATE["clock"]
    stores.upsert_preset(name, body.config.model_dump_json(), clock.now_utc_iso())
    return {"saved": name}


@router.delete("/presets/{name}", tags=["presets"])
def delete_preset(name: str) -> dict:
    stores: Any = _STATE["stores"]
    if not stores.delete_preset(name):
        raise NotFound("unknown preset", details={"name": name})
    return {"deleted": name}


# --- #6 maintenance ---------------------------------------------------------- #


class MaintenanceBody(BaseModel):
    action: str = Field(pattern="^(vacuum|prune)$")
    keep: int = Field(default=25, ge=1)


@router.post("/maintenance", tags=["maintenance"])
def maintenance(body: MaintenanceBody) -> dict:
    stores: Any = _STATE["stores"]
    db_path = stores._db_path  # noqa: SLF001 — size reporting only
    before = db_path.stat().st_size
    if body.action == "vacuum":
        after = stores.vacuum()
        return {"action": "vacuum", "bytes_before": before, "bytes_after": after}
    pruned = stores.prune_history(body.keep)
    after = stores.vacuum()  # reclaim the space too
    return {
        "action": "prune",
        "pruned": pruned,
        "bytes_before": before,
        "bytes_after": after,
    }


# --- #12 scheduled scans ------------------------------------------------------ #


class ScheduleBody(BaseModel):
    enabled: bool
    interval_minutes: int = Field(ge=1, le=1440)
    preset_name: str


@router.get("/schedule", tags=["schedule"])
def get_schedule() -> dict:
    from infra.scheduler import get_schedule_config

    return get_schedule_config()


@router.put("/schedule", tags=["schedule"])
def put_schedule(body: ScheduleBody) -> dict:
    from infra.scheduler import get_schedule_config, set_schedule_config

    stores: Any = _STATE["stores"]
    presets = {p["name"] for p in stores.list_presets()}
    if body.preset_name not in presets:
        raise NotFound("unknown preset", details={"preset_name": body.preset_name})
    set_schedule_config(
        enabled=body.enabled, interval_minutes=body.interval_minutes, preset=body.preset_name
    )
    return get_schedule_config()
