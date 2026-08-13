"""Process-wide runtime state (composition root data, not the factory).

``_STATE`` is a single dict mutated in place by ``initialize_state`` (via
``.update``), so modules that import the dict object — notably the ``api/``
routers — always observe the current singletons across re-initializations
(e.g. per-test). Kept here (not in ``app.py``) so routers can depend on it
without importing ``app`` (which would cycle: ``app`` imports the routers).
"""

from __future__ import annotations

from collections.abc import Iterator
from contextlib import asynccontextmanager
from typing import Any

from fastapi import FastAPI

from adapters.clock import SystemClock
from adapters.fs import OSFilesystemGateway
from adapters.geocode import OfflineGeocoder
from config import load_settings
from infra.db import SqliteStores
from infra.jobs import JobManager

_STATE: dict[str, Any] = {}


def app_state() -> dict[str, Any]:
    return _STATE


def initialize_state() -> None:
    """Populate singletons from the current environment (idempotent)."""
    settings = load_settings()
    stores = SqliteStores(settings.history_db_path)
    gateway = OSFilesystemGateway()
    geocoder = OfflineGeocoder()
    clock = SystemClock()
    jobs = JobManager(settings, stores, gateway, geocoder, clock)
    _STATE.update(
        settings=settings,
        stores=stores,
        gateway=gateway,
        geocoder=geocoder,
        clock=clock,
        jobs=jobs,
    )


@asynccontextmanager
async def lifespan(app: FastAPI) -> Iterator[None]:
    initialize_state()
    try:
        yield
    finally:
        _STATE.clear()
