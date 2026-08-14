"""Video thumbnails (#2): PyAV first-keyframe extraction via /media/thumb."""

from __future__ import annotations

from pathlib import Path

import pytest


def _make_mp4(path: Path) -> None:
    import av
    import numpy as np

    with av.open(str(path), "w") as out:
        st = out.add_stream("mpeg4", rate=10)
        st.width = st.height = 64
        st.pix_fmt = "yuv420p"
        arr = np.zeros((64, 64, 3), dtype=np.uint8)
        arr[:, :, 1] = 200  # green frame
        for _ in range(3):
            frame = av.VideoFrame.from_ndarray(arr, format="rgb24")
            for p in st.encode(frame):
                out.mux(p)
        for p in st.encode():
            out.mux(p)


@pytest.fixture
def video_file(tmp_path):
    mp4 = tmp_path / "clip.mp4"
    _make_mp4(mp4)
    return mp4


def test_video_thumbnail_returns_jpeg(client, monkeypatch, video_file):
    monkeypatch.setenv("ALLOWED_ROOTS", str(video_file.parent))
    import app as appmod
    from config import load_settings
    from infra.runtime import _STATE

    _STATE["settings"] = load_settings()
    from fastapi.testclient import TestClient

    c = TestClient(appmod.app)
    r = c.get("/media/thumb", params={"path": str(video_file), "size": 128})
    assert r.status_code == 200, r.text
    assert r.content[:3] == b"\xff\xd8\xff"  # JPEG magic
    assert len(r.content) > 500


def test_video_thumbnail_caches(client, monkeypatch, video_file):
    monkeypatch.setenv("ALLOWED_ROOTS", str(video_file.parent))
    monkeypatch.setenv("HISTORY_DB_PATH", str(video_file.parent / "h.db"))
    import app as appmod
    from config import load_settings
    from infra.runtime import _STATE

    _STATE["settings"] = load_settings()
    from fastapi.testclient import TestClient

    c = TestClient(appmod.app)
    r1 = c.get("/media/thumb", params={"path": str(video_file), "size": 128})
    assert r1.status_code == 200
    thumbs_dir = Path(_STATE["settings"].history_db_path).parent / "thumbs"
    assert any(thumbs_dir.iterdir())  # cache written
    r2 = c.get("/media/thumb", params={"path": str(video_file), "size": 128})
    assert r2.content == r1.content  # cache hit is byte-identical


def test_corrupt_video_is_422(client, monkeypatch, tmp_path):
    bad = tmp_path / "bad.mp4"
    bad.write_bytes(b"not a video")
    monkeypatch.setenv("ALLOWED_ROOTS", str(tmp_path))
    monkeypatch.setenv("HISTORY_DB_PATH", str(tmp_path / "h.db"))
    import app as appmod
    from config import load_settings
    from infra.runtime import _STATE

    _STATE["settings"] = load_settings()
    from fastapi.testclient import TestClient

    c = TestClient(appmod.app)
    r = c.get("/media/thumb", params={"path": str(bad)})
    assert r.status_code == 422
