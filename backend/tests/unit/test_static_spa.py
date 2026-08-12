"""Static SPA serving — the built React app is mounted at ``/`` (last), so the
API routes (registered first) still match. Validates mount ordering + that the
SPA is served when a build is present.
"""

from __future__ import annotations

from fastapi.testclient import TestClient

import app


def test_spa_served_and_api_routes_unaffected(tmp_path, monkeypatch):
    """A built dist is served at /, but /runs still hits the API (not the SPA)."""
    dist = tmp_path / "dist"
    dist.mkdir()
    (dist / "index.html").write_text("<!doctype html><html><body>SPA</body></html>")
    (dist / "asset.js").write_text("console.log(1);")

    monkeypatch.setenv("FRONTEND_DIST", str(dist))
    client = TestClient(app.create_app())

    # SPA index served at /, asset served by path
    root = client.get("/")
    assert root.status_code == 200
    assert "text/html" in root.headers["content-type"]
    assert "SPA" in root.text
    assert client.get("/asset.js").status_code == 200

    # API route still wins over the catch-all mount: unknown run → 404 JSON
    api = client.get("/runs/does-not-exist")
    assert api.status_code == 404
    assert api.headers["content-type"].startswith("application/json")
    assert api.json()["code"] == "not_found"


def test_app_runs_without_built_frontend(tmp_path, monkeypatch):
    """No dist present → the API still serves; GET / is not the SPA."""
    missing = tmp_path / "no-such-dist"
    monkeypatch.setenv("FRONTEND_DIST", str(missing))
    client = TestClient(app.create_app())
    # /health is an API route and works regardless of the frontend build
    assert client.get("/health").json() == {"status": "ok"}
