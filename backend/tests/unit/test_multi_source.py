"""Multi-source scanning (FR-1 AC3) + combined destination_root (SPEC §8.3/§8.4).

Self-contained: defines its own content-keyed fake fingerprinter (identical file
bytes ⇒ identical signature ⇒ grouped as duplicates, even across trees).
"""

from __future__ import annotations

import hashlib
from pathlib import Path

import pytest

import app
import infra.jobs
from domain.model import ContentFingerprint, MediaKind


def _content_fp(data: bytes, media_kind: MediaKind) -> ContentFingerprint:
    digest = hashlib.md5(data).digest()  # nosec: test fixture, non-crypto
    phash = int.from_bytes(digest[0:8], "big")
    ahash = int.from_bytes(digest[8:16], "big")
    bits = [(phash >> (i % 32)) & 1 for i in range(64)]
    total = sum(bits) or 1
    hist = [b / total for b in bits]
    if media_kind is MediaKind.VIDEO:
        return ContentFingerprint(
            signature=f"vid:dur:10.0;n:3;kf:{phash};chist:t",
            media_kind=media_kind,
            detail={"duration": 10.0, "n": 3, "keyframes": [phash] * 3, "color_histogram": hist},
        )
    return ContentFingerprint(
        signature=f"ph:{phash};ah:{ahash};dim:100x100;hist:t",
        media_kind=media_kind,
        detail={"phash": phash, "ahash": ahash, "w": 100, "h": 100, "histogram": hist},
    )


class _FakePhotoFP:
    def fingerprint(self, path: str, media_kind: MediaKind) -> ContentFingerprint:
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


def _write(p: Path, data: bytes = b"x") -> Path:
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(data)
    return p


def test_cross_tree_duplicates_grouped_fr1_ac3(client, wait_for_state, fingerprint_patch, tmp_path):
    """FR-1 AC3: a photo present in two source trees → one group spanning both."""
    a = tmp_path / "treeA"
    b = tmp_path / "treeB"
    a.mkdir()
    b.mkdir()
    _write(a / "x.jpg", b"same")
    _write(b / "x.jpg", b"same")  # cross-tree duplicate
    _write(a / "uniq.jpg", b"only-here")

    r = client.post("/runs", json={"source_trees": [str(a), str(b)]})
    assert r.status_code == 202, r.text
    rid = r.json()["run_id"]
    assert r.json()["source_trees"] == [str(a), str(b)]

    prev = wait_for_state(client, rid, "previewed")
    assert prev["summary"]["duplicate_groups"] == 1
    members = prev["groups"][0]["member_paths"]
    assert len(members) == 2
    assert {Path(m).name for m in members} == {"x.jpg"}  # one per tree
    assert prev["summary"]["dupes_to_quarantine"] == 1


def test_destination_root_default_quarantines_under_first_tree(
    client, wait_for_state, fingerprint_patch, tmp_path
):
    """No destination_root → defaults to source_trees[0]; confirm quarantines there."""
    a = tmp_path / "A"
    a.mkdir()
    _write(a / "p.jpg", b"same")
    _write(a / "q.jpg", b"same")  # duplicate of p

    r = client.post("/runs", json={"source_trees": [str(a)]})
    assert r.status_code == 202
    rid = r.json()["run_id"]
    wait_for_state(client, rid, "previewed")

    c = client.post(f"/runs/{rid}/confirm")
    assert c.status_code == 200, c.text
    assert (a / "dupes-found").is_dir()  # default destination_root = a


def test_destination_root_outside_allowed_roots_refused(client, tmp_path, monkeypatch):
    """A destination_root outside ALLOWED_ROOTS → 403 path_not_allowed."""
    a = tmp_path / "A"
    a.mkdir()
    _write(a / "x.jpg", b"z")
    monkeypatch.setenv("ALLOWED_ROOTS", str(a))
    app.initialize_state()

    r = client.post(
        "/runs",
        json={"source_trees": [str(a)], "destination_root": str(tmp_path / "elsewhere")},
    )
    assert r.status_code == 403
    assert r.json()["code"] == "path_not_allowed"


def test_missing_source_tree_refused(client, tmp_path):
    """A non-existent source tree → 400 invalid_source_tree."""
    r = client.post("/runs", json={"source_trees": [str(tmp_path / "missing")]})
    assert r.status_code == 400
    assert r.json()["code"] == "invalid_source_tree"
