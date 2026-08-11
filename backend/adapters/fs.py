from __future__ import annotations

import hashlib
import os
from collections.abc import Iterator

from domain.model import DestinationOccupied


class OSFilesystemGateway:
    """BC-8 ACL — the SOLE site of os.* filesystem mutation (CONTEXT_MAP §1).

    ``move`` refuses to overwrite an existing destination (NFR-3): it raises
    DestinationOccupied rather than clobber. Same-filesystem moves use a single
    atomic ``os.rename``; cross-device moves fall back to copy+delete (only within
    an allowed root — callers validate rooting before moving).
    """

    def move(self, source: str, destination: str) -> None:
        if os.path.exists(destination):
            raise DestinationOccupied(
                "destination already exists", details={"destination": destination}
            )
        os.makedirs(os.path.dirname(destination) or ".", exist_ok=True)
        try:
            os.rename(source, destination)
        except OSError as exc:
            if exc.errno == 18:  # EXDEV — cross-device; copy+delete fallback
                self._copy_then_delete(source, destination)
            else:
                raise

    @staticmethod
    def _copy_then_delete(source: str, destination: str) -> None:
        import shutil

        shutil.copy2(source, destination)
        os.remove(source)

    def exists(self, path: str) -> bool:
        return os.path.exists(path)

    def size(self, path: str) -> int:
        return os.path.getsize(path)

    def quick_fingerprint(self, path: str) -> str:
        """size + md5 of the first 64 KiB (FR-35 undo-safety check)."""
        size = os.path.getsize(path)
        md5 = hashlib.md5()  # nosec: B324 — non-crypto quick fingerprint for change detection
        with open(path, "rb") as fh:
            md5.update(fh.read(65536))
        return f"{size}:{md5.hexdigest()}"

    def list_dir(self, path: str) -> list[str]:
        return sorted(os.listdir(path))

    def walk(self, root: str) -> Iterator[tuple[str, list[str]]]:
        for dirpath, dirnames, filenames in os.walk(root):
            dirnames.sort()
            yield dirpath, sorted(filenames)
