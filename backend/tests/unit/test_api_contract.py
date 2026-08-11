"""HTTP API contract tests — FR-1, FR-2, FR-3, FR-5, FR-30, FR-31, FR-32,
FR-33, FR-34, FR-38; NFR-5, NFR-7, NFR-10, NFR-11, NFR-12, NFR-14.

Validation, error, and pagination contracts that do NOT require media decode
(the end-to-end happy paths live in ``test_run_lifecycle``). History/undo error
cases are seeded directly into the per-test SQLite store.
"""

from __future__ import annotations

import app
from domain.model import BatchRecord, BatchState, MediaKind, Operation, OperationKind, RunConfig
from infra.ids import new_id as _new_id
from infra.runtime import _STATE

# --- Seeding helpers (bypass the scan pipeline for pure contract checks) ---- #


def _seed_run(source: str = "/src") -> str:
    stores = _STATE["stores"]
    rid = _new_id()
    stores.create_run(rid, source, RunConfig(source_tree=source), "2026-01-01T00:00:00Z")
    return rid


def _seed_batch(run_id: str, seq: int, *, state: BatchState = BatchState.EXECUTED) -> str:
    stores = _STATE["stores"]
    bid = _new_id()
    op = Operation(
        seq=1,
        kind=OperationKind.MOVE,
        source=f"/src/{bid}.jpg",
        destination=f"/dst/{bid}.jpg",
        media_kind=MediaKind.PHOTO,
        inverse_kind=OperationKind.MOVE,
        inverse_source=f"/dst/{bid}.jpg",
        inverse_destination=f"/src/{bid}.jpg",
    )
    batch = BatchRecord(
        batch_id=bid,
        run_id=run_id,
        seq=seq,
        state=state,
        created_at="2026-01-01T00:00:00Z",
        executed_at="2026-01-01T00:00:00Z",
        undone_at=None,
        operations=[op],
    )
    stores.append_batch(batch, [op])
    return bid


# --- NFR-10: minimal documented surface ------------------------------------ #


def test_openapi_published_with_documented_paths_nfr10(client):
    """NFR-10: the OpenAPI document is published and lists the minimal surface."""
    r = client.get("/openapi.json")
    assert r.status_code == 200
    paths = r.json()["paths"]
    for endpoint in [
        "/health",
        "/runs",
        "/runs/{run_id}",
        "/runs/{run_id}/confirm",
        "/runs/{run_id}/report",
        "/undo/last",
        "/undo/{batch_id}",
        "/history",
        "/history/{batch_id}",
    ]:
        assert endpoint in paths, f"missing documented endpoint {endpoint}"


# --- FR-1 / FR-30 / FR-38: run creation ------------------------------------ #


def test_create_run_accepted_202_fr1_fr30_fr38(client, make_tree):
    """FR-1/30/38: a valid absolute source tree is accepted (202, state=created)."""
    tree = make_tree()
    r = client.post("/runs", json={"source_tree": str(tree)})
    assert r.status_code == 202
    body = r.json()
    assert body["state"] == "created"
    assert body["source_tree"] == str(tree)
    assert "run_id" in body


def test_create_run_relative_path_400_fr1(client):
    """FR-1: a relative source_tree is refused (400 invalid_source_tree)."""
    r = client.post("/runs", json={"source_tree": "relative/path"})
    assert r.status_code == 400
    assert r.json()["code"] == "invalid_source_tree"


def test_create_run_nonexistent_400_fr1(client, tmp_path):
    """FR-1: a non-existent directory is refused (400 invalid_source_tree)."""
    r = client.post("/runs", json={"source_tree": str(tmp_path / "missing")})
    assert r.status_code == 400
    assert r.json()["code"] == "invalid_source_tree"


def test_create_run_missing_source_tree_422(client):
    """RunConfig requires source_tree (Pydantic 422)."""
    r = client.post("/runs", json={})
    assert r.status_code == 422


def test_create_run_unknown_field_422_nfr10(client, make_tree):
    """NFR-10: RunConfig is closed (extra='forbid') → 422 on unknown fields."""
    tree = make_tree()
    r = client.post("/runs", json={"source_tree": str(tree), "bogus": 1})
    assert r.status_code == 422


def test_create_run_invalid_enum_422(client, make_tree):
    """Invalid enum value → Pydantic 422."""
    tree = make_tree()
    r = client.post("/runs", json={"source_tree": str(tree), "retention_strategy": "Weird"})
    assert r.status_code == 422


def test_create_run_outside_allowlist_403_nfr11_sec12(client, make_tree, monkeypatch, tmp_path):
    """§12/NFR-11: with ALLOWED_ROOTS set, a source_tree outside it → 403."""
    allowed = tmp_path / "allowed"
    allowed.mkdir()
    forbidden = make_tree("forbidden")  # sibling, not under `allowed`
    monkeypatch.setenv("ALLOWED_ROOTS", str(allowed))
    app.initialize_state()

    r = client.post("/runs", json={"source_tree": str(forbidden)})
    assert r.status_code == 403
    assert r.json()["code"] == "path_not_allowed"


def test_create_run_inside_allowlist_accepted_202_nfr11(client, monkeypatch, tmp_path):
    """NFR-11: a source_tree inside ALLOWED_ROOTS is accepted."""
    allowed = tmp_path / "allowed"
    allowed.mkdir()
    inside = allowed / "library"
    inside.mkdir()
    monkeypatch.setenv("ALLOWED_ROOTS", str(allowed))
    app.initialize_state()

    r = client.post("/runs", json={"source_tree": str(inside)})
    assert r.status_code == 202


# --- FR-30: run status / 404 ---------------------------------------------- #


def test_get_run_unknown_404_fr30(client):
    """FR-30: an unknown run_id → 404 Error."""
    r = client.get("/runs/00000000-0000-0000-0000-000000000000")
    assert r.status_code == 404
    assert r.json()["code"] == "not_found"


def test_delete_run_unknown_404_fr30(client):
    """FR-30: deleting an unknown run → 404."""
    r = client.delete("/runs/00000000-0000-0000-0000-000000000000")
    assert r.status_code == 404


# --- FR-31: confirm contract ---------------------------------------------- #


def test_confirm_unknown_run_404_fr31(client):
    """FR-31: confirming an unknown run → 404."""
    r = client.post("/runs/00000000-0000-0000-0000-000000000000/confirm")
    assert r.status_code == 404


def test_confirm_not_previewed_409_fr31(client, make_tree):
    """FR-31: confirming a run that is not yet previewed → 409 not_previewed."""
    tree = make_tree()
    rid = _seed_run(str(tree))  # state=created, no job submitted
    r = client.post(f"/runs/{rid}/confirm")
    assert r.status_code == 409
    assert r.json()["code"] == "not_previewed"


# --- FR-33 / FR-34: undo error contracts ---------------------------------- #


def test_undo_last_empty_history_409_fr33(client):
    """FR-33: undoLast with no executed batches → 409 history_empty."""
    r = client.post("/undo/last")
    assert r.status_code == 409
    assert r.json()["code"] == "history_empty"


def test_undo_unknown_batch_404_fr34(client):
    """FR-34: undo of an unknown batch_id → 404."""
    r = client.post("/undo/00000000-0000-0000-0000-000000000000")
    assert r.status_code == 404
    assert r.json()["code"] == "not_found"


# --- FR-32 / NFR-12: history listing & filtering -------------------------- #


def test_history_empty_by_default_fr32(client):
    """FR-32: history is empty before any confirm."""
    r = client.get("/history")
    assert r.status_code == 200
    assert r.json() == {"batches": [], "total": 0}


def test_history_limit_zero_rejected_422(client):
    """Query validation: limit must be ≥ 1 (FastAPI 422)."""
    r = client.get("/history?limit=0")
    assert r.status_code == 422


def test_history_state_filter_nfr12(client):
    """NFR-12: history supports ?state= filtering over executed/undone."""
    rid = _seed_run()
    b1 = _seed_batch(rid, 1)
    b2 = _seed_batch(rid, 2)
    _STATE["stores"].mark_undone(b2, "2026-01-02T00:00:00Z")

    executed = client.get("/history?state=executed").json()
    assert executed["total"] == 1
    assert executed["batches"][0]["batch_id"] == b1

    undone = client.get("/history?state=undone").json()
    assert undone["total"] == 1
    assert undone["batches"][0]["batch_id"] == b2


def test_history_detail_unknown_404_nfr12(client):
    """NFR-12: unknown batch detail → 404."""
    r = client.get("/history/unknown-batch-id")
    assert r.status_code == 404


def test_history_detail_returns_operations_nfr12(client):
    """NFR-12: a batch detail includes its operations for audit reconstruction."""
    rid = _seed_run()
    bid = _seed_batch(rid, 1)
    r = client.get(f"/history/{bid}")
    assert r.status_code == 200
    body = r.json()
    assert body["batch_id"] == bid
    assert len(body["operations"]) == 1
    assert body["operations"][0]["inverse_kind"] == "move"


# --- NFR-7: loopback binding is the documented access-control boundary ----- #


def test_main_binds_loopback_only_nfr7():
    """NFR-7/§2.1: the __main__ entrypoint binds 127.0.0.1 (no auth layer exists).

    A static guard: loopback binding *is* the access-control boundary, so the
    source must not advertise a non-loopback default host.
    """
    source = app.__file__
    with open(source, encoding="utf-8") as fh:
        text = fh.read()
    assert 'host="127.0.0.1"' in text or "host='127.0.0.1'" in text
    assert "uvicorn.run" in text
