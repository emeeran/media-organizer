"""Utilities: empty-folder cleanup (#1), health check (#8), sanitizer (#11)."""

from __future__ import annotations

from pathlib import Path

from adapters.utilities import find_empty_dirs, preview_sanitize, remove_empty_dirs, run_sanitize
from domain.utilities import sanitize_filename

# --- #1 empty dirs --------------------------------------------------------- #


def test_find_and_remove_empty_dirs(tmp_path):
    (tmp_path / "empty1").mkdir()
    (tmp_path / "keep").mkdir()
    (tmp_path / "keep" / "f.txt").write_text("x")
    (tmp_path / "nested" / "deep").mkdir(parents=True)  # both empty
    dirs = find_empty_dirs([str(tmp_path)])
    names = {Path(d).name for d in dirs}
    assert names == {"empty1", "nested", "deep"}
    removed = remove_empty_dirs(dirs)
    assert len(removed) == 3
    assert not (tmp_path / "empty1").exists()
    assert (tmp_path / "keep").exists()  # non-empty untouched


def test_remove_empty_dirs_refuses_non_empty(tmp_path):
    d = tmp_path / "full"
    d.mkdir()
    (d / "f.txt").write_text("x")
    assert remove_empty_dirs([str(d)]) == []
    assert d.exists()  # rmdir refused — inherent safety


def test_empty_dirs_api(client, tmp_path):
    (tmp_path / "gone").mkdir()
    r = client.post("/cleanup/empty-dirs/preview", json={"roots": [str(tmp_path)]})
    assert r.status_code == 200 and r.json()["count"] == 1
    r2 = client.post("/cleanup/empty-dirs/run", json={"dirs": r.json()["dirs"]})
    assert r2.status_code == 200 and r2.json()["removed"] == 1
    assert not (tmp_path / "gone").exists()


# --- #8 health check ------------------------------------------------------- #


def test_health_check_classifies(client, tmp_path):
    from PIL import Image

    Image.new("RGB", (10, 10)).save(tmp_path / "good.jpg")
    (tmp_path / "zero.jpg").write_bytes(b"")
    (tmp_path / "bad.jpg").write_bytes(b"not an image")
    (tmp_path / "readme.txt").write_text("ignored")
    r = client.post("/utilities/health-check", json={"roots": [str(tmp_path)]})
    assert r.status_code == 200
    data = r.json()
    assert data["scanned"] == 3
    assert [Path(p).name for p in data["zero_byte"]] == ["zero.jpg"]
    assert [Path(p).name for p in data["unreadable"]] == ["bad.jpg"]


# --- #11 sanitizer --------------------------------------------------------- #


def test_sanitize_filename_styles():
    assert sanitize_filename("TARIQ SAKTHI 01.JPG", "lowercase") == "tariq sakthi 01.jpg"
    assert sanitize_filename("tariq sakthi 01.jpg", "title_case") == "Tariq Sakthi 01.jpg"
    assert sanitize_filename("my photo.jpg", "spaces_to_underscores") == "my_photo.jpg"
    assert sanitize_filename("already.jpg", "lowercase") == "already.jpg"  # no-op


def test_sanitize_preview_excludes_noops(tmp_path):
    (tmp_path / "same.jpg").write_bytes(b"1")  # already lowercase → excluded
    (tmp_path / "UPPER File.JPG").write_bytes(b"2")
    renames = preview_sanitize([str(tmp_path)], "lowercase")
    assert [r["new_name"] for r in renames] == ["upper file.jpg"]


def test_sanitize_run_applies_with_collision(tmp_path):
    (tmp_path / "A.jpg").write_bytes(b"1")
    (tmp_path / "a.jpg").write_bytes(b"existing")  # case-fold collision on ext4
    renames = [{"path": str(tmp_path / "A.jpg"), "new_name": "a.jpg"}]
    results = run_sanitize(renames)
    assert "done" in results[0]
    assert Path(results[0]["done"]).name == "a (2).jpg"
    assert (tmp_path / "a.jpg").read_bytes() == b"existing"  # untouched


def test_sanitize_api_roundtrip(client, tmp_path):
    (tmp_path / "UPPER.JPG").write_bytes(b"x")
    r = client.post("/sanitize/preview", json={"roots": [str(tmp_path)], "style": "lowercase"})
    assert r.status_code == 200 and r.json()["count"] == 1
    r2 = client.post("/sanitize/run", json={"renames": r.json()["renames"]})
    assert r2.status_code == 200 and r2.json()["renamed"] == 1
    assert (tmp_path / "upper.jpg").exists() and not (tmp_path / "UPPER.JPG").exists()
