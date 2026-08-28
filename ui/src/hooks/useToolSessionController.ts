// Standalone tool-session orchestration (tool-style sessions), lifted from
// App.tsx. Owns per-tool path config, scan lifecycle, progress subscriptions,
// selection rules, quarantine, CSV export, and the elapsed-time measurement
// for the status bar.
import { useEffect, useMemo, useRef, useState } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  onProgress,
  onToolState,
  opCancel,
  opPause,
  toolActQuarantine,
  toolPause,
  toolResults,
  toolScan,
  toolSelectionApply,
  toolStop,
  toolToggleSelect,
  type SelectionRule,
  type ToolId,
} from "../api";
import type { ApiError } from "../types";
import { useSession } from "../state/SessionContext";

export interface PathConfig {
  included: string[];
  excluded: string[];
  reference: string[];
  minimalFileSize: number;
  extensions: string;
  bigFilesN: number;
}

export const EMPTY_PATH_CONFIG: PathConfig = {
  included: [],
  excluded: [],
  reference: [],
  minimalFileSize: 1,
  extensions: "",
  bigFilesN: 50,
};

export interface OpProgressDisplay {
  opId: string;
  label: string;
  stage?: string;
  current: number;
  total: number | null;
  /** Byte-level throughput (the engine hashing stages). */
  bytes?: number;
  bytesTotal?: number;
  /** Wall-clock start for rate/ETA; stamped when this op first appears. */
  startedAt: number;
}

export function useToolSessionController() {
  const session = useSession();
  const [error, setError] = useState<string | null>(null);
  // Per-tool path config so switching tools preserves each tool's paths.
  const [configs, setConfigs] = useState<Record<string, PathConfig>>({});
  const toolRef = useRef<ToolId | null>(null);
  const scanStartRef = useRef<number | null>(null);
  const [elapsedMs, setElapsedMs] = useState<number | null>(null);
  const [doneStats, setDoneStats] = useState<{ count: number; bytes: number } | null>(null);
  const [runningOpId, setRunningOpId] = useState<string | null>(null);
  const [opProgress, setOpProgress] = useState<OpProgressDisplay | null>(null);
  const [paused, setPaused] = useState(false);
  /** Active pipeline run id — the engine hashing events use it as op_id. */
  const activeRunIdRef = useRef<string | null>(null);

  /** Called by App whenever the pipeline run changes so tool://progress
   *  events for the run's detect phase (op_id = run_id) reach the status bar. */
  const trackRun = (id: string | null) => {
    activeRunIdRef.current = id;
  };

  const pathConfig = useMemo<Record<ToolId, PathConfig>>(() => {
    // Stable per-tool lookup with EMPTY fallback; ToolId is a closed union.
    return new Proxy({} as Record<ToolId, PathConfig>, {
      get: (_t, prop: string) => configs[prop] ?? EMPTY_PATH_CONFIG,
    });
  }, [configs]);

  const setPathConfig = (tool: ToolId, next: PathConfig) =>
    setConfigs((cs) => ({ ...cs, [tool]: next }));

  // ---- Live operation progress (scans + utility ops) + cancel ---- //
  useEffect(() => {
    let un: (() => void) | null = null;
    let dead = false;
    onProgress({
      onTool: (p) => {
        // Match the active tool ticket OR the pipeline run — the run pipeline
        // bridges the engine hashing progress with op_id = run_id (commands.rs).
        if (p.op_id !== session.ticket && p.op_id !== activeRunIdRef.current) return;
        setOpProgress((cur) => ({
          opId: p.op_id,
          label: p.label,
          stage: p.stage,
          current: p.current,
          total: p.total ?? null,
          bytes: p.bytes,
          bytesTotal: p.bytes_total,
          startedAt: cur?.opId === p.op_id ? cur.startedAt : Date.now(),
        }));
      },
      onOp: (p) => {
        setRunningOpId(p.op_id);
        setOpProgress((cur) => ({
          opId: p.op_id,
          label: p.label,
          current: p.current,
          total: p.total,
          startedAt: cur?.opId === p.op_id ? cur.startedAt : Date.now(),
        }));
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

  // ---- Tool session state transitions ---- //
  useEffect(() => {
    let un: UnlistenFn | null = null;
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
        // The server holds the authoritative selection — mirror it instead of
        // keeping whatever the local Set guessed.
        selection: new Set(page.selected),
      });
      // Status-bar stats: count + total bytes over the first page.
      const memberBytes = page.groups.reduce(
        (s, g) => s + g.members.reduce((x, m) => x + m.size_bytes, 0),
        0
      );
      const flatBytes = page.flats.reduce((s, f) => s + f.size_bytes, 0);
      setDoneStats({
        count: page.total_groups > 0
          ? page.groups.reduce((s, g) => s + g.members.length, 0)
          : page.total_flats,
        bytes: memberBytes + flatBytes,
      });
      if (scanStartRef.current != null) {
        setElapsedMs(Date.now() - scanStartRef.current);
      }
    } catch {
      session.setSession({ running: false });
    }
  };

  const startScan = async (tool: ToolId) => {
    const cfg = configs[tool] ?? EMPTY_PATH_CONFIG;
    if (cfg.included.length === 0) return;
    toolRef.current = tool;
    session.reset();
    setError(null);
    setDoneStats(null);
    setElapsedMs(null);
    scanStartRef.current = Date.now();
    session.setSession({ running: true });
    try {
      const r = await toolScan(tool, {
        included_directories: cfg.included,
        excluded_directories: cfg.excluded,
        reference_directories: cfg.reference,
        minimal_file_size: cfg.minimalFileSize,
        big_files_n: tool === "big-files" ? cfg.bigFilesN : undefined,
        allowed_extensions: cfg.extensions
          ? cfg.extensions.split(",").map((s) => s.trim()).filter(Boolean)
          : undefined,
      });
      session.setSession({ ticket: r.ticket, running: true });
    } catch (e) {
      setError((e as ApiError).message);
      session.setSession({ running: false });
    }
  };

  const stop = async () => {
    setPaused(false);
    if (session.ticket && session.running) {
      await toolStop(session.ticket);
    } else if (runningOpId) {
      await opCancel(runningOpId);
    }
  };

  /** Pause/resume whatever is currently in flight (scan ticket, pipeline
   *  run, or utility op). Mirrors cancelRunningOp's precedence. */
  const togglePause = async (fallbackCancel: () => Promise<void>) => {
    const next = !paused;
    setPaused(next);
    try {
      if (session.ticket && session.running) {
        await toolPause(session.ticket, next);
      } else if (activeRunIdRef.current && runningOpId === null) {
        // Pipeline run: its engine progress flows under the run id.
        await toolPause(activeRunIdRef.current, next).catch(() => null);
        await opPause(activeRunIdRef.current, next).catch(() => null);
      } else if (runningOpId) {
        await opPause(runningOpId, next);
      } else {
        void fallbackCancel;
      }
    } catch {
      setPaused(!next);
    }
  };

  const applyRule = async (rule: SelectionRule) => {
    if (!session.ticket) return;
    try {
      await toolSelectionApply(session.ticket, rule);
      // Re-sync rows AND the local selection mirror from the page — the rule
      // rebuilt the server-side set, so quarantine would move a different set
      // than the pre-rule checkboxes suggested.
      const page = await toolResults(session.ticket, 0, 500);
      session.setSession({
        groups: page.groups,
        flats: page.flats,
        selection: new Set(page.selected),
      });
    } catch (e) {
      setError((e as ApiError).message);
    }
  };

  const toggle = async (path: string) => {
    session.toggle(path);
    if (!session.ticket) return;
    try {
      await toolToggleSelect(session.ticket, path);
    } catch (e) {
      // The server holds the authoritative set: revert the optimistic toggle
      // instead of silently diverging from what quarantine would act on.
      session.toggle(path);
      setError((e as ApiError).message);
    }
  };

  const exportCsv = (tool: ToolId) => {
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
    a.download = `${tool}-results.csv`;
    a.click();
    URL.revokeObjectURL(url);
  };

  const quarantine = async () => {
    if (!session.ticket) return;
    try {
      await toolActQuarantine(session.ticket);
      await loadResults(session.ticket);
    } catch (e) {
      setError((e as ApiError).message);
    }
  };

  const cancelRunningOp = async (fallback: () => Promise<void>) => {
    if (session.ticket && session.running) {
      await toolStop(session.ticket);
    } else if (runningOpId) {
      await opCancel(runningOpId);
    } else {
      await fallback();
    }
  };

  return {
    session, error, setError,
    pathConfig, setPathConfig,
    startScan, stop, refresh: loadResults, applyRule, toggle, exportCsv, quarantine,
    opProgress, runningOpId, cancelRunningOp, trackRun, paused, togglePause,
    elapsedMs, doneStats,
    scanStartedAt: scanStartRef,
  };
}

export type ToolSessionController = ReturnType<typeof useToolSessionController>;
