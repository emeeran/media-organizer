"""Case-insensitive destination collisions (SMB/CIFS quarantine dirs).

Real-world report: a NAS destination (CIFS mount) received a 2400-file batch
where group members differed only by filename case ("Tariq Sakthi 090809 02.jpg"
vs "TARIQ SAKTHI 090809 02.jpg"). Case-sensitive bookkeeping treated the two
planned landings as distinct, but on disk they collided → the gateway refused
mid-execution ("destination already exists") and the batch rolled back.

All collision bookkeeping (plan-time resolution, confirm-time re-resolution,
validate_batch uniqueness) now compares case-folded keys. The local test FS is
case-sensitive, so the on-disk half of the collision is simulated by planting
the case-variant file; the bookkeeping half is exercised directly.
"""

from __future__ import annotations

from pathlib import Path

from domain.batch import resolve_existing_destinations, validate_batch
from domain.disposition import _norm_key, _resolve_collision, _split_name


def _fake_gateway_existing(paths: set[str]):
    """A gateway stub whose exists() matches case-INSENSITIVELY (SMB semantics)."""

    class _Gw:
        def exists(self, path: str) -> bool:
            return _norm_key(path) in paths

        def move(self, source: str, destination: str) -> None:  # pragma: no cover
            paths.discard(_norm_key(source))
            paths.add(_norm_key(destination))

    return _Gw()


# --- plan-time resolution -------------------------------------------------- #


def test_resolve_collision_folds_case_for_used_names():
    """Two same-stem names differing only by case must not both be handed out."""
    gw = _fake_gateway_existing(set())
    used: set[str] = set()
    dir_ = Path("/q")
    first = _resolve_collision("Tariq Photo dupe-1", "jpg", dir_, used, gw)
    second = _resolve_collision("TARIQ PHOTO DUPE-1", "jpg", dir_, used, gw)
    assert _norm_key(str(dir_ / first)) != _norm_key(str(dir_ / second))
    assert second.endswith("(2).jpg")


def test_resolve_collision_folds_case_against_disk():
    """A case-variant of an existing on-disk file counts as taken (SMB)."""
    dir_ = Path("/q")
    existing = str(dir_ / "Tariq Photo dupe-1.jpg")
    gw = _fake_gateway_existing({_norm_key(existing)})
    used: set[str] = set()
    name = _resolve_collision("tariq photo dupe-1", "JPG", dir_, used, gw)
    assert _norm_key(str(dir_ / name)) != _norm_key(existing)
    assert name.endswith("(2).JPG")  # original case of THIS file's ext preserved


# --- confirm-time re-resolution + validation ------------------------------- #


def test_two_case_variant_ops_re_resolve(make_op, tmp_path):
    """The reported bug, reproduced: two MOVEs whose destinations differ only by
    case. Confirm-time re-resolution must give the second a suffixed name."""
    dest_dir = tmp_path / "dupes-found"
    dest_dir.mkdir()
    a = make_op(
        seq=1,
        source=str(tmp_path / "a.jpg"),
        destination=str(dest_dir / "Tariq Sakthi dupe-1.jpg"),
    )
    b = make_op(
        seq=2,
        source=str(tmp_path / "b.jpg"),
        destination=str(dest_dir / "TARIQ SAKTHI dupe-1.jpg"),
    )
    resolve_existing_destinations([a, b], _fake_gateway_existing(set()))
    assert _norm_key(a.destination) != _norm_key(b.destination)
    assert b.destination.endswith("dupe-1 (2).jpg")
    assert b.inverse_source == b.destination  # undo stays correct


def test_validate_batch_rejects_case_variant_duplicate(make_op, tmp_path):
    """validate_batch treats case-variant duplicate destinations as a conflict."""
    dest_dir = tmp_path / "dupes-found"
    dest_dir.mkdir()
    a = make_op(
        seq=1,
        source=str(tmp_path / "a.jpg"),
        destination=str(dest_dir / "x dupe-1.jpg"),
    )
    b = make_op(
        seq=2,
        source=str(tmp_path / "b.jpg"),
        destination=str(dest_dir / "X DUPE-1.jpg"),
    )
    from domain.model import ValidationFailed

    try:
        validate_batch([a, b], tmp_path.resolve(), [], _fake_gateway_existing(set()))
    except ValidationFailed as exc:
        assert exc.code == "validation_failed"
        assert "duplicate destination" in exc.message
    else:  # pragma: no cover
        raise AssertionError("case-variant duplicate destination must fail validation")


# --- split_name sanity ----------------------------------------------------- #


def test_split_name_preserves_case():
    assert _split_name("A.JPG") == ("A", "JPG")
