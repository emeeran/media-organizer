// Run-pipeline orchestration (scan → detect → plan → preview → execute),
// lifted verbatim from App.tsx. Owns the SSE-style run stream, progress
// formatting, undo, cancel, crash-resume, and client-side group sorting.
import { useEffect, useMemo, useRef, useState } from "react";
import {
  confirmRun,
  createRun,
  discardCheckpoint,
  discardRun,
  getRun,
  isBackendReady,
  listResumable,
  resumeRun,
  streamRun,
  undoLast,
} from "../api";
import type {
  ApiError,
  BatchRecord,
  DuplicateGroupPreview,
  ProgressPayload,
  RunConfig,
  RunPreview,
  RunState,
} from "../types";

export type Phase = "idle" | "running" | "previewed" | "executing" | "executed" | "failed";
export type SortKey = "smart" | "dupes" | "size" | "date" | "path";

export const SORTS: { key: SortKey; label: string }[] = [
  { key: "smart", label: "Default order" },
  { key: "dupes", label: "Most dupes" },
  { key: "size", label: "Largest size" },
  { key: "date", label: "Newest date" },
  { key: "path", label: "Path A→Z" },
];

export const DEFAULT_CONFIG: RunConfig = {
  source_trees: [],
  destination_root: undefined,
  retention_strategy: "Original",
  organization_mode: "InPlace",
  date_granularity: "month",
  include_raw: false,
  rename_scheme: "None",
  sensitivity: "Balanced",
  // The Rust RunConfig has no serde defaults for these — send them all,
  // mirroring mo_domain::model::RunConfig::default() exactly.
  run_mode: "Dedupe+Organize",
  photo_formats: ["jpg", "jpeg", "png", "heic", "webp"],
  video_formats: ["mp4", "mov", "mkv", "avi", "m4v", "webm"],
  raw_formats: ["cr2", "nef", "arw", "dng", "rw2"],
  sidecar_formats: ["xmp", "aae", "on1", "on2", "mie"],
  exclude_dupes_found: true,
  sidecar_relocation: true,
  dupes_found_dir: "dupes-found",
  photo_phash_threshold: 6,
  photo_ahash_threshold: 2,
  photo_histogram_correlation: 0.98,
  video_duration_tolerance: 0.02,
  video_keyframe_match_ratio: 0.9,
  video_keyframe_sample_count: 10,
  video_color_histogram_correlation: 0.95,
};

export function isPreview(p: RunPreview | ProgressPayload): p is RunPreview {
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

export function progressText(p: ProgressPayload | null, startedAt: number | null): string {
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
export function progressParts(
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

/// States that end a *planning* stream. A run is already `previewed` by the
/// time an execute stream starts, so the two phases need separate lists.
const PLAN_TERMINAL: RunState[] = ["previewed", "failed", "discarded"];
const EXECUTE_TERMINAL: RunState[] = ["executed", "failed", "discarded"];

export function useRunPipeline() {
  const [phase, setPhase] = useState<Phase>("idle");
  const [runId, setRunId] = useState<string | null>(null);
  const [progress, setProgress] = useState<ProgressPayload | null>(null);
  const [preview, setPreview] = useState<RunPreview | null>(null);
  const [lastBatch, setLastBatch] = useState<BatchRecord | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [sort, setSort] = useState<SortKey>("smart");
  const [config, setConfig] = useState<RunConfig>(DEFAULT_CONFIG);
  const [undoing, setUndoing] = useState(false);
  const esRef = useRef<{ close: () => void } | null>(null);
  const runStartRef = useRef<number | null>(null);
  const activeRunId = useRef<string | null>(null);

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
    let id: number | null = null;
    const tick = async () => {
      if (stopped || backendReady) return;
      if (await isBackendReady()) {
        setBackendReady(true);
        // First success is the answer — stop polling for the app's lifetime.
        if (id != null) window.clearInterval(id);
      }
    };
    tick();
    id = window.setInterval(tick, 800);
    return () => {
      stopped = true;
      if (id != null) window.clearInterval(id);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const finishRun = async (id: string) => {
    // Ignore a completion for a run that's no longer active (cancelled/reset) (#10).
    if (activeRunId.current !== id) return;
    // SSE stream reached a terminal state — fetch the final run exactly once.
    try {
      const p = await getRun(id);
      // The await above opened a window for reset()/cancel: a run fetched
      // after discard_run is gone, and mapping that to "failed" showed a
      // spurious error banner on every user cancel.
      if (activeRunId.current !== id) return;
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
      // A run discarded while this fetch was in flight is not a failure —
      // only surface real errors for runs that are still active.
      if (activeRunId.current === id) {
        setError((e as ApiError).message);
        setPhase("failed");
      }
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

  const startStreaming = (id: string, waitFor: RunState[]) => {
    stopStream();
    esRef.current = streamRun(
      id,
      (p) => setProgress(p),
      () => void finishRun(id),
      waitFor,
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
      startStreaming(r.run_id, PLAN_TERMINAL);
    } catch (e) {
      setError((e as ApiError).message);
      setPhase("failed");
    }
  };

  const doMove = async () => {
    if (!runId) return;
    setProgress(null);
    runStartRef.current = Date.now();
    setPhase("executing");
    // Stream live move progress (EXECUTING events) while the batch runs.
    startStreaming(runId, EXECUTE_TERMINAL);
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
    // Deactivate the run BEFORE closing the stream: closing can synchronously
    // run finishRun for the still-active id, whose getRun(await) then rejects
    // against the discarded run and flipped every cancel into a "failed" banner.
    activeRunId.current = null;
    stopStream();
    runStartRef.current = null;
    setPhase("idle");
    setRunId(null);
    setPreview(null);
    setProgress(null);
    setError(null);
    setLastBatch(null);
  };

  const resume = async (cp: { run_id: string }) => {
    setResumable(null);
    await resumeRun(cp.run_id);
    setRunId(cp.run_id);
    activeRunId.current = cp.run_id;
    setPhase("running");
    setProgress(null);
    startStreaming(cp.run_id, PLAN_TERMINAL);
  };

  const discardCp = async (id: string) => {
    await discardCheckpoint(id);
    setResumable((rs) => (rs ? rs.filter((r) => r.run_id !== id) : rs));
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

  return {
    phase, runId, progress, preview, lastBatch, error, sort, setSort,
    config, patch, configLocked,
    busy, pct, backendReady, startedAt: runStartRef, undoing,
    resumable, resume, discardCp,
    handleRun, doMove, handleUndo, handleCancel, reset, setPreview,
    progressText, progressParts,
    sortedGroups,
  };
}

export type RunPipeline = ReturnType<typeof useRunPipeline>;
