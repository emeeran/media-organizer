"""Combined Run + History persistence over one SQLite file via SQLAlchemy 2.x.

The public ``SqliteStores`` API (17 methods) is signature-identical to the prior
stdlib-sqlite3 implementation; SQL statements are preserved verbatim and executed
through ``text()`` over a single thread-safe engine (``check_same_thread=False``
because the run pipeline runs on a background thread). JSON-shaped columns stay
TEXT and are (de)serialized here. Append-only (FR-37) and LIFO (FR-33/34) hold.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from sqlalchemy import create_engine, event, text
from sqlalchemy.engine.row import RowMapping

from domain.model import (
    BatchRecord,
    BatchState,
    DuplicateGroupPreview,
    GroupMember,
    Operation,
    OperationKind,
    RunConfig,
    RunPreview,
    RunState,
)
from infra.models import Base

_PRAGMAS = ("PRAGMA foreign_keys = ON", "PRAGMA journal_mode = WAL")

_APPEND_ONLY_TRIGGER = """
CREATE TRIGGER IF NOT EXISTS tr_no_update_operations
BEFORE UPDATE ON operations
BEGIN
    SELECT RAISE(ABORT, 'operations are append-only (FR-37)');
END
"""


def _set_pragmas(dbapi_conn: Any, _record: Any) -> None:
    cur = dbapi_conn.cursor()
    for pragma in _PRAGMAS:
        cur.execute(pragma)
    cur.close()


def _row_to_operation(row: RowMapping) -> Operation:
    return Operation(
        seq=row["seq"],
        kind=OperationKind(row["kind"]),
        source=row["source"],
        destination=row["destination"],
        media_kind=row["media_kind"],
        group_id=row["group_id"],
        dupe_label=row["dupe_label"],
        is_keeper=bool(row["is_keeper"]),
        inverse_kind=OperationKind(row["inverse_kind"]),
        inverse_source=row["inverse_source"],
        inverse_destination=row["inverse_destination"],
        dest_size_at_exec=row["dest_size_at_exec"],
        dest_fingerprint_at_exec=row["dest_fingerprint_at_exec"],
    )


def _op_to_row(op: Operation, run_id: str, op_id: str, batch_id: str | None) -> dict:
    return {
        "operation_id": op_id,
        "run_id": run_id,
        "batch_id": batch_id,
        "seq": op.seq,
        "group_id": op.group_id,
        "kind": op.kind.value,
        "source": op.source,
        "destination": op.destination,
        "media_kind": op.media_kind.value,
        "dupe_label": op.dupe_label,
        "is_keeper": int(op.is_keeper),
        "inverse_kind": op.inverse_kind.value,
        "inverse_source": op.inverse_source,
        "inverse_destination": op.inverse_destination,
        "dest_size_at_exec": op.dest_size_at_exec,
        "dest_fingerprint_at_exec": op.dest_fingerprint_at_exec,
    }


class SqliteStores:
    """Run-plan + History persistence (§7, §8.6). One engine per instance."""

    def __init__(self, db_path: Path) -> None:
        self._db_path = Path(db_path)
        self._db_path.parent.mkdir(parents=True, exist_ok=True)
        self._engine = create_engine(
            f"sqlite:///{self._db_path}",
            connect_args={"check_same_thread": False, "timeout": 30},
            future=True,
        )
        event.listen(self._engine, "connect", _set_pragmas)
        Base.metadata.create_all(self._engine)
        with self._engine.begin() as c:
            c.execute(text(_APPEND_ONLY_TRIGGER))
            # Forward-migration: add the members_json column (UI #7) to any
            # pre-existing duplicate_groups table (create_all only adds tables).
            self._ensure_column(c, "duplicate_groups", "members_json", "TEXT")
            # Hot-query indexes (idempotent; fresh DBs also get them via create_all).
            self._ensure_index(
                c,
                "ix_batches_state",
                "CREATE INDEX IF NOT EXISTS ix_batches_state ON batches(state)",
            )
            self._ensure_index(
                c,
                "ix_runs_created",
                "CREATE INDEX IF NOT EXISTS ix_runs_created ON runs(created_at)",
            )

    @staticmethod
    def _ensure_column(c: Any, table: str, column: str, decl: str) -> None:
        """ADD COLUMN if absent (PRAGMA-checked) — cheap forward-migration."""
        existing = {row[1] for row in c.execute(text(f"PRAGMA table_info({table})"))}
        if column not in existing:
            c.execute(text(f"ALTER TABLE {table} ADD COLUMN {column} {decl}"))

    @staticmethod
    def _ensure_index(c: Any, name: str, ddl: str) -> None:
        """CREATE INDEX IF NOT EXISTS — idempotent forward-migration for hot queries."""
        c.execute(text(ddl))

    # ---- Run plan persistence (§9) -------------------------------------- #

    def create_run(self, run_id: str, source_tree: str, config: RunConfig, created_at: str) -> None:
        with self._engine.begin() as c:
            c.execute(
                text(
                    "INSERT INTO runs(run_id, source_tree, config_json, state, created_at)"
                    " VALUES (:run_id, :source_tree, :config_json, :state, :created_at)"
                ),
                {
                    "run_id": run_id,
                    "source_tree": source_tree,
                    "config_json": config.model_dump_json(),
                    "state": RunState.CREATED.value,
                    "created_at": created_at,
                },
            )

    def set_run_state(
        self,
        run_id: str,
        state: RunState,
        *,
        summary: Any | None = None,
        error: Any | None = None,
        executed_at: str | None = None,
    ) -> None:
        with self._engine.begin() as c:
            c.execute(
                text(
                    "UPDATE runs SET state=:state, summary_json=:summary_json, "
                    "error_json=:error_json, executed_at=:executed_at WHERE run_id=:run_id"
                ),
                {
                    "state": state.value,
                    "summary_json": summary.model_dump_json() if summary else None,
                    "error_json": error.model_dump_json() if error else None,
                    "executed_at": executed_at,
                    "run_id": run_id,
                },
            )

    def get_run_state(self, run_id: str) -> str | None:
        with self._engine.connect() as c:
            row = (
                c.execute(text("SELECT state FROM runs WHERE run_id=:run_id"), {"run_id": run_id})
                .mappings()
                .fetchone()
            )
            return row["state"] if row else None

    def get_run(self, run_id: str) -> dict | None:
        with self._engine.connect() as c:
            row = (
                c.execute(text("SELECT * FROM runs WHERE run_id=:run_id"), {"run_id": run_id})
                .mappings()
                .fetchone()
            )
            return dict(row) if row else None

    def persist_preview(
        self, run_id: str, groups: list[DuplicateGroupPreview], operations: list[Operation]
    ) -> None:
        with self._engine.begin() as c:
            # Idempotent: clear this run's prior preview rows so a keeper-override
            # replan (UI #8) replaces rather than duplicates. Only un-executed
            # operations (batch_id IS NULL) are present for a previewed run.
            c.execute(text("DELETE FROM duplicate_groups WHERE run_id=:run_id"), {"run_id": run_id})
            c.execute(
                text("DELETE FROM operations WHERE run_id=:run_id AND batch_id IS NULL"),
                {"run_id": run_id},
            )
            for g in groups:
                c.execute(
                    text(
                        "INSERT INTO duplicate_groups(group_id, run_id, signature, keeper_path, "
                        "member_paths, dupe_paths, members_json) VALUES (:group_id, :run_id, "
                        ":signature, :keeper_path, :member_paths, :dupe_paths, :members_json)"
                    ),
                    {
                        "group_id": g.group_id,
                        "run_id": run_id,
                        "signature": g.fingerprint,
                        "keeper_path": g.keeper_path,
                        "member_paths": json.dumps(g.member_paths),
                        "dupe_paths": json.dumps(g.dupes),
                        "members_json": json.dumps([m.model_dump(mode="json") for m in g.members]),
                    },
                )
            for i, op in enumerate(operations):
                c.execute(
                    text(
                        "INSERT INTO operations(operation_id, run_id, batch_id, seq, "
                        "group_id, kind, source, destination, media_kind, dupe_label, "
                        "is_keeper, inverse_kind, inverse_source, inverse_destination, "
                        "dest_size_at_exec, dest_fingerprint_at_exec) VALUES ("
                        ":operation_id, :run_id, :batch_id, :seq, :group_id, :kind, :source, "
                        ":destination, :media_kind, :dupe_label, :is_keeper, :inverse_kind, "
                        ":inverse_source, :inverse_destination, :dest_size_at_exec, "
                        ":dest_fingerprint_at_exec)"
                    ),
                    _op_to_row(op, run_id, f"{run_id}-op-{i:05d}", None),
                )

    def set_preview(self, run_id: str, preview: RunPreview) -> None:
        """Persist the full preview blob (restart-safe retrieval, FR-30/36)."""
        with self._engine.begin() as c:
            c.execute(
                text("UPDATE runs SET preview_json=:preview_json WHERE run_id=:run_id"),
                {"preview_json": preview.model_dump_json(), "run_id": run_id},
            )

    def get_preview(self, run_id: str) -> RunPreview | None:
        with self._engine.connect() as c:
            row = (
                c.execute(
                    text("SELECT preview_json FROM runs WHERE run_id=:run_id"), {"run_id": run_id}
                )
                .mappings()
                .fetchone()
            )
            if row is None or row["preview_json"] is None:
                return None
            return RunPreview(**json.loads(row["preview_json"]))

    def load_operations(self, run_id: str) -> list[Operation]:
        with self._engine.connect() as c:
            rows = (
                c.execute(
                    text("SELECT * FROM operations WHERE run_id=:run_id ORDER BY seq"),
                    {"run_id": run_id},
                )
                .mappings()
                .fetchall()
            )
            return [_row_to_operation(r) for r in rows]

    def load_groups(self, run_id: str) -> list[DuplicateGroupPreview]:
        with self._engine.connect() as c:
            rows = (
                c.execute(
                    text("SELECT * FROM duplicate_groups WHERE run_id=:run_id"),
                    {"run_id": run_id},
                )
                .mappings()
                .fetchall()
            )
            groups: list[DuplicateGroupPreview] = []
            for r in rows:
                members_raw = json.loads(r["members_json"]) if r["members_json"] else []
                groups.append(
                    DuplicateGroupPreview(
                        group_id=r["group_id"],
                        fingerprint=r["signature"],
                        member_paths=json.loads(r["member_paths"]),
                        keeper_path=r["keeper_path"],
                        dupes=json.loads(r["dupe_paths"]),
                        members=[GroupMember(**m) for m in members_raw],
                    )
                )
            return groups

    def delete_run(self, run_id: str) -> None:
        with self._engine.begin() as c:
            c.execute(text("DELETE FROM runs WHERE run_id=:run_id"), {"run_id": run_id})

    # ---- History (§8.6, FR-32/33/34/35/36/37) --------------------------- #

    def append_batch(self, batch: BatchRecord, operations: list[Operation]) -> str:
        """Append one executed batch atomically (FR-29/32). Returns batch_id."""
        with self._engine.begin() as c:
            c.execute(
                text(
                    "INSERT INTO batches(batch_id, run_id, seq, created_at, executed_at, state, "
                    "undone_at, operations_json) VALUES (:batch_id, :run_id, :seq, :created_at, "
                    ":executed_at, :state, :undone_at, :operations_json)"
                ),
                {
                    "batch_id": batch.batch_id,
                    "run_id": batch.run_id,
                    "seq": batch.seq,
                    "created_at": batch.created_at,
                    "executed_at": batch.executed_at,
                    "state": batch.state.value,
                    "undone_at": batch.undone_at,
                    "operations_json": json.dumps(
                        [op.model_dump(mode="json") for op in operations]
                    ),
                },
            )
        return batch.batch_id

    def next_batch_seq(self) -> int:
        """Next globally-monotonic LIFO sequence number (FR-33/34)."""
        with self._engine.connect() as c:
            row = (
                c.execute(text("SELECT COALESCE(MAX(seq), 0) AS m FROM batches"))
                .mappings()
                .fetchone()
            )
            return int(row["m"]) + 1

    def latest_executed_batch_id(self) -> str | None:
        with self._engine.connect() as c:
            row = (
                c.execute(
                    text(
                        "SELECT b.batch_id FROM batches b WHERE b.state='executed' "
                        "AND NOT EXISTS (SELECT 1 FROM undo_events u WHERE u.batch_id=b.batch_id) "
                        "ORDER BY b.seq DESC LIMIT 1"
                    )
                )
                .mappings()
                .fetchone()
            )
            return row["batch_id"] if row else None

    def mark_undone(self, batch_id: str, at: str) -> None:
        with self._engine.begin() as c:
            c.execute(
                text("INSERT INTO undo_events(batch_id, undone_at) VALUES (:batch_id, :at)"),
                {"batch_id": batch_id, "at": at},
            )
            c.execute(
                text("UPDATE batches SET state='undone', undone_at=:at WHERE batch_id=:batch_id"),
                {"at": at, "batch_id": batch_id},
            )

    def get_batch(self, batch_id: str) -> BatchRecord | None:
        with self._engine.connect() as c:
            row = (
                c.execute(
                    text("SELECT * FROM batches WHERE batch_id=:batch_id"), {"batch_id": batch_id}
                )
                .mappings()
                .fetchone()
            )
            if row is None:
                return None
            return self._row_to_batch(row)

    def list_batches(
        self, *, limit: int, offset: int, only_state: BatchState | None = None
    ) -> list[BatchRecord]:
        with self._engine.connect() as c:
            if only_state is not None:
                rows = (
                    c.execute(
                        text(
                            "SELECT * FROM batches WHERE state=:state ORDER BY seq DESC "
                            "LIMIT :limit OFFSET :offset"
                        ),
                        {"state": only_state.value, "limit": limit, "offset": offset},
                    )
                    .mappings()
                    .fetchall()
                )
            else:
                rows = (
                    c.execute(
                        text("SELECT * FROM batches ORDER BY seq DESC LIMIT :limit OFFSET :offset"),
                        {"limit": limit, "offset": offset},
                    )
                    .mappings()
                    .fetchall()
                )
            return [self._row_to_batch(r) for r in rows]

    def total(self, only_state: BatchState | None = None) -> int:
        with self._engine.connect() as c:
            if only_state is not None:
                row = (
                    c.execute(
                        text("SELECT COUNT(*) AS c FROM batches WHERE state=:state"),
                        {"state": only_state.value},
                    )
                    .mappings()
                    .fetchone()
                )
            else:
                row = c.execute(text("SELECT COUNT(*) AS c FROM batches")).mappings().fetchone()
            return int(row["c"])

    # ---- Maintenance (#6) -------------------------------------------------- #

    def vacuum(self) -> int:
        """VACUUM (must run outside a transaction). Returns db size in bytes."""
        with self._engine.connect() as c:
            c.execution_options(isolation_level="AUTOCOMMIT")
            c.execute(text("VACUUM"))
        return self._db_path.stat().st_size

    def prune_history(self, keep: int) -> int:
        """Delete all but the newest ``keep`` batches (and their undo events).
        Returns the number pruned."""
        with self._engine.begin() as c:
            row = c.execute(text("SELECT COUNT(*) AS c FROM batches")).mappings().fetchone()
            total_batches = int(row["c"])
            doomed = total_batches - keep
            if doomed <= 0:
                return 0
            c.execute(
                text(
                    "DELETE FROM undo_events WHERE batch_id IN "
                    "(SELECT batch_id FROM batches ORDER BY seq ASC LIMIT :n)"
                ),
                {"n": doomed},
            )
            c.execute(
                text(
                    "DELETE FROM batches WHERE batch_id IN "
                    "(SELECT batch_id FROM batches ORDER BY seq ASC LIMIT :n)"
                ),
                {"n": doomed},
            )
            return doomed

    # ---- Presets (#5) + app state (#12) ------------------------------------ #

    def list_presets(self) -> list[dict]:
        with self._engine.connect() as c:
            rows = (
                c.execute(text("SELECT name, config_json, created_at FROM presets ORDER BY name"))
                .mappings()
                .fetchall()
            )
            return [{"name": r["name"], "config": json.loads(r["config_json"])} for r in rows]

    def upsert_preset(self, name: str, config_json: str, created_at: str) -> None:
        with self._engine.begin() as c:
            c.execute(
                text(
                    "INSERT INTO presets(name, config_json, created_at) VALUES (:n, :cfg, :at) "
                    "ON CONFLICT(name) DO UPDATE SET config_json=:cfg"
                ),
                {"n": name, "cfg": config_json, "at": created_at},
            )

    def delete_preset(self, name: str) -> bool:
        with self._engine.begin() as c:
            res = c.execute(text("DELETE FROM presets WHERE name=:n"), {"n": name})
            return res.rowcount > 0

    def get_app_state(self, key: str) -> Any | None:
        with self._engine.connect() as c:
            row = (
                c.execute(text("SELECT value_json FROM app_state WHERE key=:k"), {"k": key})
                .mappings()
                .fetchone()
            )
            return json.loads(row["value_json"]) if row else None

    # ---- Run checkpoints (#9 resume) --------------------------------------- #

    def save_checkpoint(self, run_id: str, payload: dict) -> None:
        """Persist a fingerprint-phase checkpoint (items with computed
        signatures + config) so a crashed scan can resume without re-decode."""
        with self._engine.begin() as c:
            c.execute(
                text(
                    "INSERT INTO app_state(key, value_json) VALUES (:k, :v) "
                    "ON CONFLICT(key) DO UPDATE SET value_json=:v"
                ),
                {"k": f"checkpoint:{run_id}", "v": json.dumps(payload)},
            )

    def load_checkpoint(self, run_id: str) -> dict | None:
        val = self.get_app_state(f"checkpoint:{run_id}")
        return val if isinstance(val, dict) else None

    def list_checkpoints(self) -> list[dict]:
        with self._engine.connect() as c:
            rows = (
                c.execute(
                    text("SELECT key, value_json FROM app_state WHERE key LIKE 'checkpoint:%'")
                )
                .mappings()
                .fetchall()
            )
            out = []
            for r in rows:
                try:
                    payload = json.loads(r["value_json"])
                except ValueError:
                    continue
                out.append({"run_id": r["key"].split(":", 1)[1], **payload})
            return out

    def delete_checkpoint(self, run_id: str) -> None:
        with self._engine.begin() as c:
            c.execute(text("DELETE FROM app_state WHERE key=:k"), {"k": f"checkpoint:{run_id}"})

    def set_app_state(self, key: str, value: Any) -> None:
        with self._engine.begin() as c:
            c.execute(
                text(
                    "INSERT INTO app_state(key, value_json) VALUES (:k, :v) "
                    "ON CONFLICT(key) DO UPDATE SET value_json=:v"
                ),
                {"k": key, "v": json.dumps(value)},
            )

    def _row_to_batch(self, row: RowMapping) -> BatchRecord:
        ops = [Operation(**o) for o in json.loads(row["operations_json"])]
        return BatchRecord(
            batch_id=row["batch_id"],
            run_id=row["run_id"],
            seq=row["seq"],
            state=BatchState(row["state"]),
            created_at=row["created_at"],
            executed_at=row["executed_at"],
            undone_at=row["undone_at"],
            operations=ops,
        )
