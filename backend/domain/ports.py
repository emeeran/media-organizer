from __future__ import annotations

from collections.abc import Iterator
from typing import Protocol

from domain.model import (
    BatchRecord,
    BatchState,
    ContentFingerprint,
    MediaKind,
    MediaMetadata,
    Place,
)


class Fingerprinter(Protocol):  # BC-1 / BC-7 boundary
    def fingerprint(self, path: str, media_kind: MediaKind) -> ContentFingerprint: ...


class MetadataReader(Protocol):  # BC-7 ACL (R2/R3/R9)
    def read(self, path: str, media_kind: MediaKind) -> MediaMetadata: ...


class FilesystemGateway(Protocol):  # BC-8 — SOLE side-effect site (R8)
    def move(self, source: str, destination: str) -> None: ...
    def exists(self, path: str) -> bool: ...
    def size(self, path: str) -> int: ...
    def quick_fingerprint(self, path: str) -> str: ...  # size + partial hash, for FR-35
    def list_dir(self, path: str) -> list[str]: ...  # companion/sidecar discovery (FR-27)
    def walk(self, root: str) -> Iterator[tuple[str, list[str]]]: ...  # (dir, names) (FR-1)


class Geocoder(Protocol):  # BC-4 / BC-7 ACL — offline only (CQ1)
    def reverse(self, latitude: float, longitude: float) -> str | None: ...
    def reverse_place(self, latitude: float, longitude: float) -> Place | None: ...


class Clock(Protocol):  # injectable; deterministic in tests
    def now_utc_iso(self) -> str: ...


class HistoryStore(Protocol):  # BC-6 persistence (CQ3)
    def append_batch(self, batch: BatchRecord) -> None: ...
    def latest_executed_batch_id(self) -> str | None: ...
    def mark_undone(self, batch_id: str, at: str) -> None: ...
    def get(self, batch_id: str) -> BatchRecord | None: ...
    def list(
        self, *, limit: int, offset: int, only_state: BatchState | None = None
    ) -> list[BatchRecord]: ...
    def total(self, only_state: BatchState | None = None) -> int: ...
