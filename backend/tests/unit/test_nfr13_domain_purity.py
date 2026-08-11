"""NFR-13 — domain isolation (maintainability).

SPEC §2.2 / NFR-13 AC: "A static import analysis of the domain layer shows zero
imports of third-party EXIF/video libraries and zero ``os.*`` / pathlib
side-effect calls outside BC-8."

The domain package (``backend/domain/``) must depend only on the stdlib,
``pydantic`` (the schema lib), and itself — never on media decoders, persistence
backends, the network stack, or the filesystem. This test enforces that
architectural invariant statically so a later change cannot silently re-couple
the domain to an adapter or framework.
"""

from __future__ import annotations

import ast
import importlib
from pathlib import Path

import pytest

DOMAIN_DIR = Path(__file__).resolve().parents[2] / "domain"

# Third-party media/decoder, persistence, and network libs the domain must NOT import.
# (pydantic + the stdlib are allowed; fastapi.status constants are tolerated.)
BANNED_IMPORTS = {
    "PIL",
    "pillow_heif",
    "rawpy",
    "av",
    "cv2",
    "numpy",
    "imageio",
    "pyheif",
    "exifread",
    "sqlalchemy",
    "sqlite3",
    "requests",
    "httpx",
    "uvicorn",
}

# pathlib methods that mutate the filesystem (forbidden in the pure domain).
_PATH_MUTATIONS = {
    "mkdir",
    "makedirs",
    "rmdir",
    "unlink",
    "rename",
    "replace",
    "write_bytes",
    "write_text",
    "touch",
    "chmod",
}


def _domain_files() -> list[Path]:
    return sorted(p for p in DOMAIN_DIR.glob("*.py") if p.name != "__init__.py")


@pytest.fixture(scope="module")
def domain_trees() -> dict[Path, ast.AST]:
    return {p: ast.parse(p.read_text(), filename=str(p)) for p in _domain_files()}


def test_domain_imports_no_media_persistence_or_network_libs(domain_trees) -> None:
    """NFR-13: no third-party EXIF/video/persistence/network imports in domain/."""
    violations: list[str] = []
    for path, tree in domain_trees.items():
        for node in ast.walk(tree):
            if isinstance(node, ast.Import):
                for alias in node.names:
                    if alias.name.split(".")[0] in BANNED_IMPORTS:
                        violations.append(f"{path.name}: import {alias.name}")
            elif isinstance(node, ast.ImportFrom):
                root = (node.module or "").split(".")[0]
                # relative imports (level>0) are intra-domain and allowed
                if node.level == 0 and root in BANNED_IMPORTS:
                    violations.append(f"{path.name}: from {node.module} import ...")
    assert not violations, "domain/ has forbidden imports:\n" + "\n".join(violations)


def test_domain_has_no_filesystem_side_effects(domain_trees) -> None:
    """NFR-13: no os.* access and no pathlib-mutation calls in domain/."""
    violations: list[str] = []
    for path, tree in domain_trees.items():
        for node in ast.walk(tree):
            if isinstance(node, ast.Attribute):
                # Any os.<attr> access is forbidden in the pure domain.
                if isinstance(node.value, ast.Name) and node.value.id == "os":
                    violations.append(f"{path.name}: os.{node.attr}")
                # Path(...).<mutation> is forbidden.
                if (
                    node.attr in _PATH_MUTATIONS
                    and isinstance(node.value, ast.Call)
                    and isinstance(node.value.func, ast.Name)
                    and node.value.func.id == "Path"
                ):
                    violations.append(f"{path.name}: Path(...).{node.attr}")
    assert not violations, "domain/ has forbidden side effects:\n" + "\n".join(violations)


def test_domain_imports_cleanly() -> None:
    """Sanity: every domain module imports with no missing/undefined names."""
    for p in _domain_files():
        importlib.import_module(f"domain.{p.stem}")
