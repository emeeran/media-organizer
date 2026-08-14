"""Port fallback (#10) + run resume (#9)."""

from __future__ import annotations

import socket
import time
from pathlib import Path

# --- #10 port fallback ------------------------------------------------------ #


def test_pick_port_returns_preferred_when_free():
    from launcher import pick_port

    assert pick_port(18765, lo=18766, hi=18780) == 18765


def test_pick_port_falls_back_when_busy():
    from launcher import pick_port

    blocker = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    blocker.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    blocker.bind(("127.0.0.1", 18771))
    blocker.listen(1)
    try:
        chosen = pick_port(18771, lo=18772, hi=18780)
        assert chosen == 18772  # first free after the busy one
    finally:
        blocker.close()


def test_pick_port_exhausts():
    import pytest

    from launcher import pick_port

    blockers = []
    try:
        for p in range(18790, 18790 + 3):
            s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
            s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            s.bind(("127.0.0.1", p))
            s.listen(1)
            blockers.append(s)
        with pytest.raises(SystemExit):
            pick_port(18790, lo=18791, hi=18792)
    finally:
        for s in blockers:
            s.close()


# --- #9 resume --------------------------------------------------------------- #


def _run_to_preview(client, root: Path) -> str:
    r = client.post("/runs", json={"source_trees": [str(root)]})
    run_id = r.json()["run_id"]
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        state = client.get(f"/runs/{run_id}").json().get("state")
        if state == "previewed":
            return run_id
        time.sleep(0.05)
    raise AssertionError("run never reached previewed")


def test_checkpoint_saved_and_consumed(client, tmp_path, monkeypatch):
    (tmp_path / "a.jpg").write_bytes(b"x")
    (tmp_path / "b.jpg").write_bytes(b"x")
    _run_to_preview(client, tmp_path)

    # A successful run consumed its checkpoint (nothing to resume).
    r = client.get("/runs/resumable")
    assert r.json()["checkpoints"] == []


def test_resume_skips_refingerprinting(client, tmp_path, monkeypatch):
    """Crash simulation: save a checkpoint manually, then resume — the pipeline
    must reach previewed WITHOUT calling the fingerprint stage."""
    from infra import jobs as jobs_mod
    from infra.runtime import _STATE

    (tmp_path / "a.jpg").write_bytes(b"x")
    (tmp_path / "b.jpg").write_bytes(b"x")

    # Build items as the fingerprint phase would have (signatures filled).
    calls = {"fp": 0}

    class _CountingFingerprinter:
        def __init__(self, *a, **k):
            pass

        def fingerprint(self, path, kind):
            calls["fp"] += 1
            raise AssertionError("resume must not re-fingerprint")

    monkeypatch.setattr(jobs_mod, "PillowFingerprinter", _CountingFingerprinter)
    monkeypatch.setattr(jobs_mod, "PyAVFingerprinter", _CountingFingerprinter)

    stores: object = _STATE["stores"]
    stores.save_checkpoint(
        "resume-test",
        {
            "config": {
                "source_trees": [str(tmp_path)],
                "run_mode": "Dedupe+Organize",
                "sensitivity": "Balanced",
            },
            "skipped": [],
            "items": [
                {
                    "path": str(tmp_path / "a.jpg"),
                    "media_kind": "photo",
                    "size_bytes": 1,
                    "capture_date": None,
                    "mtime": None,
                    "latitude": None,
                    "longitude": None,
                    "signature": "s",
                    "fingerprint": {
                        "signature": "s",
                        "media_kind": "photo",
                        "detail": {"phash": 1, "ahash": 1, "w": 2, "h": 2, "histogram": [1, 1]},
                    },
                },
                {
                    "path": str(tmp_path / "b.jpg"),
                    "media_kind": "photo",
                    "size_bytes": 1,
                    "capture_date": None,
                    "mtime": None,
                    "latitude": None,
                    "longitude": None,
                    "signature": "s",
                    "fingerprint": {
                        "signature": "s",
                        "media_kind": "photo",
                        "detail": {"phash": 1, "ahash": 1, "w": 2, "h": 2, "histogram": [1, 1]},
                    },
                },
            ],
        },
    )

    r = client.get("/runs/resumable")
    assert r.json()["checkpoints"][0]["run_id"] == "resume-test"

    r2 = client.post("/runs/resume-test/resume")
    assert r2.status_code == 200

    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        snap = _STATE["jobs"].snapshot("resume-test")
        if snap is not None and snap.state.value == "previewed":
            break
        time.sleep(0.05)
    assert (
        snap.state.value == "previewed"
    ), f"resume failed: {snap.error.message if snap.error else 'no error recorded'}"
    assert calls["fp"] == 0  # no re-fingerprint happened
    # checkpoint consumed
    assert client.get("/runs/resumable").json()["checkpoints"] == []


def test_resume_unknown_checkpoint_404(client):
    assert client.post("/runs/ghost/resume").status_code == 404
