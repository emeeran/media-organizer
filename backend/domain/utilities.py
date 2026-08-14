"""Library utilities: pure planning halves (#1 cleanup, #11 sanitizer).

The FS-mutating/reading halves live in ``adapters/utilities.py`` (NFR-13:
domain/ has no filesystem side effects). Style mapping is pure and stays here.
"""

from __future__ import annotations

SANITIZE_STYLES = ("lowercase", "title_case", "spaces_to_underscores")


def sanitize_filename(name: str, style: str) -> str:
    """Map one filename per the chosen style (applies to stem AND extension).
    Returns the input unchanged when the style is a no-op for it."""
    if style == "lowercase":
        return name.lower()
    stem, ext = name, ""
    if "." in name:
        stem, ext = name.rsplit(".", 1)
        ext = f".{ext}"
    if style == "title_case":
        new_stem = " ".join(w[:1].upper() + w[1:] for w in stem.split(" ") if w)
    elif style == "spaces_to_underscores":
        new_stem = stem.replace(" ", "_")
    else:
        raise ValueError(f"unknown sanitize style: {style}")
    return f"{new_stem}{ext}"
