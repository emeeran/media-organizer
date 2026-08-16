import { useEffect, useMemo, useRef, useState } from "react";
import {
  confirmRun,
  createRun,
  discardCheckpoint,
  discardRun,
  getRun,
  isBackendReady,
  listResumable,
  onToolState,
  onProgress,
  opCancel,
  toolStop,
  resumeRun,
  streamRun,
  toolActQuarantine,
  toolResults,
  toolScan,
  toolSelectionApply,
  toolToggleSelect,
  undoLast,
} from "./api";
import type {
  ApiError,
  BatchRecord,
  DuplicateGroupPreview,
  ProgressPayload,
  RunConfig,
  RunPreview,
} from "./types";
import Convert from "./components/Convert";
import DetectForm from "./components/DetectForm";
import GroupGallery from "./components/GroupGallery";
import HistoryView from "./components/HistoryView";
import MovePlan from "./components/MovePlan";
import OrganizeForm from "./components/OrganizeForm";
import Settings from "./components/Settings";
import Tools from "./components/Tools";
import { exportReport, REPORT_FORMATS, type ReportFormat } from "./report";
import ToolSidebar, { type ToolKey } from "./components/layout/ToolSidebar";
import ProgressHeader from "./components/layout/ProgressHeader";
import EntryBar, { type SelectionRule } from "./components/layout/EntryBar";
import PathConfigPanel, { type PathConfig as PathConfigT, EMPTY_PATH_CONFIG } from "./components/paths/PathConfigPanel";
import FlatResults from "./components/results/FlatResults";
import { SessionProvider, useSession } from "./state/SessionContext";
import GroupedResults from "./components/results/GroupedResults";


type Phase = "idle" | "running" | "previewed" | "executing" | "executed" | "failed";
type View = ToolKey;
type SortKey = "smart" | "dupes" | "size" | "date" | "path";
type Theme = "light" | "dark" | "sepia";

const SORTS: { key: SortKey; label: string }[] = [
  { key: "smart", label: "Default order" },
  { key: "dupes", label: "Most dupes" },
  { key: "size", label: "Largest size" },
  { key: "date", label: "Newest date" },
  { key: "path", label: "Path A→Z" },
];

const DEFAULT_CONFIG: RunConfig = {
  source_trees: [],
  destination_root: undefined,
  retention_strategy: "Original",
  organization_mode: "InPlace",
  date_granularity: "month",
  include_raw: false,
  rename_scheme: "None",
  sensitivity: "Balanced",
};

const THEME_KEY = "mo-theme";
function preferredTheme(): Theme {
  if (typeof window !== "undefined" && window.matchMedia) {
    return window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
  }
  return "dark";
}

function isPreview(p: RunPreview | ProgressPayload): p is RunPreview {
  return Array.isArray((p as RunPreview).groups);
}

const groupBytes = (g: DuplicateGroupPreview) =>
  g.members.reduce((s, m) => s + m.size_bytes, 0);
const groupNewestDate = (g: DuplicateGroupPreview) =>
  g.members.map((m) => m.capture_date ?? "").sort().at(-1) ?? "";

function fmtEta(sec: number): string {
  if (!isFinite(sec) || sec <= 0) return "";
  if (sec < 60) return `${Math.round(sec)}s`;
  return `${Math.floor(sec / 60)}m ${Math.round(sec % 60)}s`;
}

/** Progress label with %, files/sec + ETA, derived from the run://progress stream. */
const PHASE_LABELS: Record<string, string> = {
  scanning: "Scanning",
  detecting: "Detecting",
  planning: "Planning",
  executing: "Moving files",
  previewed: "Preview ready",
};

function progressText(p: ProgressPayload | null, startedAt: number | null): string {
  if (!p) return "Starting run…";
  const total = p.total ?? 0;
  const cur = `${p.current}${total ? `/${total}` : ""}`;
  const pctLabel = total ? ` (${Math.round((p.current / total) * 100)}%)` : "";
  const elapsed = startedAt ? (Date.now() - startedAt) / 1000 : 0;
  const rate = elapsed > 1 && p.current > 0 ? p.current / elapsed : 0;
  const label = PHASE_LABELS[p.phase] ?? p.phase;
  if (rate > 0 && total && p.current < total) {
    return `${label}: ${cur}${pctLabel} · ${rate.toFixed(0)}/s · ETA ${fmtEta(
      (total - p.current) / rate
    )}`;
  }
  return `${label}: ${cur}${pctLabel}`;
}

/** Two-line variant for the prominent card: big headline + rate/ETA sub-line. */
function progressParts(
  p: ProgressPayload,
  startedAt: number | null
): { head: string; sub: string } {
  const total = p.total ?? 0;
  const cur = `${p.current}${total ? `/${total}` : ""}`;
  const pct = total ? ` (${Math.round((p.current / total) * 100)}%)` : "";
  const head = `${PHASE_LABELS[p.phase] ?? p.phase}: ${cur}${pct}`;
  const elapsed = startedAt ? (Date.now() - startedAt) / 1000 : 0;
  const rate = elapsed > 1 && p.current > 0 ? p.current / elapsed : 0;
  if (rate > 0 && total && p.current < total) {
    return {
      head,
      sub: `${rate.toFixed(0)}/s · ETA ${fmtEta((total - p.current) / rate)}`,
    };
  }
  return { head, sub: "" };
}

function AppInner() {
  const [phase, setPhase] = useState<Phase>("idle");
  const [runId, setRunId] = useState<string | null>(null);
  const [progress, setProgress] = useState<ProgressPayload | null>(null);
  const [preview, setPreview] = useState<RunPreview | null>(null);
  const [lastBatch, setLastBatch] = useState<BatchRecord | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [view, setView] = useState<View>("duplicates");
  const [sort, setSort] = useState<SortKey>("smart");
  const [exportOpen, setExportOpen] = useState(false);
  const [config, setConfig] = useState<RunConfig>(DEFAULT_CONFIG);
  const [theme, setTheme] = useState<Theme>(() => {
    const saved = localStorage.getItem(THEME_KEY);
    return saved === "light" || saved === "dark" || saved === "sepia"
      ? saved
      : preferredTheme();
  });
  const esRef = useRef<{ close: () => void } | null>(null);
  const runStartRef = useRef<number | null>(null);
  const activeRunId = useRef<string | null>(null);
  const [undoing, setUndoing] = useState(false);
  const [confirmMove, setConfirmMove] = useState(false);

  // Apply + persist the theme (replaces the old ThemeToggle component).
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem(THEME_KEY, theme);
  }, [theme]);

  const session = useSession();
  // ---- Live operation progress (scans + utility ops) + cancel ---- //
  const [opProgress, setOpProgress] = useState<{
    opId: string;
    label: string;
    stage?: string;
    current: number;
    total: number | null;
  } | null>(null);
  const [runningOpId, setRunningOpId] = useState<string | null>(null);

  useEffect(() => {
    let un: (() => void) | null = null;
    let dead = false;
    onProgress({
      onTool: (p) => {
        if (!session.ticket || p.op_id !== session.ticket) return;
        setOpProgress({
          opId: p.op_id,
          label: p.label,
          stage: p.stage,
          current: p.current,
          total: p.total ?? null,
        });
      },
      onOp: (p) => {
        setRunningOpId(p.op_id);
        setOpProgress({
          opId: p.op_id,
          label: p.label,
          current: p.current,
          total: p.total,
        });
      },
      onOpDone: (d) => {
        setRunningOpId((cur) => (cur === d.op_id ? null : cur));
        setOpProgress((cur) => (cur?.opId === d.op_id ? null : cur));
      },
    }).then((u) => {
      if (dead) u();
      else un = u;
    });
    return () => {
      dead = true;
      un?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session.ticket]);

  const cancelRunningOp = async () => {
    if (session.ticket && session.running) {
      await toolStop(session.ticket);
    } else if (runningOpId) {
      await opCancel(runningOpId);
    } else {
      await handleCancel();
    }
  };

  // ---- Standalone tool sessions (czkawka-style) ---- //
  const [pathConfig, setPathConfig] = useState<PathConfigT>(EMPTY_PATH_CONFIG);
  const isStandaloneTool = !["duplicates", "organize", "settings", "history"].includes(view);
  const toolId: import("./api").ToolId = view as import("./api").ToolId;
  const referencePaths = useMemo(
    () => new Set<string>([]),
    []
  );

  useEffect(() => {
    let un: import("@tauri-apps/api/event").UnlistenFn | null = null;
    let dead = false;
    onToolState((e) => {
      if (!session.ticket || e.ticket !== session.ticket) return;
      if (e.state === "done") {
        void loadResults(e.ticket);
      } else if (e.state === "stopped" || e.state === "failed") {
        session.setSession({ running: false });
      }
    }).then((u) => {
      if (dead) u();
      else un = u;
    });
    return () => {
      dead = true;
      un?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session.ticket]);

  const loadResults = async (ticket: string) => {
    try {
      const page = await toolResults(ticket, 0, 500);
      session.setSession({
        running: false,
        groups: page.groups,
        flats: page.flats,
        totalGroups: page.total_groups,
        totalFlats: page.total_flats,
      });
    } catch {
      session.setSession({ running: false });
    }
  };

  const startToolScan = async () => {
    if (pathConfig.included.length === 0) return;
    session.reset();
    session.setSession({ running: true });
    try {
      const r = await toolScan(toolId, {
        included_directories: pathConfig.included,
        excluded_directories: pathConfig.excluded,
        reference_directories: pathConfig.reference,
        minimal_file_size: pathConfig.minimalFileSize,
      });
      session.setSession({ ticket: r.ticket, running: true });
    } catch (e) {
      setError((e as ApiError).message);
      session.setSession({ running: false });
    }
  };

  const applyRule = async (rule: SelectionRule) => {
    if (!session.ticket) return;
    try {
      await toolSelectionApply(session.ticket, rule);
      // Re-sync local selection from the page (selection lives server-side).
      const page = await toolResults(session.ticket, 0, 500);
      session.setSession({ groups: page.groups, flats: page.flats });
    } catch (e) {
      setError((e as ApiError).message);
    }
  };

  const exportToolResults = async () => {
    const rows = [
      ...session.groups.flatMap((g) =>
        g.members.map((m) => ({ path: m.path, group: g.group_id, size: m.size_bytes })),
      ),
      ...session.flats.map((f) => ({ path: f.path, group: "", size: f.size_bytes })),
    ];
    const csv = "path,group,size\n" + rows.map((r) => `"${r.path}","${r.group}",${r.size}`).join("\n");
    const blob = new Blob([csv], { type: "text/csv" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `${toolId}-results.csv`;
    a.click();
    URL.revokeObjectURL(url);
  };

  const quarantineSelection = async () => {
    if (!session.ticket) return;
    try {
      await toolActQuarantine(session.ticket);
      await loadResults(session.ticket);
    } catch (e) {
      setError((e as ApiError).message);
    }
  };

  const patch = (p: Partial<RunConfig>) => setConfig((c) => ({ ...c, ...p }));
  // No replan-on-config endpoint exists, so lock config while a run is active.
  const configLocked = phase !== "idle" && phase !== "failed";

  const stopStream = () => {
    if (esRef.current) {
      esRef.current.close();
      esRef.current = null;
    }
  };
  useEffect(() => stopStream, []);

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

  const finishRun = async (id: string) => {
    // Ignore a completion for a run that's no longer active (cancelled/reset) (#10).
    if (activeRunId.current !== id) return;
    // SSE stream reached a terminal state — fetch the final run exactly once.
    try {
      const p = await getRun(id);
      if (isPreview(p)) {
        if (p.state === "previewed") {
          setPreview(p);
          setPhase("previewed");
        } else if (p.state === "executed") {
          setPreview(p);
          setPhase("executed");
        } else if (p.state === "failed") {
          setError(p.error?.message ?? "run failed");
          setPhase("failed");
        }
      }
    } catch (e) {
      setError((e as ApiError).message);
      setPhase("failed");
    } finally {
      stopStream();
    }
  };

  // Crash-resume (#9): offer to continue a checkpointed scan on load.
  const [resumable, setResumable] = useState<{ run_id: string; items: number }[] | null>(null);
  useEffect(() => {
    listResumable()
      .then((r) => setResumable(r.checkpoints))
      .catch(() => {});
  }, []);

  const startStreaming = (id: string) => {
    stopStream();
    esRef.current = streamRun(
      id,
      (p) => setProgress(p),
      () => void finishRun(id),
    );
  };

  const handleRun = async () => {
    if (config.source_trees.length === 0) return;
    setError(null);
    setPreview(null);
    setLastBatch(null);
    setProgress(null);
    setPhase("running");
    try {
      const r = await createRun(config);
      setRunId(r.run_id);
      activeRunId.current = r.run_id;
      runStartRef.current = Date.now();
      startStreaming(r.run_id);
    } catch (e) {
      setError((e as ApiError).message);
      setPhase("failed");
    }
  };

  const doMove = async () => {
    setConfirmMove(false);
    if (!runId) return;
    setProgress(null);
    runStartRef.current = Date.now();
    setPhase("executing");
    // Stream live move progress (EXECUTING events) while the batch runs.
    startStreaming(runId);
    try {
      setLastBatch(await confirmRun(runId));
      setPhase("executed");
    } catch (e) {
      setError((e as ApiError).message);
      setPhase("failed");
    } finally {
      stopStream();
    }
  };

  const handleUndo = async () => {
    setUndoing(true);
    try {
      setLastBatch(await undoLast());
      setError(null);
    } catch (e) {
      setError((e as ApiError).message);
    } finally {
      setUndoing(false);
    }
  };

  const handleCancel = async () => {
    // Abort an in-flight scan (the server cancels via discard) or discard a
    // previewed run, then return to idle (#12).
    if (runId) {
      try {
        await discardRun(runId);
      } catch {
        /* best-effort: run may already be gone or not discardable */
      }
    }
    reset();
  };

  const reset = () => {
    stopStream();
    runStartRef.current = null;
    activeRunId.current = null;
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

  const groupCount = preview?.summary.duplicate_groups ?? 0;
  const hasPreview = !!preview;

  // ---- Sidebar action blocks (per tab, phase-aware) ---- //
  const duplicatesActions = (
    <div className="sidebar-actions">
      {phase === "running" && (
        <button className="ghost" onClick={handleCancel}>
          Cancel scan
        </button>
      )}
      {hasPreview && (
        <div className="export-inline">
          <button
            type="button"
            className={"ghost" + (exportOpen ? " active" : "")}
            onClick={() => setExportOpen((o) => !o)}
            aria-expanded={exportOpen}
          >
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
            >
              <path d="M12 3v12M7 10l5 5 5-5M5 21h14" />
            </svg>
            Export report
          </button>
          {exportOpen && (
            <div className="export-inline-options">
              {REPORT_FORMATS.map((f) => (
                <button
                  key={f.key}
                  type="button"
                  className="menu-item"
                  onClick={() => {
                    exportReport(preview, f.key as ReportFormat);
                    setExportOpen(false);
                  }}
                >
                  {f.label} report<small>.{f.ext}</small>
                </button>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );

  const organizeActions = (
    <div className="sidebar-actions">
      {phase === "running" ? (
        <p className="rail-hint muted">Scanning… switch to Duplicates to cancel.</p>
      ) : phase === "executing" ? (
        <p className="rail-hint progress-inline">
          {progressText(progress, runStartRef.current)}
        </p>
      ) : !hasPreview ? (
        <p className="rail-hint muted">Run a Scan in the Duplicates tab first.</p>
      ) : phase === "previewed" ? (
        <>
          <button className="primary" onClick={() => setConfirmMove(true)} disabled={busy}>
            Move duplicates
          </button>
          <button className="ghost" onClick={handleCancel}>
            Cancel
          </button>
          <button className="ghost" onClick={handleUndo} disabled={busy || undoing}>
            {undoing ? "Undoing…" : "Undo last batch"}
          </button>
        </>
      ) : phase === "executed" ? (
        <>
          <span className="moved-note">✓ Moves applied</span>
          <button className="ghost" onClick={handleUndo} disabled={busy || undoing}>
            {undoing ? "Undoing…" : "Undo last batch"}
          </button>
          <button className="ghost" onClick={reset}>
            New run
          </button>
        </>
      ) : null}
    </div>
  );

  return (
    <div className="app">
      <ToolSidebar active={view} onSelect={setView} />
      {isStandaloneTool && session && (
        <aside className="sidebar tool-config-panel">
          <PathConfigPanel config={pathConfig} onChange={setPathConfig} />
          <button
            className={"primary" + (session.running ? " disabled" : "")}
            disabled={session.running}
            onClick={() => void startToolScan()}
          >
            {session.running ? "Scanning…" : "Search"}
          </button>
          {session.ticket && !session.running && (
            <button className="ghost" onClick={() => void loadResults(session.ticket!)}>
              Refresh results
            </button>
          )}
        </aside>
      )}
      {!isStandaloneTool && (view === "duplicates" || view === "organize") && (
        <aside className="sidebar">
          {view === "duplicates" && (
            <>
              <DetectForm
                config={config}
                onPatch={patch}
                onScan={handleRun}
                busy={busy}
                configLocked={configLocked}
              />
              {duplicatesActions}
            </>
          )}
          {view === "organize" && (
            <>
              <OrganizeForm config={config} onPatch={patch} configLocked={configLocked} />
              {organizeActions}
              <Convert defaultSource={config.source_trees[0] ?? ""} disabled={busy} />
              <Tools defaultRoot={config.source_trees[0] ?? ""} disabled={busy} />
            </>
          )}
        </aside>
      )}

      <main className="content">
        <ProgressHeader
          progress={progress}
          op={opProgress}
          startedAt={runStartRef.current}
          onStop={() => void cancelRunningOp()}
          running={
            busy || (session?.running ?? false) || runningOpId !== null
          }
        />
        {resumable !== null && resumable.length > 0 && (
          <div className="resume-banner">
            <span>
              Interrupted scan found ({resumable[0].items} files fingerprinted) — resume without
              re-scanning?
            </span>
            <div className="convert-actions">
              <button
                type="button"
                className="primary"
                onClick={async () => {
                  const cp = resumable[0];
                  setResumable(null);
                  await resumeRun(cp.run_id);
                  setRunId(cp.run_id);
                  activeRunId.current = cp.run_id;
                  setPhase("running");
                  setProgress(null);
                  startStreaming(cp.run_id);
                }}
              >
                Resume
              </button>
              <button
                type="button"
                className="ghost"
                onClick={async () => {
                  await discardCheckpoint(resumable[0].run_id);
                  setResumable([]);
                }}
              >
                Discard
              </button>
            </div>
          </div>
        )}
        {view === "settings" ? (
          <Settings
            theme={theme}
            onTheme={setTheme}
            config={config}
            onApplyConfig={patch}
          />
        ) : view === "history" ? (
          <section className="results">
            <div className="results-head">
              <h2>History & Undo</h2>
            </div>
            <HistoryView />
          </section>
        ) : isStandaloneTool ? (
          <section className="results tool-results-view">
            {session.running && <div className="status">Scanning…</div>}
            {session.totalGroups > 0 && (
              <>
                <GroupedResults
                  groups={session.groups}
                  selection={session.selection}
                  onToggle={(p) => {
                    session.toggle(p);
                    if (session.ticket) void toolToggleSelect(session.ticket, p);
                  }}
                  referencePaths={referencePaths}
                />
                <EntryBar
                  selectedCount={session.selection.size}
                  total={session.totalGroups}
                  onRule={(rule) => void applyRule(rule)}
                  onExport={() => void exportToolResults()}
                  onAct={() => void quarantineSelection()}
                  busy={false}
                />
              </>
            )}
            {session.totalFlats > 0 && (
              <>
                <FlatResults
                  items={session.flats}
                  selection={session.selection}
                  onToggle={(p) => {
                    session.toggle(p);
                    if (session.ticket) void toolToggleSelect(session.ticket, p);
                  }}
                />
                <EntryBar
                  selectedCount={session.selection.size}
                  total={session.totalFlats}
                  onRule={(rule) => void applyRule(rule)}
                  onExport={() => void exportToolResults()}
                  onAct={() => void quarantineSelection()}
                  actLabel="Quarantine selected"
                  busy={false}
                />
              </>
            )}
            {!session.running &&
              session.totalGroups === 0 &&
              session.totalFlats === 0 &&
              session.ticket && <div className="status">No results.</div>}
          </section>
        ) : view === "organize" ? (
          <>
            {!backendReady && <div className="status">Starting backend…</div>}
            {error && <div className="error">⚠ {error}</div>}
            {(phase === "running" || phase === "executing") && (
              <div className="progress prominent" role="status" aria-live="polite">
                <div className="track">
                  <div className="fill" style={{ width: `${progress?.total ? pct : 35}%` }} />
                </div>
                <div className="label">
                  {progress
                    ? (() => {
                        const { head, sub } = progressParts(progress, runStartRef.current);
                        return (
                          <>
                            {head}
                            {sub && <small>{sub}</small>}
                          </>
                        );
                      })()
                    : phase === "executing"
                      ? "Moving files…"
                      : "Starting run…"}
                </div>
              </div>
            )}
            {phase !== "running" && phase !== "executing" &&
              (preview ? (
                <section className="results">
                  <div className="results-head">
                    <h2>Move plan</h2>
                  </div>
                  <div className="stat-strip">
                    <span>
                      <b>{preview.summary.moves_planned}</b> moves
                    </span>
                    <span>
                      <b>{preview.summary.dupes_to_quarantine}</b> to quarantine
                    </span>
                    <span>
                      <b>{preview.summary.keepers}</b> keepers
                    </span>
                  </div>

                  <MovePlan preview={preview} />

                  {lastBatch && (
                    <div className="last-batch">
                      Last batch <b>{lastBatch.state}</b> (seq {lastBatch.seq},{" "}
                      {lastBatch.operations.length} ops).
                    </div>
                  )}

                  <HistoryView />
                </section>
              ) : (
                phase === "idle" &&
                !error && (
                  <div className="empty">
                    <img src="/media_org_logo.png" alt="" />
                    <p className="empty-title">No move plan yet</p>
                    <p>
                      Run a <b>Scan</b> in the Duplicates tab, then review where files will go and{" "}
                      <b>Move duplicates</b> from the sidebar.
                    </p>
                  </div>
                )
              ))}
          </>
        ) : (
          <>
            {!backendReady && <div className="status">Starting backend…</div>}
            {error && <div className="error">⚠ {error}</div>}
            {(phase === "running" || phase === "executing") && (
              <div className="progress prominent" role="status" aria-live="polite">
                <div className="track">
                  <div className="fill" style={{ width: `${progress?.total ? pct : 35}%` }} />
                </div>
                <div className="label">
                  {progress
                    ? (() => {
                        const { head, sub } = progressParts(progress, runStartRef.current);
                        return (
                          <>
                            {head}
                            {sub && <small>{sub}</small>}
                          </>
                        );
                      })()
                    : phase === "executing"
                      ? "Moving files…"
                      : "Starting run…"}
                </div>
              </div>
            )}
            {phase !== "running" && phase !== "executing" &&
              (preview ? (
                <section className="results">
                  <div className="results-head">
                    <h2>
                      {groupCount} duplicate group{groupCount === 1 ? "" : "s"}
                    </h2>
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

                  <div className="stat-strip">
                    <span>
                      <b>{preview.summary.keepers}</b> keepers
                    </span>
                    <span>
                      <b>{preview.summary.dupes_to_quarantine}</b> to quarantine
                    </span>
                    <span>
                      <b>{preview.summary.moves_planned}</b> moves
                    </span>
                    <span className="muted">
                      <b>{preview.inventory_count}</b> scanned
                    </span>
                  </div>

                  <GroupGallery groups={sortedGroups} runId={runId} onReplanned={setPreview} />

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

                  <button type="button" className="ghost tab-cta" onClick={() => setView("organize")}>
                    Review destinations &amp; move →
                  </button>
                </section>
              ) : (
                phase === "idle" &&
                !error &&
                backendReady && (
                  <div className="empty">
                    <img src="/media_org_logo.png" alt="" />
                    <p className="empty-title">No results yet</p>
                    <p>
                      Add source folders in the sidebar and hit <b>Scan</b> for a side-effect-free
                      plan. Click any file to keep it instead of the auto-pick, then switch to{" "}
                      <b>Organize</b> to move.
                    </p>
                  </div>
                )
              ))}
          </>
        )}
      </main>

      {confirmMove && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Confirm move"
          onClick={() => setConfirmMove(false)}
        >
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <h3>Move duplicates?</h3>
            <p className="muted">
              Duplicates relocate to <code>dupes-found/</code>. Reversible via Undo.
            </p>
            <div className="modal-actions">
              <button className="ghost" onClick={() => setConfirmMove(false)}>
                Cancel
              </button>
              <button className="primary" onClick={doMove}>
                Move duplicates
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

export default function App() {
  return (
    <SessionProvider>
      <AppInner />
    </SessionProvider>
  );
}
