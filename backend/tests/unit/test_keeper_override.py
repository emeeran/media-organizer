"""Keeper override (UI #8) + per-file metadata in the preview (UI #7).

The fingerprint fixture is content-keyed (identical bytes ⇒ identical signature ⇒
grouped as duplicates), mirroring tests/unit/test_multi_source.py.
"""

from __future__ import annotations

import hashlib
from pathlib import Path

import pytest

import infra.jobs
from domain.model import ContentFingerprint, DuplicateGroup, MediaKind, RetentionStrategy, _Item
from domain.selection import elect_keeper


def _content_fp(data: bytes) -> ContentFingerprint:
    digest = hashlib.md5(data).digest()  # nosec: test fixture, non-crypto
    phash = int.from_bytes(digest[0:8], "big")
    ahash = int.from_bytes(digest[8:16], "big")
    bits = [(phash >> (i % 32)) & 1 for i in range(64)]
    total = sum(bits) or 1
    hist = [b / total for b in bits]
    return ContentFingerprint(
        signature=f"ph:{phash};ah:{ahash};dim:100x100;hist:t",
        media_kind=MediaKind.PHOTO,
        detail={"phash": phash, "ahash": ahash, "w": 100, "h": 100, "histogram": hist},
    )


class _FakePhotoFP:
    def __init__(self, *args: object, **kwargs: object) -> None:
        # Instantiated as both PillowFingerprinter() and PyAVFingerprinter(sample_count=…).
        pass

    def fingerprint(self, path: str, media_kind: MediaKind) -> ContentFingerprint:
        with open(path, "rb") as fh:
            return _content_fp(fh.read())


@pytest.fixture
def fingerprint_patch(monkeypatch: pytest.MonkeyPatch):
    """Patch the fingerprinter classes the JobManager instantiates (§9)."""
    monkeypatch.setattr(infra.jobs, "PillowFingerprinter", _FakePhotoFP)
    monkeypatch.setattr(infra.jobs, "PyAVFingerprinter", _FakePhotoFP)


def _write(p: Path, data: bytes = b"same") -> Path:
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(data)
    return p


def _item(path: str) -> _Item:
    return _Item(
        path=path,
        media_kind=MediaKind.PHOTO,
        size_bytes=len(b"same"),
        capture_date=None,
        mtime=None,
        latitude=None,
        longitude=None,
        signature="s",
        fingerprint=ContentFingerprint(signature="s", media_kind=MediaKind.PHOTO),
    )


# ---- unit: forced keeper election ------------------------------------- #


def test_elect_keeper_forced_override_unit():
    """A forced keeper path is honored; a non-member path falls back to strategy."""
    group = DuplicateGroup(
        group_id="g1",
        signature="s",
        media_kind=MediaKind.PHOTO,
        members=[_item("/d/a.jpg"), _item("/d/b.jpg"), _item("/d/c.jpg")],
    )
    # Original strategy tiebreaks on min path → a.jpg.
    assert elect_keeper(group, RetentionStrategy.ORIGINAL).path == "/d/a.jpg"
    # Manual override to c.jpg is honored.
    assert (
        elect_keeper(group, RetentionStrategy.ORIGINAL, forced_keeper_path="/d/c.jpg").path
        == "/d/c.jpg"
    )
    # A forced path that isn't a member falls through to the strategy (no error).
    fallback = elect_keeper(group, RetentionStrategy.ORIGINAL, forced_keeper_path="/nope")
    assert fallback.path == "/d/a.jpg"


# ---- E2E: members field (#7) + /keepers override → confirm (#8) ------- #


def _three_dupes(root: Path) -> dict[str, str]:
    for n in ("a.jpg", "b.jpg", "c.jpg"):
        _write(root / n, b"same")
    return {n: str(root / n) for n in ("a.jpg", "b.jpg", "c.jpg")}


def test_preview_exposes_member_metadata_ui7(client, wait_for_state, fingerprint_patch, tmp_path):
    """#7: each group member carries size_bytes + capture_date (+ media_kind, path)."""
    root = tmp_path / "lib"
    root.mkdir()
    paths = _three_dupes(root)

    rid = client.post("/runs", json={"source_trees": [str(root)]}).json()["run_id"]
    prev = wait_for_state(client, rid, "previewed")

    members = prev["groups"][0]["members"]
    assert {m["path"] for m in members} == set(paths.values())
    for m in members:
        assert m["media_kind"] == "photo"
        assert m["size_bytes"] == len(b"same")
        assert m["capture_date"] is None


def test_keeper_override_replans_and_confirm_executes_ui8(
    client, wait_for_state, fingerprint_patch, tmp_path
):
    """#8: override the keeper, then confirm executes the overridden plan."""
    root = tmp_path / "lib"
    root.mkdir()
    paths = _three_dupes(root)

    rid = client.post("/runs", json={"source_trees": [str(root)]}).json()["run_id"]
    prev = wait_for_state(client, rid, "previewed")
    gid = prev["groups"][0]["group_id"]
    # Default keeper (Original, min-path tiebreak) is a.jpg.
    assert prev["groups"][0]["keeper_path"] == paths["a.jpg"]

    # Override to c.jpg → preview recomputed.
    r = client.post(f"/runs/{rid}/keepers", json={"overrides": {gid: paths["c.jpg"]}})
    assert r.status_code == 200, r.text
    new = r.json()
    assert new["groups"][0]["keeper_path"] == paths["c.jpg"]
    is_keeper = {
        o["source"]: o["is_keeper"] for o in new["operations"] if o["source"] in paths.values()
    }
    assert is_keeper[paths["c.jpg"]] is True
    assert is_keeper[paths["a.jpg"]] is False

    # Confirm executes the overridden plan: c.jpg stays; a.jpg + b.jpg move.
    c = client.post(f"/runs/{rid}/confirm")
    assert c.status_code == 200, c.text
    assert (root / "c.jpg").exists()
    assert not (root / "a.jpg").exists()
    assert not (root / "b.jpg").exists()
    assert (root / "dupes-found").is_dir()


def test_keeper_override_invalid_member_400(client, wait_for_state, fingerprint_patch, tmp_path):
    root = tmp_path / "lib"
    root.mkdir()
    _three_dupes(root)
    rid = client.post("/runs", json={"source_trees": [str(root)]}).json()["run_id"]
    prev = wait_for_state(client, rid, "previewed")
    gid = prev["groups"][0]["group_id"]

    r = client.post(f"/runs/{rid}/keepers", json={"overrides": {gid: "/not/a/member.jpg"}})
    assert r.status_code == 400


def test_keeper_override_unknown_run_404(client):
    r = client.post("/runs/00000000-0000-0000-0000-000000000000/keepers", json={"overrides": {}})
    assert r.status_code == 404
