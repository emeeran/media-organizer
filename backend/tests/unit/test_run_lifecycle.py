"""End-to-end run-lifecycle tests — FR-3, FR-4, FR-6, FR-8, FR-9, FR-11, FR-12,
FR-13, FR-18, FR-19, FR-20, FR-21, FR-23, FR-24, FR-25, FR-27, FR-28, FR-29,
FR-30, FR-31, FR-32, FR-33, FR-35, FR-39; NFR-3, NFR-4, NFR-5, NFR-14.

These drive the REAL HTTP pipeline (scan → detect → plan → validate → persist →
confirm → execute → history → undo) over real temp files. Because the optional
Pillow/PyAV decoders are absent here, the fingerprinter classes are monkey-
patched with deterministic, content-keyed fakes: identical file bytes ⇒
identical signature ⇒ detected as duplicates; different bytes ⇒ not grouped.
This keeps the suite decoder-independent while exercising every real code path.
"""

from __future__ import annotations

import datetime
import hashlib
import os
from pathlib import Path, PurePath

import pytest

import infra.jobs
from domain.model import ContentFingerprint, MediaKind, UnsupportedFormat
from infra.runtime import _STATE

# --- Deterministic fake fingerprinters ------------------------------------- #


def _content_fp(data: bytes, media_kind: MediaKind) -> ContentFingerprint:
    digest = hashlib.md5(data).digest()  # nosec: test fixture, non-crypto
    phash = int.from_bytes(digest[0:8], "big")
    ahash = int.from_bytes(digest[8:16], "big")
    bits = [(phash >> (i % 32)) & 1 for i in range(64)]
    total = sum(bits) or 1
    hist = [b / total for b in bits]
    if media_kind is MediaKind.VIDEO:
        n = 10
        kfs = [phash] * n
        ch = [((phash >> (i % 32)) & 1) / 2 for i in range(24)]
        cs = sum(ch) or 1
        ch = [v / cs for v in ch]
        sig = f"vid:dur:10.000;n:{n};kf:test;chist:test"
        return ContentFingerprint(
            signature=sig,
            media_kind=media_kind,
            detail={"duration": 10.0, "n": n, "keyframes": kfs, "color_histogram": ch},
        )
    sig = f"ph:{phash};ah:{ahash};dim:100x100;hist:test"
    return ContentFingerprint(
        signature=sig,
        media_kind=media_kind,
        detail={"phash": phash, "ahash": ahash, "w": 100, "h": 100, "histogram": hist},
    )


class _FakePhotoFP:
    """Photo fingerprinter: content-keyed; can flag names unsupported/corrupt."""

    unsupported: set[str] = set()
    corrupt: set[str] = set()

    def fingerprint(self, path: str, media_kind: MediaKind) -> ContentFingerprint:
        name = Path(path).name
        if name in self.unsupported:
            raise UnsupportedFormat(f"unsupported: {name}")
        if name in self.corrupt:
            raise RuntimeError(f"corrupt: {name}")
        with open(path, "rb") as fh:
            return _content_fp(fh.read(), MediaKind.PHOTO)


class _FakeVideoFP:
    def __init__(self, sample_count: int = 10) -> None:
        self.sample_count = sample_count

    def fingerprint(self, path: str, media_kind: MediaKind) -> ContentFingerprint:
        with open(path, "rb") as fh:
            return _content_fp(fh.read(), MediaKind.VIDEO)


@pytest.fixture
def fingerprint_patch(monkeypatch: pytest.MonkeyPatch):
    """Patch the fingerprinter classes the JobManager instantiates (§9)."""
    monkeypatch.setattr(infra.jobs, "PillowFingerprinter", _FakePhotoFP)
    monkeypatch.setattr(infra.jobs, "PyAVFingerprinter", _FakeVideoFP)
    monkeypatch.setattr(_FakePhotoFP, "unsupported", set())
    monkeypatch.setattr(_FakePhotoFP, "corrupt", set())
    return _FakePhotoFP


# --- Helpers --------------------------------------------------------------- #


def _run_to_preview(client, wait_for_state, source_tree, **cfg) -> tuple[str, dict]:
    body = {"source_tree": str(source_tree), **cfg}
    r = client.post("/runs", json=body)
    assert r.status_code == 202, r.text
    run_id = r.json()["run_id"]
    wait_for_state(client, run_id, "previewed")
    r2 = client.get(f"/runs/{run_id}")
    assert r2.status_code == 200
    return run_id, r2.json()


def _write(root: Path, rel: str, content: bytes = b"x") -> Path:
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(content)
    return p


def _set_mtime(path: Path, y: int, mo: int, d: int) -> None:
    ts = datetime.datetime(y, mo, d, 10, 0, 0).timestamp()
    os.utime(path, (ts, ts))


def _snapshot(root: Path) -> dict:
    out = {}
    for dirpath, _, names in os.walk(root):
        for n in names:
            p = Path(dirpath) / n
            out[str(p.relative_to(root))] = p.stat().st_size
    return out


def _parts(path: str) -> list[str]:
    return PurePath(path).parts


# --- NFR-5 / FR-30: preview is side-effect-free ---------------------------- #


def test_preview_has_no_filesystem_side_effects_nfr5_fr30(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """NFR-5/FR-30 AC: a snapshot diff before vs after POST /runs is identical."""
    root = make_tree()
    _write(root, "a.jpg", b"same")
    _write(root, "b.jpg", b"same")
    before = _snapshot(root)

    _run_to_preview(client, wait_for_state, root)

    assert _snapshot(root) == before
    assert not (root / "dupes-found").exists()  # quarantine never created pre-confirm


# --- FR-8 / FR-9 / FR-12 / FR-23: detection + disposition via the API ------- #


def test_preview_detects_duplicate_group_fr8_fr9_fr12_fr23(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """FR-8/9/12/23: two identical files → one group, one keeper, one dupe-1."""
    root = make_tree()
    _write(root, "a.jpg", b"same")
    _write(root, "b.jpg", b"same")
    _, preview = _run_to_preview(client, wait_for_state, root)

    assert preview["inventory_count"] == 2
    s = preview["summary"]
    assert s["duplicate_groups"] == 1
    assert s["keepers"] == 1
    assert s["dupes_to_quarantine"] == 1
    assert s["moves_planned"] == 1
    assert len(preview["groups"]) == 1
    g = preview["groups"][0]
    assert sorted(g["member_paths"]) == sorted([str(root / "a.jpg"), str(root / "b.jpg")])
    assert g["keeper_path"] in g["member_paths"]
    assert len(g["dupes"]) == 1
    assert sorted(op["kind"] for op in preview["operations"]) == ["keep", "move"]


def test_preview_inplace_keeps_retained_files_fr20_fr21(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """FR-20/21: a unique file under InPlace is kept (no MOVE planned)."""
    root = make_tree()
    _write(root, "solo.jpg", b"unique")
    _, preview = _run_to_preview(client, wait_for_state, root)

    assert preview["summary"]["duplicate_groups"] == 0
    assert preview["summary"]["unique_files"] == 1
    assert preview["summary"]["moves_planned"] == 0
    assert all(op["kind"] == "keep" for op in preview["operations"])


def test_preview_is_deterministic_across_runs_fr11_nfr4(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """FR-11/NFR-4 AC: identical content ⇒ byte-identical plans across runs."""
    root = make_tree()
    _write(root, "a.jpg", b"same")
    _write(root, "b.jpg", b"same")
    _write(root, "c.jpg", b"distinct")

    _, p1 = _run_to_preview(client, wait_for_state, root)
    _, p2 = _run_to_preview(client, wait_for_state, root)

    def sig(p):
        return [(o["seq"], o["kind"], o["source"], o["destination"]) for o in p["operations"]]

    assert sig(p1) == sig(p2)
    assert [g["keeper_path"] for g in p1["groups"]] == [g["keeper_path"] for g in p2["groups"]]


def test_keeper_elected_earliest_under_original_fr13(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """FR-13 AC1: Original keeps the earliest (here: by mtime, capture absent)."""
    root = make_tree()
    old = _write(root, "old.jpg", b"same")
    new = _write(root, "new.jpg", b"same")
    _set_mtime(old, 2026, 1, 1)
    _set_mtime(new, 2026, 6, 1)

    _, preview = _run_to_preview(client, wait_for_state, root)
    keeper = preview["groups"][0]["keeper_path"]
    assert keeper.endswith("old.jpg")


# --- FR-18 / FR-19: organization modes (e2e) ------------------------------- #


def test_bydate_organizes_into_year_month_fr18(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """FR-18 AC: ByDate (month) moves a retained file into <root>/YYYY/YYYY-MM/."""
    root = make_tree()
    f = _write(root, "solo.jpg", b"unique")
    _set_mtime(f, 2026, 3, 15)  # capture absent (no Pillow) → mtime fallback

    _, preview = _run_to_preview(
        client, wait_for_state, root, organization_mode="ByDate", date_granularity="month"
    )
    moves = [op for op in preview["operations"] if op["kind"] == "move"]
    assert len(moves) == 1
    parts = _parts(moves[0]["destination"])
    assert "2026" in parts and "2026-03" in parts


def test_bylocation_unknown_bucket_without_gps_fr19(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """FR-19 AC2: no GPS (no Pillow EXIF) → ByLocation buckets under _unknown_location."""
    root = make_tree()
    _write(root, "solo.jpg", b"unique")
    _, preview = _run_to_preview(client, wait_for_state, root, organization_mode="ByLocation")
    moves = [op for op in preview["operations"] if op["kind"] == "move"]
    assert len(moves) == 1
    assert "_unknown_location" in _parts(moves[0]["destination"])


# --- FR-27 / FR-4 / FR-3: sidecars, exclude dir, format admission ---------- #


def test_sidecar_relocated_with_dupe_fr27(client, wait_for_state, make_tree, fingerprint_patch):
    """FR-27 AC1: a dupe's .xmp companion is planned to move alongside it."""
    root = make_tree()
    _write(root, "a.jpg", b"same")
    _write(root, "b.jpg", b"same")
    _write(root, "b.xmp", b"sidecar")
    _, preview = _run_to_preview(client, wait_for_state, root)

    sidecar_moves = [
        op for op in preview["operations"] if op["kind"] == "move" and op["source"].endswith(".xmp")
    ]
    assert len(sidecar_moves) == 1
    assert preview["summary"]["sidecars_planned"] == 1


def test_dupes_found_dir_excluded_by_default_fr4(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """FR-4/A14: the quarantine dir is excluded from scanning by default."""
    root = make_tree()
    _write(root, "a.jpg", b"same")
    _write(root, "dupes-found/a.jpg", b"same")  # would-be duplicate, but excluded
    _, preview = _run_to_preview(client, wait_for_state, root)
    assert preview["inventory_count"] == 1
    assert preview["summary"]["duplicate_groups"] == 0


def test_dupes_found_dir_scanned_when_disabled_fr4(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """FR-4: with exclude_dupes_found=false the quarantine dir is scanned."""
    root = make_tree()
    _write(root, "a.jpg", b"same")
    _write(root, "dupes-found/a.jpg", b"same")
    _, preview = _run_to_preview(client, wait_for_state, root, exclude_dupes_found=False)
    assert preview["inventory_count"] == 2
    assert preview["summary"]["duplicate_groups"] == 1


def test_format_admission_and_raw_opt_in_fr3_a12(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """FR-3/A12: only configured formats are admitted; RAW is opt-in."""
    root = make_tree()
    _write(root, "photo.heic", b"x")  # admitted photo
    _write(root, "photo.gif", b"x")  # never admitted
    _write(root, "photo.cr2", b"x")  # RAW, opt-in

    _, p1 = _run_to_preview(client, wait_for_state, root)
    assert p1["inventory_count"] == 1  # only heic

    _, p2 = _run_to_preview(client, wait_for_state, root, include_raw=True)
    assert p2["inventory_count"] == 2  # heic + cr2


# --- FR-6 / NFR-14: skip reporting ----------------------------------------- #


def test_skipped_items_reported_fr6_nfr14(
    client, wait_for_state, make_tree, fingerprint_patch, monkeypatch
):
    """FR-6/NFR-14: unsupported/unreadable items are skipped & reported, not fatal."""
    root = make_tree()
    _write(root, "good.jpg", b"x")
    _write(root, "bad.heic", b"x")
    _write(root, "bad2.jpg", b"x")

    # Flag specific files via the patched class (the JobManager instantiates it).
    monkeypatch.setattr(_FakePhotoFP, "unsupported", {"bad.heic"})
    monkeypatch.setattr(_FakePhotoFP, "corrupt", {"bad2.jpg"})

    run_id, preview = _run_to_preview(client, wait_for_state, root)
    report = client.get(f"/runs/{run_id}/report").json()

    reasons = {Path(s["path"]).name: s["reason"] for s in report["skipped"]}
    assert reasons.get("bad.heic") == "unsupported"
    assert reasons.get("bad2.jpg") == "unreadable"
    assert preview["inventory_count"] == 1  # only good.jpg admitted


# --- FR-29 / FR-31 / FR-32: confirm executes + records history ------------- #


def test_confirm_executes_moves_and_records_history_fr29_fr31_fr32(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """FR-29/31/32: confirm moves the dupe and appends one history batch."""
    root = make_tree()
    _write(root, "a.jpg", b"same")
    _write(root, "b.jpg", b"same")
    run_id, preview = _run_to_preview(client, wait_for_state, root)
    move_op = next(op for op in preview["operations"] if op["kind"] == "move")

    r = client.post(f"/runs/{run_id}/confirm")
    assert r.status_code == 200
    assert r.json()["state"] == "executed"
    assert not Path(move_op["source"]).exists()
    assert Path(move_op["destination"]).exists()

    hist = client.get("/history").json()
    assert hist["total"] == 1
    assert hist["batches"][0]["operations"]  # NFR-12: audit records present


def test_confirm_twice_is_already_executed_fr31(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """FR-31: confirming an already-executed run → 409 already_executed."""
    root = make_tree()
    _write(root, "a.jpg", b"same")
    _write(root, "b.jpg", b"same")
    run_id, _ = _run_to_preview(client, wait_for_state, root)
    assert client.post(f"/runs/{run_id}/confirm").status_code == 200

    r = client.post(f"/runs/{run_id}/confirm")
    assert r.status_code == 409
    assert r.json()["code"] == "already_executed"


def test_confirm_revalidates_and_appends_on_collision_fr28(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """FR-28 AC1 (updated): confirm re-validates; a file planted at a planned
    destination no longer refuses — the move proceeds with the appended
    " (<c>)" collision suffix, the planted file is never overwritten (NFR-3),
    and undo still restores the original path."""
    root = make_tree()
    _write(root, "a.jpg", b"same")
    _write(root, "b.jpg", b"same")
    run_id, preview = _run_to_preview(client, wait_for_state, root)
    move_op = next(op for op in preview["operations"] if op["kind"] == "move")
    # Plant a file exactly where the dupe is planned to land.
    dst = Path(move_op["destination"])
    dst.parent.mkdir(parents=True, exist_ok=True)
    dst.write_bytes(b"planted")

    r = client.post(f"/runs/{run_id}/confirm")
    assert r.status_code == 200
    assert dst.read_bytes() == b"planted"  # never overwritten
    # The dupe landed beside it with the appended suffix.
    suffixed = dst.with_name(dst.stem + " (2)" + dst.suffix)
    assert suffixed.exists()
    assert not Path(move_op["source"]).exists()
    # The executed batch records the suffixed destination (undo-safe)…
    executed = next(op for op in r.json()["operations"] if op["kind"] == "move")
    assert Path(executed["destination"]) == suffixed
    # …and undo restores the original path.
    u = client.post("/undo/last")
    assert u.status_code == 200
    assert Path(move_op["source"]).exists()


# --- FR-33 / FR-35 / NFR-3: undo (e2e) ------------------------------------- #


def test_undo_last_reverts_moves_e2e_fr33(client, wait_for_state, make_tree, fingerprint_patch):
    """FR-33: undoLast moves the dupe back to its original path."""
    root = make_tree()
    _write(root, "a.jpg", b"same")
    _write(root, "b.jpg", b"same")
    run_id, preview = _run_to_preview(client, wait_for_state, root)
    move_op = next(op for op in preview["operations"] if op["kind"] == "move")
    client.post(f"/runs/{run_id}/confirm")

    r = client.post("/undo/last")
    assert r.status_code == 200
    assert r.json()["state"] == "undone"
    assert Path(move_op["source"]).exists()
    assert not Path(move_op["destination"]).exists()


def test_undo_refuses_external_modification_e2e_fr35(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """FR-35 AC: a destination modified after execute → undo refused, file intact."""
    root = make_tree()
    _write(root, "a.jpg", b"same")
    _write(root, "b.jpg", b"same")
    run_id, preview = _run_to_preview(client, wait_for_state, root)
    move_op = next(op for op in preview["operations"] if op["kind"] == "move")
    client.post(f"/runs/{run_id}/confirm")
    Path(move_op["destination"]).write_bytes(b"tampered")

    r = client.post("/undo/last")
    assert r.status_code == 409
    assert r.json()["code"] == "external_modification"
    assert Path(move_op["destination"]).read_bytes() == b"tampered"


def test_undo_refuses_source_path_occupied_e2e_nfr3(
    client, wait_for_state, make_tree, fingerprint_patch
):
    """NFR-3/§8.6: an occupied original source path → undo refused."""
    root = make_tree()
    _write(root, "a.jpg", b"same")
    _write(root, "b.jpg", b"same")
    run_id, preview = _run_to_preview(client, wait_for_state, root)
    move_op = next(op for op in preview["operations"] if op["kind"] == "move")
    client.post(f"/runs/{run_id}/confirm")
    Path(move_op["source"]).write_bytes(b"a new capture")  # occupy original path

    r = client.post("/undo/last")
    assert r.status_code == 409
    assert r.json()["code"] == "source_path_occupied"


# --- FR-30: discard preview ------------------------------------------------ #


def test_discard_previewed_run_204_fr30(client, wait_for_state, make_tree, fingerprint_patch):
    """FR-30: a previewed run can be discarded (DB rows deleted, no FS effect)."""
    root = make_tree()
    _write(root, "a.jpg", b"x")
    run_id, preview = _run_to_preview(client, wait_for_state, root)

    r = client.delete(f"/runs/{run_id}")
    assert r.status_code == 204
    assert _STATE["stores"].get_run(run_id) is None  # durable deletion
    assert (root / "a.jpg").exists()  # no filesystem effect


def test_discard_executed_run_refused_fr30(client, wait_for_state, make_tree, fingerprint_patch):
    """FR-30: discarding an executed run → 409 already_executed (use undo)."""
    root = make_tree()
    _write(root, "a.jpg", b"same")
    _write(root, "b.jpg", b"same")
    run_id, _ = _run_to_preview(client, wait_for_state, root)
    client.post(f"/runs/{run_id}/confirm")

    r = client.delete(f"/runs/{run_id}")
    assert r.status_code == 409
    assert r.json()["code"] == "already_executed"


# --- FR-39: progress stream ------------------------------------------------ #


def test_sse_progress_stream_fr39(client, wait_for_state, make_tree, fingerprint_patch):
    """FR-39: the SSE stream emits ProgressEvents and closes on a terminal state."""
    root = make_tree()
    _write(root, "a.jpg", b"x")
    r0 = client.post("/runs", json={"source_tree": str(root)})
    run_id = r0.json()["run_id"]
    wait_for_state(client, run_id, "previewed")

    r = client.get(f"/runs/{run_id}/events")
    assert r.status_code == 200
    assert "text/event-stream" in r.headers.get("content-type", "")
    assert "data:" in r.text
    assert run_id in r.text


# --- Edge cases ------------------------------------------------------------ #


def test_empty_source_tree_preview_edge(client, wait_for_state, make_tree, fingerprint_patch):
    """Edge: an empty source tree yields a valid empty preview (FR-2/9)."""
    root = make_tree()
    _, preview = _run_to_preview(client, wait_for_state, root)
    assert preview["inventory_count"] == 0
    assert preview["groups"] == []
    assert preview["operations"] == []
    assert preview["summary"]["duplicate_groups"] == 0


def test_non_media_files_not_admitted_edge(client, wait_for_state, make_tree, fingerprint_patch):
    """Edge: files with non-media extensions are not admitted (FR-2/3)."""
    root = make_tree()
    _write(root, "notes.txt", b"x")
    _write(root, "readme.md", b"x")
    _, preview = _run_to_preview(client, wait_for_state, root)
    assert preview["inventory_count"] == 0
