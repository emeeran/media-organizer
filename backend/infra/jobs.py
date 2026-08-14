from __future__ import annotations

import os
import threading
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass, field
from pathlib import Path, PurePath
from typing import Any

from adapters.fingerprint import PillowFingerprinter, PyAVFingerprinter
from adapters.metadata import PillowMetadataReader
from config import Settings
from domain.batch import validate_batch
from domain.detector import exact_duplicate_groups, form_duplicate_groups
from domain.disposition import plan_operations
from domain.model import (
    ContentFingerprint,
    DuplicateGroup,
    DuplicateGroupPreview,
    Error,
    GroupMember,
    MediaKind,
    Operation,
    OperationKind,
    ProgressEvent,
    RetentionStrategy,
    RunConfig,
    RunMode,
    RunPreview,
    RunState,
    RunSummary,
    Sensitivity,
    SkippedItem,
    UnsupportedFormat,
    _Item,
)
from domain.ports import Clock, FilesystemGateway, Geocoder, MetadataReader
from domain.selection import elect_keeper
from infra.db import SqliteStores
from infra.ids import new_id as _new_id


class _Cancelled(Exception):
    """Raised inside the pipeline when the user cancels a running scan (#12)."""


# Cap parallelism for the I/O + decode-bound scan phases. Pillow/PyAV release
# the GIL during decode, so threads give real speedup on multicore hosts.
def _worker_count() -> int:
    return max(1, min(8, (os.cpu_count() or 4) - 1))


# Progress is emitted at most every this often (smooth UI on large libraries)
# but at least every ``Settings.progress_emit_every`` items (so tiny runs tick).
_EMIT_INTERVAL_S = 0.25


@dataclass
class RunSnapshot:
    """In-memory view of a Run for polling + SSE (FR-39)."""

    run_id: str
    source_tree: str
    state: RunState = RunState.CREATED
    phase: RunState = RunState.CREATED
    current: int = 0
    total: int | None = None
    message: str | None = None
    preview: RunPreview | None = None
    error: Error | None = None
    # Retained for in-memory keeper-override replan (UI #8); None until planning
    # completes, and after a process restart (replan then returns 409).
    items: list[_Item] | None = None
    groups: list[DuplicateGroup] | None = None
    config: RunConfig | None = None
    events: list[ProgressEvent] = field(default_factory=list)
    skipped: list[SkippedItem] = field(default_factory=list)
    cancel_requested: bool = False  # set by JobManager.cancel (#12)
    lock: threading.RLock = field(default_factory=threading.RLock)

    def emit(self, phase: RunState, current: int, total: int | None, message: str | None) -> None:
        with self.lock:
            self.phase = phase
            self.current = current
            self.total = total
            self.message = message
            self.events.append(
                ProgressEvent(
                    run_id=self.run_id,
                    phase=phase,
                    current=current,
                    total=total,
                    message=message,
                )
            )

    def status_payload(self) -> dict[str, Any]:
        """Polling payload: ProgressEvent-style while in flight (FR-39)."""
        with self.lock:
            return {
                "run_id": self.run_id,
                "state": self.state.value,
                "phase": self.phase.value,
                "current": self.current,
                "total": self.total,
                "message": self.message,
            }


# Sensitivity preset → matcher thresholds (§11 defaults = BALANCED).
_SENSITIVITY_THRESHOLDS: dict[Sensitivity, dict[str, float]] = {
    Sensitivity.STRICT: {
        "photo_phash_threshold": 4,
        "photo_ahash_threshold": 1,
        "photo_histogram_correlation": 0.995,
    },
    Sensitivity.BALANCED: {},  # SPEC §11 calibrated defaults (no override)
    Sensitivity.LOOSE: {
        "photo_phash_threshold": 8,
        "photo_ahash_threshold": 3,
        "photo_histogram_correlation": 0.95,
    },
}


def _apply_sensitivity(config: RunConfig) -> RunConfig:
    """Overlay the preset's thresholds onto the config (BALANCED = untouched)."""
    overrides = _SENSITIVITY_THRESHOLDS.get(config.sensitivity)
    if not overrides:
        return config
    return config.model_copy(update=overrides)


class JobManager:
    """Drives Run pipelines as background threads (§9). Thread-safe."""

    def __init__(
        self,
        settings: Settings,
        stores: SqliteStores,
        gateway: FilesystemGateway,
        geocoder: Geocoder,
        clock: Clock,
    ) -> None:
        self.settings = settings
        self.stores = stores
        self.gateway = gateway
        self.geocoder = geocoder
        self.clock = clock
        self._runs: dict[str, RunSnapshot] = {}
        self._lock = threading.Lock()
        self._workers = _worker_count()

    def snapshot(self, run_id: str) -> RunSnapshot | None:
        with self._lock:
            return self._runs.get(run_id)

    def cancel(self, run_id: str) -> bool:
        """Request cancellation of a running scan (#12). The pipeline thread
        notices the flag at the next item boundary and finalizes as DISCARDED."""
        snap = self.snapshot(run_id)
        if snap is None:
            return False
        snap.cancel_requested = True
        return True

    def submit(self, run_id: str, config: RunConfig) -> RunSnapshot:
        snap = RunSnapshot(run_id=run_id, source_tree=config.source_trees[0])
        with self._lock:
            self._runs[run_id] = snap
        thread = threading.Thread(
            target=self._run_pipeline, args=(snap, config), daemon=True, name=f"run-{run_id}"
        )
        thread.start()
        return snap

    # ---- pipeline -------------------------------------------------------- #

    def _run_pipeline(self, snap: RunSnapshot, config: RunConfig) -> None:
        try:
            snap.state = RunState.SCANNING
            snap.emit(RunState.SCANNING, 0, None, "scanning source tree")
            items = self._scan(snap, config)

            if config.run_mode is RunMode.ORGANIZE:
                # Organize-only: skip duplicate detection entirely — every file
                # is retained and organized per folder mode + rename scheme.
                pass
            else:
                snap.state = RunState.DETECTING
                snap.emit(RunState.DETECTING, 0, len(items), "fingerprinting")
                items = self._fingerprint_all(snap, config, items)
                self._save_checkpoint(snap, config, items)  # crash-resume point (#9)

            snap.state = RunState.PLANNING
            snap.emit(RunState.PLANNING, 0, None, "planning disposition")
            groups, operations, summary, group_previews = self._plan(snap, config, items)

            self.stores.persist_preview(snap.run_id, group_previews, operations)
            preview = RunPreview(
                run_id=snap.run_id,
                state=RunState.PREVIEWED,
                source_tree=config.source_trees[0],
                source_trees=config.source_trees,
                inventory_count=len(items),
                skipped=list(snap.skipped),
                groups=group_previews,
                operations=operations,
                summary=summary,
            )
            self.stores.set_preview(snap.run_id, preview)
            with snap.lock:
                snap.preview = preview
                snap.state = RunState.PREVIEWED
            self.stores.delete_checkpoint(snap.run_id)  # completed — nothing to resume
            snap.emit(RunState.PREVIEWED, len(items), len(items), "preview ready")
        except _Cancelled:
            with snap.lock:
                snap.state = RunState.DISCARDED
            self.stores.set_run_state(snap.run_id, RunState.DISCARDED)
            snap.emit(RunState.DISCARDED, snap.current, snap.total, "cancelled")
        except Exception as exc:  # pragma: no cover — defensive
            err = Error(code="run_failed", message=str(exc))
            with snap.lock:
                snap.error = err
                snap.state = RunState.FAILED
            self.stores.set_run_state(snap.run_id, RunState.FAILED, error=err)
            snap.emit(RunState.FAILED, snap.current, snap.total, f"failed: {exc}")

    def _save_checkpoint(self, snap: RunSnapshot, config: RunConfig, items: list[_Item]) -> None:
        """Persist fingerprints + config after the (long) fingerprint phase so a
        crashed backend can resume planning without re-decoding every file (#9)."""
        try:
            self.stores.save_checkpoint(
                snap.run_id,
                {
                    "config": config.model_dump(mode="json"),
                    "skipped": [s.model_dump(mode="json") for s in snap.skipped],
                    "items": [
                        {
                            "path": it.path,
                            "media_kind": it.media_kind.value,
                            "size_bytes": it.size_bytes,
                            "capture_date": it.capture_date,
                            "mtime": it.mtime,
                            "latitude": it.latitude,
                            "longitude": it.longitude,
                            "signature": it.signature,
                            "fingerprint": it.fingerprint.model_dump(mode="json"),
                        }
                        for it in items
                    ],
                },
            )
        except Exception:
            pass  # checkpointing must never fail the run

    def resume(self, run_id: str) -> RunSnapshot | None:
        """Rehydrate a run from its fingerprint checkpoint and continue at the
        planning phase — no re-scan, no re-fingerprint (#9)."""
        checkpoint = self.stores.load_checkpoint(run_id)
        if checkpoint is None:
            return None
        config = RunConfig(**checkpoint["config"])
        items = [
            _Item(
                path=i["path"],
                media_kind=MediaKind(i["media_kind"]),
                size_bytes=i["size_bytes"],
                capture_date=i["capture_date"],
                mtime=i["mtime"],
                latitude=i["latitude"],
                longitude=i["longitude"],
                signature=i["signature"],
                fingerprint=ContentFingerprint(**i["fingerprint"]),
            )
            for i in checkpoint["items"]
        ]
        snap = RunSnapshot(run_id=run_id, source_tree=config.source_trees[0])
        snap.skipped = [SkippedItem(**s) for s in checkpoint["skipped"]]
        with self._lock:
            self._runs[run_id] = snap
        # A crashed process may never have created (or may have lost) the runs
        # row; preview persistence has an FK on it — create it if absent.
        if self.stores.get_run(run_id) is None:
            self.stores.create_run(run_id, config.source_trees[0], config, self.clock.now_utc_iso())
        thread = threading.Thread(
            target=self._resume_pipeline,
            args=(snap, config, items),
            daemon=True,
            name=f"resume-{run_id}",
        )
        thread.start()
        return snap

    def _resume_pipeline(self, snap: RunSnapshot, config: RunConfig, items: list[_Item]) -> None:
        """Continue a checkpointed run from planning onward."""
        try:
            snap.state = RunState.PLANNING
            snap.emit(RunState.PLANNING, 0, None, "resuming from checkpoint")
            groups, operations, summary, group_previews = self._plan(snap, config, items)
            self.stores.persist_preview(snap.run_id, group_previews, operations)
            preview = RunPreview(
                run_id=snap.run_id,
                state=RunState.PREVIEWED,
                source_tree=config.source_trees[0],
                source_trees=config.source_trees,
                inventory_count=len(items),
                skipped=list(snap.skipped),
                groups=group_previews,
                operations=operations,
                summary=summary,
            )
            self.stores.set_preview(snap.run_id, preview)
            self.stores.set_run_state(snap.run_id, RunState.PREVIEWED, summary=summary)
            with snap.lock:
                snap.preview = preview
                snap.state = RunState.PREVIEWED
            self.stores.delete_checkpoint(snap.run_id)  # consumed
            snap.emit(RunState.PREVIEWED, len(items), len(items), "preview ready (resumed)")
        except Exception as exc:  # pragma: no cover — defensive
            err = Error(code="run_failed", message=str(exc))
            with snap.lock:
                snap.error = err
                snap.state = RunState.FAILED
            self.stores.set_run_state(snap.run_id, RunState.FAILED, error=err)
            snap.emit(RunState.FAILED, snap.current, snap.total, f"failed: {exc}")

    def _scan(self, snap: RunSnapshot, config: RunConfig) -> list[_Item]:
        """Walk ``source_tree``, admit media by extension, read metadata (FR-1/2/3/6/7).

        Skipped items (unsupported/unreadable) are appended to ``snap.skipped``.
        Returns admitted items with placeholder signatures (filled in fingerprint phase).
        """
        photo_exts = {e.lower() for e in config.photo_formats}
        video_exts = {e.lower() for e in config.video_formats}
        raw_exts = {e.lower() for e in config.raw_formats} if config.include_raw else set()
        dupes_dir = config.dupes_found_dir.lower()
        reader = PillowMetadataReader(self.gateway)
        entries: list[tuple[str, MediaKind]] = []
        visited: set[str] = set()

        for dirpath, names in (
            pair for source in config.source_trees for pair in self.gateway.walk(source)
        ):
            try:
                real_dir = str(Path(dirpath).resolve())
            except (OSError, RuntimeError):
                continue
            if real_dir in visited:  # bound symlink loops (NFR-14)
                continue
            visited.add(real_dir)
            for name in names:
                if (
                    config.exclude_dupes_found
                    and dupes_dir
                    and dupes_dir in PurePath(dirpath).parts
                ):
                    continue  # FR-4 / A14
                ext = name.rsplit(".", 1)[-1].lower() if "." in name else ""
                full = str(Path(dirpath) / name)
                if ext in photo_exts or ext in raw_exts:
                    entries.append((full, MediaKind.PHOTO))
                elif ext in video_exts:
                    entries.append((full, MediaKind.VIDEO))

        snap.emit(RunState.SCANNING, len(entries), len(entries), "scan complete")
        return self._extract_metadata(snap, entries, reader)

    def _gather(
        self,
        snap: RunSnapshot,
        phase: RunState,
        total: int,
        items: list,
        work,
        msg: str,
    ) -> list:
        """Run ``work(item) -> result | None`` over ``items`` (parallel when
        ``self._workers > 1``), preserving input order. ``work`` must not raise
        (it handles its own errors → None). Honors cancel; emits adaptive progress
        over the completed count. Results include None entries for skipped items.
        """
        every = self.settings.progress_emit_every
        last_emit = 0.0

        def _emit(done: int) -> None:
            nonlocal last_emit
            now = time.monotonic()
            if now - last_emit >= _EMIT_INTERVAL_S or done % every == 0:
                snap.emit(phase, done, total, msg)
                last_emit = now

        if self._workers <= 1 or len(items) <= 1:
            out: list = []
            for i, it in enumerate(items):
                if snap.cancel_requested:
                    raise _Cancelled()
                out.append(work(it))
                _emit(i + 1)
            return out

        results: dict[int, Any] = {}
        with ThreadPoolExecutor(max_workers=self._workers) as ex:
            future_to_idx = {ex.submit(work, it): idx for idx, it in enumerate(items)}
            for fut in as_completed(future_to_idx):
                if snap.cancel_requested:
                    for f in future_to_idx:
                        f.cancel()
                    raise _Cancelled()
                idx = future_to_idx[fut]
                results[idx] = fut.result()  # work must not raise
                _emit(len(results))
        return [results[i] for i in range(len(items))]

    def _extract_metadata(
        self, snap: RunSnapshot, entries: list[tuple[str, MediaKind]], reader: MetadataReader
    ) -> list[_Item]:
        """Read metadata for each admitted entry in parallel (I/O-bound). Order is
        preserved; per-entry failures become SkippedItem entries (#3, #12)."""

        def _one(entry: tuple[str, MediaKind]) -> _Item | None:
            path, kind = entry
            try:
                meta = reader.read(path, kind)
            except UnsupportedFormat:
                snap.skipped.append(SkippedItem(path=path, reason="unsupported"))
                return None
            except Exception:
                snap.skipped.append(SkippedItem(path=path, reason="unreadable"))
                return None
            return _Item(
                path=path,
                media_kind=kind,
                size_bytes=meta.size_bytes,
                capture_date=meta.capture_date,
                mtime=meta.mtime,
                latitude=meta.geo.latitude,
                longitude=meta.geo.longitude,
                signature="",
                fingerprint=ContentFingerprint(signature="", media_kind=kind),
            )

        results = self._gather(
            snap, RunState.SCANNING, len(entries), entries, _one, "reading metadata"
        )
        items = [r for r in results if r is not None]
        snap.emit(RunState.SCANNING, len(items), len(entries), "metadata complete")
        return items

    def _fingerprint_all(
        self, snap: RunSnapshot, config: RunConfig, items: list[_Item]
    ) -> list[_Item]:
        """Fingerprint each item in parallel (decode-bound; Pillow/PyAV release the
        GIL). A fresh fingerprinter is created per call to avoid shared mutable
        state across threads (#3)."""

        sample_count = config.video_keyframe_sample_count

        def _one(it: _Item) -> _Item | None:
            try:
                if it.media_kind is MediaKind.PHOTO:
                    fp = PillowFingerprinter().fingerprint(it.path, it.media_kind)
                else:
                    fp = PyAVFingerprinter(sample_count=sample_count).fingerprint(
                        it.path, it.media_kind
                    )
            except UnsupportedFormat:
                snap.skipped.append(SkippedItem(path=it.path, reason="unsupported"))
                return None
            except Exception:
                snap.skipped.append(SkippedItem(path=it.path, reason="unreadable"))
                return None
            it.signature = fp.signature
            it.fingerprint = fp
            return it

        results = self._gather(snap, RunState.DETECTING, len(items), items, _one, "fingerprinting")
        out = [r for r in results if r is not None]
        snap.emit(RunState.DETECTING, len(items), len(items), "detection complete")
        return out

    def _plan(
        self, snap: RunSnapshot, config: RunConfig, items: list[_Item]
    ) -> tuple[list[DuplicateGroup], list[Operation], RunSummary, list[DuplicateGroupPreview]]:
        root = Path(config.destination_root or config.source_trees[0]).resolve()
        if config.run_mode is RunMode.ORGANIZE:
            groups = []  # no detection — every file is retained and organized
        else:
            config = _apply_sensitivity(config)
            # Stage 0 — exact-dupe prefilter: byte-identical files group without
            # any perceptual pass (and are excluded from the fingerprint stage).
            exact_groups, exact_paths = exact_duplicate_groups(items, self.gateway, _new_id)
            remaining = [it for it in items if it.path not in exact_paths]
            snap.emit(RunState.DETECTING, len(exact_paths), len(items), "exact duplicates")
            perceptual = form_duplicate_groups(remaining, config, _new_id)
            groups = sorted(exact_groups + perceptual, key=lambda g: g.members[0].path)
        operations = plan_operations(items, groups, config, root, self.gateway, self.geocoder)
        validate_batch(operations, root, self.settings.allowed_roots, self.gateway)

        # Elect keepers once (used for summary + previews; plan_operations elects
        # independently but deterministically, so results agree).
        group_previews = [self._group_preview(g, config.retention_strategy) for g in groups]
        summary = self._build_summary(items, groups, operations, config)
        self.stores.set_run_state(snap.run_id, RunState.PREVIEWED, summary=summary)
        # Retain the plan inputs for in-memory keeper-override replan (UI #8).
        snap.items = items
        snap.groups = groups
        snap.config = config
        return groups, operations, summary, group_previews

    def _group_preview(
        self,
        g: DuplicateGroup,
        strategy: RetentionStrategy,
        forced_keeper_path: str | None = None,
    ) -> DuplicateGroupPreview:
        """Build a DuplicateGroupPreview, electing the keeper (optionally forced).

        ``forced_keeper_path`` is the user's manual override (UI #8); when given
        it must be a member path of ``g``.
        """
        keeper = elect_keeper(g, strategy, forced_keeper_path=forced_keeper_path)
        return DuplicateGroupPreview(
            group_id=g.group_id,
            fingerprint=g.signature,
            member_paths=[m.path for m in g.members],
            keeper_path=keeper.path,
            dupes=[m.path for m in g.members if m.path != keeper.path],
            members=[
                GroupMember(
                    path=m.path,
                    media_kind=m.media_kind,
                    size_bytes=m.size_bytes,
                    capture_date=m.capture_date,
                )
                for m in g.members
            ],
        )

    def _build_summary(
        self,
        items: list[_Item],
        groups: list[DuplicateGroup],
        operations: list[Operation],
        config: RunConfig,
    ) -> RunSummary:
        dupe_count = sum(len(g.members) - 1 for g in groups)
        sidecar_exts = {e.lower() for e in config.sidecar_formats}
        sidecar_count = sum(
            1
            for op in operations
            if op.kind is OperationKind.MOVE
            and Path(op.source).suffix.lower().lstrip(".") in sidecar_exts
        )
        return RunSummary(
            duplicate_groups=len(groups),
            dupes_to_quarantine=dupe_count,
            keepers=len(groups),
            unique_files=len(items) - dupe_count,
            moves_planned=sum(1 for op in operations if op.kind is OperationKind.MOVE),
            sidecars_planned=sidecar_count,
        )

    def replan(self, run_id: str, overrides: dict[str, str]) -> RunPreview:
        """Recompute the persisted preview with per-group forced keepers (UI #8).

        Reuses the retained scan items/groups/config on the snapshot; the caller
        (API) must verify the run is PREVIEWED and the snapshot is live. Operations
        are recomputed via the same deterministic pipeline + re-validated, then the
        preview (blob + column store) is replaced. Confirm then executes this plan.
        """
        snap = self.snapshot(run_id)
        with snap.lock:
            config = snap.config
            assert config is not None and snap.items is not None and snap.groups is not None
            root = Path(config.destination_root or config.source_trees[0]).resolve()
            operations = plan_operations(
                snap.items,
                snap.groups,
                config,
                root,
                self.gateway,
                self.geocoder,
                forced_keepers=overrides,
            )
            validate_batch(operations, root, self.settings.allowed_roots, self.gateway)
            group_previews = [
                self._group_preview(
                    g, config.retention_strategy, forced_keeper_path=overrides.get(g.group_id)
                )
                for g in snap.groups
            ]
            summary = self._build_summary(snap.items, snap.groups, operations, config)
            self.stores.persist_preview(run_id, group_previews, operations)
            self.stores.set_run_state(run_id, RunState.PREVIEWED, summary=summary)
            preview = RunPreview(
                run_id=run_id,
                state=RunState.PREVIEWED,
                source_tree=config.source_trees[0],
                source_trees=config.source_trees,
                inventory_count=len(snap.items),
                skipped=list(snap.skipped),
                groups=group_previews,
                operations=operations,
                summary=summary,
            )
            self.stores.set_preview(run_id, preview)
            snap.preview = preview
            return preview
