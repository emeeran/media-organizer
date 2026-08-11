"""Shared pytest fixtures and builders for the media-organizer2 test suite.

Isolation strategy
------------------
The implementation (``backend/app.py``) keeps module-level state in ``_STATE``
populated by ``initialize_state()``, which is called eagerly at import time.
``initialize_state`` reads ``HISTORY_DB_PATH`` / ``ALLOWED_ROOTS`` from the
environment, so to keep tests hermetic we:

1. At *conftest import time* (before ``app`` is imported by any test module),
   point ``HISTORY_DB_PATH`` at a session temp dir so the import-time
   ``initialize_state()`` never writes to the real user home.
2. Per test, an autouse fixture repoints ``HISTORY_DB_PATH`` at a fresh temp DB
   and re-runs ``initialize_state()`` so every test starts from a clean
   ``_STATE`` (fresh ``JobManager``, empty history, real loopback app).

Decoder independence
--------------------
Pillow / PyAV / rawpy are **optional** wheels (SPEC §8.1.5) and are not present
in this environment. The real fingerprinters would therefore report every media
item ``unsupported``. The pure domain tests here build fingerprints directly,
and the end-to-end tests monkeypatch the fingerprinter classes (see
``test_run_lifecycle``). This keeps the suite deterministic and independent of
host media-decoder availability while still exercising the real scan → detect →
plan → validate → persist → execute → undo pipeline.
"""

from __future__ import annotations

import hashlib
import os
import shutil
import tempfile
import time
from pathlib import Path

import pytest

from adapters.clock import FixedClock
from adapters.fs import OSFilesystemGateway
from domain.model import (
    BatchRecord,
    BatchState,
    ContentFingerprint,
    MediaKind,
    Operation,
    OperationKind,
    RunConfig,
    _Item,
)
from infra.db import SqliteStores

# --- Step 1: redirect history DB away from the user home BEFORE importing app - #
_SESSION_TMP = tempfile.mkdtemp(prefix="media-org-tests-")
os.environ.setdefault("HISTORY_DB_PATH", os.path.join(_SESSION_TMP, "import-time.db"))
os.environ.setdefault("ALLOWED_ROOTS", "")

import atexit  # noqa: E402  -- grouped after the env setup that gates the app import

import app  # noqa: E402  -- env must be set first so import-time init is hermetic

atexit.register(lambda: shutil.rmtree(_SESSION_TMP, ignore_errors=True))

# Reusable type shortcuts for builders.
_ContentFingerprint = ContentFingerprint
_MediaKind = MediaKind
_Operation = Operation
_OperationKind = OperationKind
_RunConfig = RunConfig


# --------------------------------------------------------------------------- #
# Deterministic fingerprint helpers (pure; no media decode)                    #
# --------------------------------------------------------------------------- #


def _photo_fp_for_key(key: str) -> _ContentFingerprint:
    """A photo ContentFingerprint derived deterministically from ``key``.

    Two items built with the same ``key`` share signature *and* matcher detail,
    so they are bucketed together and pass the two-stage matcher (identical
    phash/ahash/dims/histogram → Stage 1 + Stage 2 both hold). Different keys
    yield different signatures → different buckets → never grouped. (FR-8/11)
    """
    digest = hashlib.md5(key.encode()).digest()  # nosec: test fixture, non-crypto
    phash = int.from_bytes(digest[0:8], "big")
    ahash = int.from_bytes(digest[8:16], "big")
    bits = [(phash >> (i % 32)) & 1 for i in range(64)]
    total = sum(bits) or 1
    hist = [b / total for b in bits]
    signature = f"ph:{phash};ah:{ahash};dim:100x100;hist:test"
    return _ContentFingerprint(
        signature=signature,
        media_kind=_MediaKind.PHOTO,
        detail={"phash": phash, "ahash": ahash, "w": 100, "h": 100, "histogram": hist},
    )


def _video_fp(
    duration: float = 10.0,
    keyframes: list[int] | None = None,
    color_histogram: list[float] | None = None,
    n: int = 3,
) -> _ContentFingerprint:
    """A video ContentFingerprint for direct matcher tests (FR-10)."""
    kf = keyframes if keyframes is not None else [0x1234] * n
    ch = color_histogram if color_histogram is not None else [1.0] * 24
    signature = f"vid:dur:{duration:.3f};n:{n};kf:{'-'.join(map(str, kf))};chist:test"
    return _ContentFingerprint(
        signature=signature,
        media_kind=_MediaKind.VIDEO,
        detail={"duration": duration, "n": n, "keyframes": kf, "color_histogram": ch},
    )


# --------------------------------------------------------------------------- #
# Autouse isolation + core fixtures                                           #
# --------------------------------------------------------------------------- #


@pytest.fixture(autouse=True)
def _isolate_state(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    """Give every test a fresh temp history DB + freshly initialized ``_STATE``."""
    db = tmp_path / "history.db"
    monkeypatch.setenv("HISTORY_DB_PATH", str(db))
    monkeypatch.setenv("ALLOWED_ROOTS", "")  # dev mode: allowlist not enforced
    app.initialize_state()
    yield


@pytest.fixture
def client():
    """A TestClient bound to the (per-test reinitialized) loopback app."""
    from fastapi.testclient import TestClient

    return TestClient(app.app)


@pytest.fixture
def os_gateway():
    """The real OS filesystem gateway (sole mutation site, BC-8)."""
    return OSFilesystemGateway()


@pytest.fixture
def stores(tmp_path: Path):
    """A fresh SQLite history store on an isolated DB file."""
    return SqliteStores(tmp_path / "unit-store.db")


@pytest.fixture
def fixed_clock():
    return FixedClock("2026-01-01T00:00:00Z")


@pytest.fixture
def make_tree(tmp_path: Path):
    """Factory: create an empty source-tree directory under tmp_path."""

    def _make(name: str = "source") -> Path:
        tree = tmp_path / name
        tree.mkdir()
        return tree

    return _make


# --------------------------------------------------------------------------- #
# Builder fixtures                                                            #
# --------------------------------------------------------------------------- #


@pytest.fixture
def photo_fp():
    """Expose the key→photo-fingerprint helper to tests (FR-8)."""
    return _photo_fp_for_key


@pytest.fixture
def vid_fp():
    """Expose the video-fingerprint helper to tests (FR-10)."""
    return _video_fp


@pytest.fixture
def make_item():
    """Build an internal ``_Item`` for pure domain tests.

    Items sharing a ``key`` are duplicates (same signature + matcher detail).
    """

    def _make(
        path: str,
        *,
        key: str = "a",
        media_kind: _MediaKind = _MediaKind.PHOTO,
        size: int = 100,
        capture: str | None = None,
        mtime: str | None = None,
        lat: float | None = None,
        lon: float | None = None,
    ) -> _Item:
        fp = _photo_fp_for_key(key) if media_kind is _MediaKind.PHOTO else _video_fp()
        return _Item(
            path=path,
            media_kind=media_kind,
            size_bytes=size,
            capture_date=capture,
            mtime=mtime,
            latitude=lat,
            longitude=lon,
            signature=fp.signature,
            fingerprint=fp,
        )

    return _make


@pytest.fixture
def make_op():
    """Build an ``Operation`` with a well-formed inverse by default (FR-28)."""

    def _make(
        seq: int = 1,
        kind: _OperationKind = _OperationKind.MOVE,
        source: str = "/tmp/source.jpg",
        destination: str | None = None,
        media_kind: _MediaKind = _MediaKind.PHOTO,
        group_id: str | None = None,
        dupe_label: str | None = None,
        is_keeper: bool = False,
        inverse_kind: _OperationKind | None = None,
        inverse_source: str | None = None,
        inverse_destination: str | None = None,
    ) -> _Operation:
        if kind is _OperationKind.MOVE:
            inv_kind = inverse_kind if inverse_kind is not None else _OperationKind.MOVE
            inv_src = inverse_source if inverse_source is not None else destination
            inv_dst = inverse_destination if inverse_destination is not None else source
        else:  # KEEP — inverse is itself
            inv_kind = inverse_kind if inverse_kind is not None else _OperationKind.KEEP
            inv_src = inverse_source
            inv_dst = inverse_destination
        return _Operation(
            seq=seq,
            kind=kind,
            source=source,
            destination=destination,
            media_kind=media_kind,
            group_id=group_id,
            dupe_label=dupe_label,
            is_keeper=is_keeper,
            inverse_kind=inv_kind,
            inverse_source=inv_src,
            inverse_destination=inv_dst,
        )

    return _make


@pytest.fixture
def make_batch():
    """Build a ``BatchRecord`` for history/persistence tests (FR-32/37)."""

    def _make(
        batch_id: str,
        run_id: str,
        seq: int,
        operations: list[_Operation],
        state: BatchState = BatchState.EXECUTED,
    ) -> BatchRecord:
        return BatchRecord(
            batch_id=batch_id,
            run_id=run_id,
            seq=seq,
            state=state,
            created_at="2026-01-01T00:00:00Z",
            executed_at="2026-01-01T00:00:00Z",
            undone_at=None,
            operations=operations,
        )

    return _make


@pytest.fixture
def run_cfg():
    """Factory for ``RunConfig`` with valid defaults (source_tree overridable)."""

    def _make(**overrides) -> _RunConfig:
        cfg: dict = {"source_tree": "/tmp/__unused_source_tree__"}
        cfg.update(overrides)
        return _RunConfig(**cfg)

    return _make


@pytest.fixture
def wait_for_state():
    """Poll ``GET /runs/{id}`` until ``state`` is reached (FR-39 polling)."""

    def _wait(client, run_id: str, state: str = "previewed", timeout: float = 5.0) -> dict:
        deadline = time.monotonic() + timeout
        last: dict | None = None
        while time.monotonic() < deadline:
            resp = client.get(f"/runs/{run_id}")
            if resp.status_code == 200:
                last = resp.json()
                if last.get("state") == state:
                    return last
            time.sleep(0.01)
        raise AssertionError(f"run {run_id} did not reach state={state}; last={last}")

    return _wait
