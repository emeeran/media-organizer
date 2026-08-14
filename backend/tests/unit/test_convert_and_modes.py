"""PNG→JPG converter + standalone run modes (Dedupe / Organize / Both)."""

from __future__ import annotations

import os
from pathlib import Path

from adapters.convert import PngToJpgConverter
from domain.model import RunMode, UnsupportedFormat


def _make_png(path: Path, color=(200, 30, 30), exif: bytes | None = None) -> None:
    from PIL import Image

    img = Image.new("RGB", (40, 40), color)
    params = {"format": "PNG"}
    if exif:
        params["exif"] = exif
    img.save(path, **params)


# --- converter unit -------------------------------------------------------- #


def test_convert_roundtrip_and_delete(tmp_path):
    png = tmp_path / "a.png"
    _make_png(png)
    jpg = PngToJpgConverter().convert(str(png))
    assert Path(jpg).suffix == ".jpg"
    assert Path(jpg).exists() and Path(jpg).stat().st_size > 0
    assert not png.exists()  # original deleted after verified write


def test_convert_preserves_exif(tmp_path):
    from PIL import Image

    exif = Image.Exif()
    exif[306] = "2026:01:01 10:00:00"  # DateTime
    png = tmp_path / "exif.png"
    _make_png(png, exif=exif.tobytes())
    jpg = PngToJpgConverter().convert(str(png))
    with Image.open(jpg) as im:
        assert im.getexif().get(306) == "2026:01:01 10:00:00"


def test_convert_no_overwrite_bumps_suffix(tmp_path):
    existing = tmp_path / "a.jpg"
    existing.write_bytes(b"keep me")
    png = tmp_path / "a.png"
    _make_png(png)
    jpg = PngToJpgConverter().convert(str(png))
    assert Path(jpg).name == "a (2).jpg"
    assert existing.read_bytes() == b"keep me"  # never overwritten


def test_convert_case_variant_no_overwrite(tmp_path):
    existing = tmp_path / "A.JPG"
    existing.write_bytes(b"x")
    png = tmp_path / "a.png"
    _make_png(png)
    jpg = PngToJpgConverter().convert(str(png))
    assert Path(jpg).name == "a (2).jpg"  # SMB-style case-fold collision avoided


def test_convert_rejects_non_png(tmp_path):
    other = tmp_path / "b.jpg"
    _make_png(tmp_path / "b.png")
    os.rename(tmp_path / "b.png", other)
    try:
        PngToJpgConverter().convert(str(other))
    except UnsupportedFormat:
        assert other.exists()  # untouched
    else:  # pragma: no cover
        raise AssertionError("non-PNG must be rejected")


def test_convert_corrupt_png_left_in_place(tmp_path):
    corrupt = tmp_path / "bad.png"
    corrupt.write_bytes(b"this is not a png")
    try:
        PngToJpgConverter().convert(str(corrupt))
    except Exception:
        assert corrupt.exists()  # failed decode leaves the original
        assert not (tmp_path / "bad.jpg").exists()
    else:  # pragma: no cover
        raise AssertionError("corrupt PNG must raise")


# --- API ------------------------------------------------------------------- #


def test_convert_preview_and_run_endpoints(client, tmp_path):
    _make_png(tmp_path / "one.png")
    _make_png(tmp_path / "two.PNG")
    (tmp_path / "nested").mkdir()
    _make_png(tmp_path / "nested" / "three.png")
    (tmp_path / "ignore.txt").write_text("x")

    r = client.post("/convert/preview", json={"source_tree": str(tmp_path)})
    assert r.status_code == 200
    data = r.json()
    assert data["count"] == 3  # finds .png + .PNG, recursive, skips others
    assert all(p.lower().endswith(".png") for p in data["paths"])

    r2 = client.post("/convert/run", json={"paths": data["paths"]})
    assert r2.status_code == 200
    out = r2.json()
    assert out["converted"] == 3 and out["failed"] == 0
    assert not any(Path(p).exists() for p in data["paths"])  # originals deleted
    assert (tmp_path / "one.jpg").exists()
    assert (tmp_path / "two.jpg").exists()
    assert (tmp_path / "nested" / "three.jpg").exists()


def test_convert_run_reports_per_file_errors(client, tmp_path):
    good = tmp_path / "good.png"
    _make_png(good)
    bad = tmp_path / "bad.png"
    bad.write_bytes(b"garbage")
    r = client.post("/convert/run", json={"paths": [str(good), str(bad)]})
    assert r.status_code == 200
    out = r.json()
    assert out["converted"] == 1 and out["failed"] == 1
    assert (tmp_path / "good.jpg").exists() and not good.exists()
    assert bad.exists()  # failed conversion leaves the original
    err_entry = next(e for e in out["results"] if "error" in e)
    assert "bad" in err_entry["source"]


# --- run modes ------------------------------------------------------------- #


def test_run_mode_organize_skips_detection(make_tree, make_item, run_cfg, os_gateway):
    """Organize mode: _plan is given zero groups, so every file is retained and
    organized — no keeper election, no quarantine."""
    from adapters.geocode import OfflineGeocoder
    from config import load_settings
    from domain.detector import form_duplicate_groups  # noqa: F401 (proves import path)
    from infra.jobs import JobManager, RunSnapshot

    root = make_tree()
    paths = [str(root / "a.jpg"), str(root / "b.jpg"), str(root / "c.jpg")]
    for p in paths:
        Path(p).write_bytes(b"x")
    items = [make_item(p, key="dup") for p in paths]  # identical → one dupe group normally
    cfg = run_cfg(
        source_tree=str(root),
        run_mode=RunMode.ORGANIZE,
        organization_mode="InPlace",
    )
    jm = JobManager(load_settings(), _TestStores(), os_gateway, OfflineGeocoder(), _TestClock())
    snap = RunSnapshot(run_id="t", source_tree=str(root))
    groups, operations, summary, _previews = jm._plan(snap, cfg, items)
    assert groups == []  # detection skipped entirely
    assert summary.duplicate_groups == 0
    assert summary.dupes_to_quarantine == 0
    assert summary.unique_files == 3  # everything retained
    assert not any(op.dupe_label for op in operations)


class _TestStores:
    """Minimal stores stub for _plan (only set_run_state is called)."""

    def set_run_state(self, *a, **k):
        pass


class _TestClock:
    def now_utc_iso(self):
        return "2026-01-01T00:00:00Z"


def test_run_mode_default_is_both():
    from domain.model import RunConfig

    cfg = RunConfig(source_trees=["/tmp/x"])
    assert cfg.run_mode is RunMode.BOTH
