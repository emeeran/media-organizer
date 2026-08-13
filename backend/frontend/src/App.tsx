import { useEffect, useMemo, useRef, useState } from "react";
import { confirmRun, createRun, getRun, isBackendReady, undoLast } from "./api";
import type {
  ApiError,
  BatchRecord,
  DuplicateGroupPreview,
  ProgressPayload,
  RunConfig,
  RunPreview,
} from "./types";
import About from "./components/About";
import GroupGallery from "./components/GroupGallery";
import HistoryView from "./components/HistoryView";
import RunForm from "./components/RunForm";
import ThemeToggle from "./components/ThemeToggle";

type Phase = "idle" | "running" | "previewed" | "executing" | "executed" | "failed";
type View = "organize" | "about";
type SortKey = "smart" | "dupes" | "size" | "date" | "path";

const SORTS: { key: SortKey; label: string }[] = [
  { key: "smart", label: "Default order" },
  { key: "dupes", label: "Most dupes" },
  { key: "size", label: "Largest size" },
  { key: "date", label: "Newest date" },
  { key: "path", label: "Path A→Z" },
];

function isPreview(p: RunPreview | ProgressPayload): p is RunPreview {
  return Array.isArray((p as RunPreview).groups);
}

const groupBytes = (g: DuplicateGroupPreview) =>
  g.members.reduce((s, m) => s + m.size_bytes, 0);
const groupNewestDate = (g: DuplicateGroupPreview) =>
  g.members.map((m) => m.capture_date ?? "").sort().at(-1) ?? "";

export default function App() {
  const [phase, setPhase] = useState<Phase>("idle");
  const [runId, setRunId] = useState<string | null>(null);
  const [progress, setProgress] = useState<ProgressPayload | null>(null);
  const [preview, setPreview] = useState<RunPreview | null>(null);
  const [lastBatch, setLastBatch] = useState<BatchRecord | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [view, setView] = useState<View>("organize");
  const [sort, setSort] = useState<SortKey>("smart");
  const timer = useRef<number | null>(null);

  const stopPoll = () => {
    if (timer.current) {
      window.clearInterval(timer.current);
      timer.current = null;
    }
  };
  useEffect(() => stopPoll, []);

  // Wait for the backend (desktop sidecar or dev server) to be reachable.
  const [backendReady, setBackendReady] = useState(false);
  useEffect(() => {
    let stopped = false;
    const tick = async () => {
      if (!stopped && (await isBackendReady())) {
        setBackendReady(true);
      }
    };
    tick();
    const id = window.setInterval(tick, 800);
    return () => {
      stopped = true;
      window.clearInterval(id);
    };
  }, []);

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
  const pct =
    progress && progress.total ? Math.min(100, Math.round((progress.current / progress.total) * 100)) : 0;

  const sortedGroups = useMemo(() => {
    if (!preview) return [];
    const gs = [...preview.groups];
    switch (sort) {
      case "dupes":
        return gs.sort((a, b) => b.dupes.length - a.dupes.length);
      case "size":
        return gs.sort((a, b) => groupBytes(b) - groupBytes(a));
      case "date":
        return gs.sort((a, b) => groupNewestDate(b).localeCompare(groupNewestDate(a)));
      case "path":
        return gs.sort((a, b) => a.keeper_path.localeCompare(b.keeper_path));
      default:
        return gs;
    }
  }, [preview, sort]);

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          <img src="/media_org_logo.png" alt="Media Organizer" />
          <div className="titles">
            <h1>Media Organizer</h1>
            <p className="tagline">Find dupes, keep the best, quarantine the rest.</p>
          </div>
        </div>
        <nav className="tabs">
          <button
            className={"tab" + (view === "organize" ? " active" : "")}
            onClick={() => setView("organize")}
          >
            Organize
          </button>
          <button
            className={"tab" + (view === "about" ? " active" : "")}
            onClick={() => setView("about")}
          >
            About
          </button>
        </nav>
        <span className="spacer" />
        <ThemeToggle />
      </header>

      {view === "about" ? (
        <About />
      ) : (
        <>
          {!backendReady && <div className="status">Starting backend…</div>}

          <RunForm busy={busy || !backendReady} onRun={handleRun} />

          {error && <div className="error">⚠ {error}</div>}

          {phase === "running" && (
            <div className="progress" role="status" aria-live="polite">
              <div className="track">
                <div className="fill" style={{ width: `${progress?.total ? pct : 35}%` }} />
              </div>
              <div className="label">
                {progress
                  ? `${progress.phase}: ${progress.current}${progress.total ? `/${progress.total}` : ""}${progress.message ? " — " + progress.message : ""}`
                  : "Starting run…"}
              </div>
            </div>
          )}

          {phase === "idle" && !preview && !error && backendReady && (
            <p className="hint">
              Enter one or more source folders above, choose how to pick keepers, then hit{" "}
              <b>Preview</b> for a side-effect-free plan you can confirm or undo. In the results,
              click any file to keep it instead of the auto-picked one.
            </p>
          )}

          {preview && (
            <section className="results">
              <div className="summary">
                <span className="chip accent">
                  <b>{preview.summary.duplicate_groups}</b>
                  <small>groups</small>
                </span>
                <span className="chip good">
                  <b>{preview.summary.keepers}</b>
                  <small>keepers</small>
                </span>
                <span className="chip warn">
                  <b>{preview.summary.dupes_to_quarantine}</b>
                  <small>dupes</small>
                </span>
                <span className="chip">
                  <b>{preview.summary.moves_planned}</b>
                  <small>moves</small>
                </span>
                <span className="chip">
                  <b>{preview.summary.unique_files}</b>
                  <small>unique</small>
                </span>
                <span className="chip muted">
                  <b>{preview.inventory_count}</b>
                  <small>scanned</small>
                </span>
              </div>

              <div className="results-toolbar">
                <h2>Duplicate groups</h2>
                <label className="sort-field">
                  <span>Sort</span>
                  <select value={sort} onChange={(e) => setSort(e.target.value as SortKey)}>
                    {SORTS.map((s) => (
                      <option key={s.key} value={s.key}>
                        {s.label}
                      </option>
                    ))}
                  </select>
                </label>
              </div>

              <GroupGallery
                groups={sortedGroups}
                operations={preview.operations}
                runId={runId}
                onReplanned={setPreview}
              />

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
                  <button className="ghost" onClick={handleUndo} disabled={busy}>
                    Undo last batch
                  </button>
                  <button className="ghost" onClick={reset}>
                    New run
                  </button>
                </div>
              )}
            </section>
          )}

          {lastBatch && (
            <div className="last-batch">
              Last batch <b>{lastBatch.state}</b> (seq {lastBatch.seq}, {lastBatch.operations.length}{" "}
              ops).
            </div>
          )}

          <HistoryView />
        </>
      )}
    </div>
  );
}
