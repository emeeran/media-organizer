"""FR-40 — thumbnail endpoint (SPEC §5.13).

`GET /media/thumb` serves server-resized JPEGs only for paths under a non-empty
`ALLOWED_ROOTS`, loopback-only. These cover all five FR-40 ACs.
"""

from __future__ import annotations

from pathlib import Path

from PIL import Image

import app


def _allow_only(monkeypatch, root: Path) -> None:
    monkeypatch.setenv("ALLOWED_ROOTS", str(root))
    app.initialize_state()


def test_thumb_allowed_photo_fr40_ac1(client, tmp_path, monkeypatch):
    """AC1: an allowed photo under ALLOWED_ROOTS → 200 image/jpeg thumbnail."""
    Image.new("RGB", (400, 300), (20, 80, 160)).save(tmp_path / "a.jpg")
    _allow_only(monkeypatch, tmp_path)
    r = client.get("/media/thumb", params={"path": str(tmp_path / "a.jpg"), "size": 120})
    assert r.status_code == 200, r.text
    assert r.headers["content-type"] == "image/jpeg"
    assert r.content[:3] == b"\xff\xd8\xff"  # JPEG SOI — valid JPEG bytes
    assert len(r.content) < (tmp_path / "a.jpg").stat().st_size  # resized, not original


def test_thumb_outside_root_refused_fr40_ac2(client, tmp_path, monkeypatch):
    """AC2: a path outside ALLOWED_ROOTS → 403 path_not_allowed."""
    _allow_only(monkeypatch, tmp_path)
    r = client.get("/media/thumb", params={"path": "/etc/hostname"})
    assert r.status_code == 403
    assert r.json()["code"] == "path_not_allowed"


def test_thumb_empty_roots_refused_fr40_ac3(client, tmp_path, monkeypatch):
    """AC3: an empty ALLOWED_ROOTS → 403 (refuse, never serve arbitrary files)."""
    monkeypatch.setenv("ALLOWED_ROOTS", "")
    app.initialize_state()
    Image.new("RGB", (50, 50)).save(tmp_path / "a.jpg")
    r = client.get("/media/thumb", params={"path": str(tmp_path / "a.jpg")})
    assert r.status_code == 403
    assert r.json()["code"] == "path_not_allowed"


def test_thumb_unreadable_fr40_ac4(client, tmp_path, monkeypatch):
    """AC4: an unreadable/corrupt file under an allowed root → 422 unreadable."""
    _allow_only(monkeypatch, tmp_path)
    (tmp_path / "bad.jpg").write_bytes(b"definitely not a JPEG")
    r = client.get("/media/thumb", params={"path": str(tmp_path / "bad.jpg")})
    assert r.status_code == 422
    assert r.json()["code"] == "unreadable"


def test_thumb_corrupt_video_is_422_fr40_ac5(client, tmp_path, monkeypatch):
    """AC5 (updated for #2 video thumbnails): a *corrupt* video → 422 unreadable.
    Valid videos now return a first-keyframe JPEG (see test_video_thumbs.py)."""
    _allow_only(monkeypatch, tmp_path)
    (tmp_path / "clip.mp4").write_bytes(b"\x00\x00\x00")
    r = client.get("/media/thumb", params={"path": str(tmp_path / "clip.mp4")})
    assert r.status_code == 422
    assert r.json()["code"] == "unreadable"
