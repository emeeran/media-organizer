import { useEffect, useRef, useState } from "react";
import { confirmRun, createRun, getRun, undoLast } from "./api";
import type {
  ApiError,
  BatchRecord,
  ProgressPayload,
  RunConfig,
  RunPreview,
} from "./types";
import GroupGallery from "./components/GroupGallery";
import HistoryView from "./components/HistoryView";
import RunForm from "./components/RunForm";

type Phase = "idle" | "running" | "previewed" | "executing" | "executed" | "failed";

function isPreview(p: RunPreview | ProgressPayload): p is RunPreview {
  return Array.isArray((p as RunPreview).groups);
}

export default function App() {
  const [phase, setPhase] = useState<Phase>("idle");
  const [runId, setRunId] = useState<string | null>(null);
  const [progress, setProgress] = useState<ProgressPayload | null>(null);
  const [preview, setPreview] = useState<RunPreview | null>(null);
  const [lastBatch, setLastBatch] = useState<BatchRecord | null>(null);
  const [error, setError] = useState<string | null>(null);
  const timer = useRef<number | null>(null);

  const stopPoll = () => {
    if (timer.current) {
      window.clearInterval(timer.current);
      timer.current = null;
    }
  };
  useEffect(() => stopPoll, []);

  const startPolling = (id: string) => {
    stopPoll();
    timer.current = window.setInterval(async () => {
      try {
        const p = await getRun(id);
        if (isPreview(p)) {
          stopPoll();
          if (p.state === "previewed") {
            setPreview(p);
            setPhase("previewed");
          } else if (p.state === "failed") {
            setError(p.error?.message ?? "run failed");
            setPhase("failed");
          }
        } else {
          setProgress(p);
        }
      } catch (e) {
        stopPoll();
        setError((e as ApiError).message);
        setPhase("failed");
      }
    }, 400);
  };

  const handleRun = async (cfg: RunConfig) => {
    setError(null);
    setPreview(null);
    setLastBatch(null);
    setProgress(null);
    setPhase("running");
    try {
      const r = await createRun(cfg);
      setRunId(r.run_id);
      startPolling(r.run_id);
    } catch (e) {
      setError((e as ApiError).message);
      setPhase("failed");
    }
  };

  const handleConfirm = async () => {
    if (!runId) return;
    if (!window.confirm("Execute the planned moves? Duplicates relocate to dupes-found/.")) return;
    setPhase("executing");
    try {
      setLastBatch(await confirmRun(runId));
      setPhase("executed");
    } catch (e) {
      setError((e as ApiError).message);
      setPhase("failed");
    }
  };

  const handleUndo = async () => {
    try {
      setLastBatch(await undoLast());
      setError(null);
    } catch (e) {
      setError((e as ApiError).message);
    }
  };

  const reset = () => {
    stopPoll();
    setPhase("idle");
    setRunId(null);
    setPreview(null);
    setProgress(null);
    setError(null);
    setLastBatch(null);
  };

  const busy = phase === "running" || phase === "executing";

  return (
    <div className="app">
      <header>
        <h1>Media Organizer</h1>
        <p className="muted">
          Find duplicate photos &amp; videos, keep the best, quarantine the rest. Loopback-only.
        </p>
      </header>

      <RunForm busy={busy} onRun={handleRun} />

      {error && <div className="error">⚠ {error}</div>}

      {phase === "running" && (
        <div className="status">
          {progress
            ? `${progress.phase}: ${progress.current}${progress.total ? `/${progress.total}` : ""}${progress.message ? " — " + progress.message : ""}`
            : "Starting run…"}
        </div>
      )}

      {preview && (
        <section className="results">
          <div className="summary">
            <span>
              <b>{preview.summary.duplicate_groups}</b> groups
            </span>
            <span>
              <b>{preview.summary.keepers}</b> keepers
            </span>
            <span>
              <b>{preview.summary.dupes_to_quarantine}</b> dupes
            </span>
            <span>
              <b>{preview.summary.moves_planned}</b> moves
            </span>
            <span>
              <b>{preview.summary.unique_files}</b> unique
            </span>
            <span className="muted">{preview.inventory_count} scanned</span>
          </div>

          <h2>Duplicate groups</h2>
          <GroupGallery groups={preview.groups} operations={preview.operations} />

          {preview.skipped.length > 0 && (
            <details className="skipped">
              <summary>{preview.skipped.length} skipped</summary>
              <ul>
                {preview.skipped.map((s) => (
                  <li key={s.path}>
                    <code>{s.path}</code> — {s.reason}
                  </li>
                ))}
              </ul>
            </details>
          )}

          {(phase === "previewed" || phase === "executed") && (
            <div className="actions">
              {phase === "previewed" && (
                <button className="primary" onClick={handleConfirm} disabled={busy}>
                  Confirm — execute moves
                </button>
              )}
              <button onClick={handleUndo} disabled={busy}>
                Undo last batch
              </button>
              <button onClick={reset}>New run</button>
            </div>
          )}
        </section>
      )}

      {lastBatch && (
        <div className="last-batch">
          Last batch <b>{lastBatch.state}</b> (seq {lastBatch.seq}, {lastBatch.operations.length} ops).
        </div>
      )}

      <HistoryView />
    </div>
  );
}
