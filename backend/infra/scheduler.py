"""Scheduled scans (#12): a poll-interval daemon that submits preview-only runs
from a saved preset. Never auto-confirms — results land as normal previewed runs
the user reviews. Disabled by default; config persists in app_state (#5 table)."""

from __future__ import annotations

import threading
from typing import Any

from domain.model import RunConfig

_SCHED_KEY = "scan_schedule"
_lock = threading.Lock()
_started = False


def get_schedule_config() -> dict:
    from infra.runtime import _STATE

    stores: Any = _STATE["stores"]
    cfg = stores.get_app_state(_SCHED_KEY)
    return cfg or {"enabled": False, "interval_minutes": 60, "preset_name": ""}


def set_schedule_config(enabled: bool, interval_minutes: int, preset: str) -> None:
    from infra.runtime import _STATE

    stores: Any = _STATE["stores"]
    stores.set_app_state(
        _SCHED_KEY,
        {"enabled": enabled, "interval_minutes": interval_minutes, "preset_name": preset},
    )


def start_if_enabled() -> None:
    """Start the scheduler thread once per process (idempotent)."""
    global _started
    with _lock:
        if _started:
            return
        _started = True
    t = threading.Thread(target=_loop, daemon=True, name="scan-scheduler")
    t.start()


def _loop() -> None:
    import time

    while True:
        cfg = get_schedule_config()
        interval = cfg["interval_minutes"] if cfg.get("enabled") else 0
        if not interval:
            time.sleep(30)  # idle poll — cheap
            continue
        try:
            _tick(cfg)
        except Exception:
            pass  # never kill the scheduler; retry next cycle
        time.sleep(interval * 60)


def _tick(cfg: dict) -> None:
    from infra.ids import new_id
    from infra.runtime import _STATE

    jobs: Any = _STATE["jobs"]
    stores: Any = _STATE["stores"]
    preset = next((p for p in stores.list_presets() if p["name"] == cfg["preset_name"]), None)
    if preset is None:
        return
    run_config = RunConfig(**preset["config"])
    jobs.submit(new_id(), run_config)  # preview-only; user reviews + confirms
