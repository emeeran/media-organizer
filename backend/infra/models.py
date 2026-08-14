"""SQLAlchemy 2.x ORM models mirroring the SQLite schema (SPEC §7.1 + impl extras).

JSON-shaped columns (``*_json``, ``member_paths``, ``dupe_paths``) are kept as
``TEXT`` and (de)serialized by ``infra.db`` — never as SQLAlchemy ``JSON`` — so
the ``operations_json`` round-trip that ``undo_batch`` depends on is byte-stable.
"""

from __future__ import annotations

from sqlalchemy import ForeignKey, Index, UniqueConstraint
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column


class Base(DeclarativeBase):
    """Declarative base for all media-organizer ORM tables."""


class RunRow(Base):
    __tablename__ = "runs"
    __table_args__ = (Index("ix_runs_created", "created_at"),)

    run_id: Mapped[str] = mapped_column(primary_key=True)
    source_tree: Mapped[str] = mapped_column(nullable=False)
    config_json: Mapped[str] = mapped_column(nullable=False)
    state: Mapped[str] = mapped_column(nullable=False)
    created_at: Mapped[str] = mapped_column(nullable=False)
    executed_at: Mapped[str | None]
    summary_json: Mapped[str | None]
    preview_json: Mapped[str | None]
    error_json: Mapped[str | None]


class MediaItemRow(Base):
    __tablename__ = "media_items"
    __table_args__ = (UniqueConstraint("run_id", "path", name="uq_run_path"),)

    item_id: Mapped[str] = mapped_column(primary_key=True)
    run_id: Mapped[str] = mapped_column(
        ForeignKey("runs.run_id", ondelete="CASCADE"), nullable=False
    )
    path: Mapped[str] = mapped_column(nullable=False)
    media_kind: Mapped[str] = mapped_column(nullable=False)
    size_bytes: Mapped[int] = mapped_column(nullable=False)
    mtime: Mapped[str | None]
    capture_date: Mapped[str | None]
    latitude: Mapped[float | None]
    longitude: Mapped[float | None]
    signature: Mapped[str | None]
    readable: Mapped[int] = mapped_column(default=1, nullable=False)
    skip_reason: Mapped[str | None]


class DuplicateGroupRow(Base):
    __tablename__ = "duplicate_groups"

    group_id: Mapped[str] = mapped_column(primary_key=True)
    run_id: Mapped[str] = mapped_column(
        ForeignKey("runs.run_id", ondelete="CASCADE"), nullable=False
    )
    signature: Mapped[str] = mapped_column(nullable=False)
    keeper_path: Mapped[str] = mapped_column(nullable=False)
    member_paths: Mapped[str] = mapped_column(nullable=False)  # JSON text
    dupe_paths: Mapped[str] = mapped_column(nullable=False)  # JSON text
    members_json: Mapped[str | None]  # per-file metadata for the UI (UI #7)


class OperationRow(Base):
    __tablename__ = "operations"
    __table_args__ = (Index("ix_ops_run", "run_id"), Index("ix_ops_batch", "batch_id"))

    operation_id: Mapped[str] = mapped_column(primary_key=True)
    run_id: Mapped[str] = mapped_column(
        ForeignKey("runs.run_id", ondelete="CASCADE"), nullable=False
    )
    batch_id: Mapped[str | None] = mapped_column(ForeignKey("batches.batch_id"))
    seq: Mapped[int] = mapped_column(nullable=False)
    group_id: Mapped[str | None]
    kind: Mapped[str] = mapped_column(nullable=False)
    source: Mapped[str] = mapped_column(nullable=False)
    destination: Mapped[str | None]
    media_kind: Mapped[str] = mapped_column(nullable=False)
    dupe_label: Mapped[str | None]
    is_keeper: Mapped[int] = mapped_column(nullable=False)
    inverse_kind: Mapped[str] = mapped_column(nullable=False)
    inverse_source: Mapped[str | None]
    inverse_destination: Mapped[str | None]
    dest_size_at_exec: Mapped[int | None]
    dest_fingerprint_at_exec: Mapped[str | None]


class BatchRow(Base):
    __tablename__ = "batches"
    __table_args__ = (Index("ix_batches_state", "state"),)

    batch_id: Mapped[str] = mapped_column(primary_key=True)
    run_id: Mapped[str] = mapped_column(
        ForeignKey("runs.run_id", ondelete="RESTRICT"), nullable=False
    )
    seq: Mapped[int] = mapped_column(unique=True, nullable=False)
    created_at: Mapped[str] = mapped_column(nullable=False)
    executed_at: Mapped[str | None]
    state: Mapped[str] = mapped_column(default="executed", nullable=False)
    undone_at: Mapped[str | None]
    operations_json: Mapped[str] = mapped_column(nullable=False)


class PresetRow(Base):
    """Saved RunConfig profiles (#5) — name is user-chosen, config is JSON."""

    __tablename__ = "presets"

    name: Mapped[str] = mapped_column(primary_key=True)
    config_json: Mapped[str] = mapped_column(nullable=False)
    created_at: Mapped[str] = mapped_column(nullable=False)


class AppStateRow(Base):
    """Runtime app state (scheduler settings, #12) — single-row key/value."""

    __tablename__ = "app_state"

    key: Mapped[str] = mapped_column(primary_key=True)
    value_json: Mapped[str] = mapped_column(nullable=False)


class UndoEventRow(Base):
    __tablename__ = "undo_events"
    __table_args__ = (Index("ix_undo_batch", "batch_id"),)

    event_id: Mapped[int] = mapped_column(primary_key=True, autoincrement=True)
    batch_id: Mapped[str] = mapped_column(
        ForeignKey("batches.batch_id", ondelete="RESTRICT"), nullable=False
    )
    undone_at: Mapped[str] = mapped_column(nullable=False)
