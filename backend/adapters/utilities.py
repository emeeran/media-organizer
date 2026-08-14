"""Filesystem-touching halves of the library utilities (NFR-13: mutations live
in adapters/). Empty-dir discovery/removal (#1) + sanitize preview/run (#11)."""

from __future__ import annotations

import os
from pathlib import Path

from domain.disposition import _norm_key
from domain.utilities import sanitize_filename


def find_empty_dirs(roots: list[str]) -> list[str]:
    """Bottom-up collect directories with no files — a dir containing only
    *collected-empty* subdirs counts as empty too (they'd be removed together)."""
    empty: list[str] = []
    empty_set: set[str] = set()
    seen: set[str] = set()
    for root in roots:
        for dirpath, _dirs, _names in os.walk(root, topdown=False):
            real = str(Path(dirpath).resolve())
            if real in seen:
                continue
            seen.add(real)
            try:
                entries = os.listdir(dirpath)
            except OSError:
                continue
            if not entries or all(str(Path(dirpath) / e) in empty_set for e in entries):
                empty.append(dirpath)
                empty_set.add(dirpath)
    return sorted(empty)


def remove_empty_dirs(dirs: list[str]) -> list[str]:
    """rmdir each provably-empty dir, deepest-first (rmdir refuses non-empty —
    inherent safety). Returns the dirs actually removed."""
    removed: list[str] = []
    for d in sorted(dirs, key=lambda p: -p.count("/")):  # children before parents
        try:
            os.rmdir(d)
            removed.append(d)
        except OSError:
            pass  # not empty / vanished / no permission — skip honestly
    return removed


def preview_sanitize(roots: list[str], style: str, skip_dirs: set[str] | None = None) -> list[dict]:
    """Compute renames: [{path, new_name}]; no-op renames excluded."""
    skip = skip_dirs or {"dupes-found"}
    renames: list[dict] = []
    for root in roots:
        for dirpath, dirnames, filenames in os.walk(root):
            dirnames[:] = [d for d in dirnames if d not in skip]
            for fname in filenames:
                new = sanitize_filename(fname, style)
                if new != fname:
                    renames.append({"path": os.path.join(dirpath, fname), "new_name": new})
    return sorted(renames, key=lambda r: r["path"])


def run_sanitize(renames: list[dict]) -> list[dict]:
    """Apply each rename within its own directory; collision-suffixed; returns
    per-rename results with done/error."""
    results: list[dict] = []
    used_by_dir: dict[str, set[str]] = {}
    for entry in renames:
        src = Path(entry["path"])
        new_name = entry["new_name"]
        try:
            taken = used_by_dir.get(str(src.parent))
            if taken is None:
                taken = {_norm_key(p) for p in os.listdir(src.parent)}
                used_by_dir[str(src.parent)] = taken
            taken.discard(_norm_key(src.name))  # a file never collides with itself
            candidate = new_name
            c = 2
            stem, ext = (new_name.rsplit(".", 1) + [""])[:2] if "." in new_name else (new_name, "")
            ext = f".{ext}" if ext else ""
            while _norm_key(candidate) in taken or (src.parent / candidate).exists():
                candidate = f"{stem} ({c}){ext}"
                c += 1
            dest = src.parent / candidate
            os.rename(src, dest)
            taken.add(_norm_key(candidate))
            results.append({"path": str(src), "done": str(dest)})
        except OSError as exc:
            results.append({"path": str(src), "error": str(exc)})
    return results
