"""Presets (#5), maintenance (#6), scheduled scans (#12)."""

from __future__ import annotations


def _cfg(client, source: str) -> dict:
    return {
        "source_trees": [source],
        "run_mode": "Dedupe+Organize",
        "sensitivity": "Balanced",
    }


# --- #5 presets ------------------------------------------------------------- #


def test_preset_crud(client, tmp_path):
    src = str(tmp_path)
    r = client.put("/presets/vacation", json={"config": _cfg(client, src)})
    assert r.status_code == 200 and r.json() == {"saved": "vacation"}

    r2 = client.get("/presets")
    assert r2.status_code == 200
    names = [p["name"] for p in r2.json()["presets"]]
    assert names == ["vacation"]
    assert r2.json()["presets"][0]["config"]["source_trees"] == [src]

    r3 = client.put("/presets/vacation", json={"config": _cfg(client, "/other")})
    assert r3.status_code == 200  # upsert
    r4 = client.get("/presets")
    assert r4.json()["presets"][0]["config"]["source_trees"] == ["/other"]

    r5 = client.delete("/presets/vacation")
    assert r5.status_code == 200
    assert client.get("/presets").json()["presets"] == []
    assert client.delete("/presets/vacation").status_code == 404


# --- #6 maintenance --------------------------------------------------------- #


def _seed_batches(stores, make_batch, make_op, n: int = 3) -> None:
    """batches.run_id has FK→runs(RESTRICT): seed parent runs first."""
    from domain.model import RunConfig, RunState

    for i in range(1, n + 1):
        stores.create_run(
            f"r{i}", "/seed", RunConfig(source_trees=["/seed"]), f"2026-01-0{i}T00:00:00Z"
        )
        stores.set_run_state(f"r{i}", RunState.EXECUTED)
        stores.append_batch(make_batch(f"b{i}", f"r{i}", i, [make_op(seq=1)]), [make_op(seq=1)])


def _state_stores():
    """The db /maintenance actually reads — the app's _STATE stores (the
    per-test `stores` fixture is a separate db file)."""
    from infra.runtime import _STATE

    return _STATE["stores"]


def test_maintenance_vacuum_and_prune(client, make_batch, make_op):
    _seed_batches(_state_stores(), make_batch, make_op)
    r = client.post("/maintenance", json={"action": "prune", "keep": 1})
    assert r.status_code == 200
    data = r.json()
    assert data["pruned"] == 2
    assert data["bytes_after"] <= data["bytes_before"] + 4096  # vacuum ran

    r2 = client.post("/maintenance", json={"action": "vacuum"})
    assert r2.status_code == 200
    assert "bytes_before" in r2.json()


def test_prune_keeps_newest(client, stores, make_batch, make_op):
    _seed_batches(stores, make_batch, make_op)
    stores.prune_history(1)
    remaining = stores.list_batches(limit=10, offset=0)
    assert len(remaining) == 1
    assert remaining[0].seq == 3  # newest kept


# --- #12 scheduled scans ----------------------------------------------------- #


def test_schedule_requires_known_preset(client):
    client.put("/presets/weekly", json={"config": _cfg(client, "/tmp/x")})
    r = client.put(
        "/schedule",
        json={"enabled": True, "interval_minutes": 60, "preset_name": "nope"},
    )
    assert r.status_code == 404
    r2 = client.put(
        "/schedule",
        json={"enabled": True, "interval_minutes": 60, "preset_name": "weekly"},
    )
    assert r2.status_code == 200
    assert r2.json()["enabled"] is True

    r3 = client.get("/schedule")
    assert r3.json()["preset_name"] == "weekly"


def test_scheduler_tick_submits_preview_run(client, monkeypatch, tmp_path):
    from infra import scheduler

    client.put("/presets/auto", json={"config": _cfg(client, str(tmp_path))})
    scheduler.set_schedule_config(True, 60, "auto")

    submitted = []
    from infra.runtime import _STATE

    class _FakeJobs:
        def submit(self, run_id, config):
            submitted.append((run_id, config))

    original = _STATE["jobs"]
    _STATE["jobs"] = _FakeJobs()
    try:
        scheduler._tick(scheduler.get_schedule_config())
    finally:
        _STATE["jobs"] = original
    assert len(submitted) == 1
    assert submitted[0][1].source_trees == [str(tmp_path)]


def test_scheduler_tick_unknown_preset_is_noop(monkeypatch):
    from infra import scheduler

    scheduler.set_schedule_config(True, 60, "ghost")
    scheduler._tick(scheduler.get_schedule_config())  # must not raise
