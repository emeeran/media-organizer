import { useEffect, useState } from "react";
import { listHistory } from "../api";
import type { BatchRecord } from "../types";

/** Collapsible operation-history view (GET /history). Loads on first open. */
export default function HistoryView() {
  const [open, setOpen] = useState(false);
  const [batches, setBatches] = useState<BatchRecord[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (open && batches === null) {
      listHistory()
        .then((r) => setBatches(r.batches))
        .catch((e: Error) => setError(e.message));
    }
  }, [open, batches]);

  return (
    <section className="history">
      <button onClick={() => setOpen((o) => !o)}>{open ? "Hide" : "Show"} history</button>
      {open &&
        (error ? (
          <p className="error">⚠ {error}</p>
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
              </li>
            ))}
          </ul>
        ))}
    </section>
  );
}
