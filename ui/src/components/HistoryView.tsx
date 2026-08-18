import { useEffect, useState } from "react";
import { listHistory, undoBatch } from "../api";
import type { ApiError, BatchRecord } from "../types";
import Icon from "./common/Icon";

/** Collapsible operation-history view with per-batch undo (FR-33..37). */
export default function HistoryView() {
  const [open, setOpen] = useState(false);
  const [batches, setBatches] = useState<BatchRecord[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [undoingId, setUndoingId] = useState<string | null>(null);

  const reload = () =>
    listHistory()
      .then((r) => setBatches(r.batches))
      .catch((e: Error) => setError(e.message));

  useEffect(() => {
    if (open && batches === null) void reload();
  }, [open, batches]);

  const undo = async (batchId: string) => {
    setUndoingId(batchId);
    setError(null);
    try {
      await undoBatch(batchId);
      await reload();
    } catch (e) {
      setError((e as ApiError).message);
    } finally {
      setUndoingId(null);
    }
  };

  return (
    <section className="history">
      <button onClick={() => setOpen((o) => !o)}>{open ? "Hide" : "Show"} history</button>
      {open &&
        (error ? (
          <p className="error"><Icon name="warning" size={12} /> {error}</p>
        ) : batches === null ? (
          <p className="muted">Loading…</p>
        ) : batches.length === 0 ? (
          <p className="muted">No batches yet.</p>
        ) : (
          <ul>
            {batches.map((b) => (
              <li key={b.batch_id}>
                <span className={"state " + b.state}>{b.state}</span> batch {b.seq} ·{" "}
                {b.operations.length} op(s) · run {b.run_id.slice(0, 8)}
                {b.state === "executed" && (
                  <button
                    className="ghost btn-sm"
                    disabled={undoingId === b.batch_id}
                    onClick={() => void undo(b.batch_id)}
                    title="Undo this batch (reversible)"
                  >
                    {undoingId === b.batch_id ? "Undoing…" : "Undo"}
                  </button>
                )}
              </li>
            ))}
          </ul>
        ))}
    </section>
  );
}
