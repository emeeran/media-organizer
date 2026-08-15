// Typed IPC client for the native Rust backend (Tauri commands + events).
// Same exported names/arity as the old fetch client so components port
// unchanged; `fetch()` → `invoke()`, SSE `EventSource` → `listen()`.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

import type {
  ApiError,
  BatchRecord,
  ProgressPayload,
  RunConfig,
  RunCreated,
  RunPreview,
} from "./types";

/** Invoke a command and normalize errors to ApiError shape. */
async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return (await invoke<T>(cmd, args)) as T;
  } catch (e) {
    // Rust commands return serde_json error values (or plain strings).
    if (typeof e === "object" && e !== null && "code" in (e as object)) {
      throw e as ApiError;
    }
    throw { code: "ipc_error", message: String(e) } satisfies ApiError;
  }
}

export const isBackendReady = (): Promise<boolean> =>
  call<unknown>("app_health")
    .then(() => true)
    .catch(() => false);

export const createRun = (cfg: RunConfig): Promise<RunCreated> =>
  call<RunCreated>("create_run", { config: cfg });

export const getRun = (id: string): Promise<RunPreview | ProgressPayload> =>
  call<RunPreview | ProgressPayload>("get_run", { runId: id });

/**
 * Stream live run progress over Tauri events (`run://progress`) instead of
 * SSE. The backend emits a terminal `run://state` event (previewed /
 * executed / failed / discarded) — at which point the caller should fetch the
 * final RunPreview once via getRun().
 */
export const streamRun = (
  id: string,
  onProgress: (p: ProgressPayload) => void,
  onDone: () => void,
): { close: () => void } => {
  let unlisteners: UnlistenFn[] = [];
  let closed = false;
  const finish = () => {
    if (!closed) {
      closed = true;
      unlisteners.forEach((u) => u());
      unlisteners = [];
      onDone();
    }
  };
  void (async () => {
    const u1 = await listen<ProgressPayload>("run://progress", (e) => {
      if (e.payload.run_id === id) onProgress(e.payload);
    });
    const u2 = await listen<{ run_id: string; state: string }>("run://state", (e) => {
      if (e.payload.run_id === id) finish();
    });
    if (closed) {
      u1();
      u2();
      return;
    }
    unlisteners.push(u1, u2);
  })();
  return { close: finish };
};

export const cancelRun = (id: string): Promise<boolean> =>
  call<boolean>("cancel_run", { runId: id });

export const confirmRun = (id: string): Promise<BatchRecord> =>
  call<BatchRecord>("confirm_run", { runId: id });

/** Override the auto-chosen keeper per group and recompute the plan (#8). */
export const overrideKeepers = (
  runId: string,
  overrides: Record<string, string>,
): Promise<RunPreview> =>
  call<RunPreview>("override_keepers", { runId, overrides });

export const discardRun = (id: string): Promise<void> =>
  call<void>("discard_run", { runId: id }).then(() => undefined);

export const undoLast = (): Promise<BatchRecord> =>
  call<BatchRecord>("undo_last");

export const listHistory = (
  limit = 50,
): Promise<{ batches: BatchRecord[]; total: number }> =>
  call<{ batches: BatchRecord[]; total: number }>("list_history", { limit });

/** Binary thumbnail via IPC — returns an object URL for <img src>. */
export const thumbnailUrl = async (path: string, size = 256): Promise<string> => {
  const bytes = await invoke<number[]>("get_thumbnail", { path, size });
  return URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "image/jpeg" }));
};

export interface AppSettings {
  allowed_roots: string[];
  thumbnail_size: number;
  db_path: string;
}

/** Read-only runtime settings (allowed_roots, etc.) for the Settings tab (#18). */
export const getSettings = (): Promise<AppSettings> =>
  call<AppSettings>("get_settings");

// ---- Utilities (Rust commands land in M7; shapes kept for the UI) ---- //

export interface ConvertPreview {
  count: number;
  paths: string[];
}
export interface ConvertRunResult {
  source: string;
  jpg?: string;
  error?: string;
}
export interface ConvertRunSummary {
  converted: number;
  failed: number;
  results: ConvertRunResult[];
}
export interface EmptyDirsPreview {
  count: number;
  dirs: string[];
}
export interface HealthReport {
  scanned: number;
  zero_byte: string[];
  unreadable: string[];
}
export interface SanitizePreview {
  count: number;
  renames: { path: string; new_name: string }[];
}
export interface ScheduleConfig {
  enabled: boolean;
  interval_minutes: number;
  preset_name: string;
}

const m7 = (what: string): Promise<never> =>
  Promise.reject({ code: "not_ported", message: `${what} arrives with the M7 tools batch` });

export const convertPreview = (_sourceTree: string): Promise<ConvertPreview> => m7("convert_preview");
export const convertRun = (_paths: string[], _quality = 90): Promise<ConvertRunSummary> => m7("convert_run");
export const emptyDirsPreview = (_roots: string[]): Promise<EmptyDirsPreview> => m7("empty_dirs_preview");
export const emptyDirsRun = (_dirs: string[]): Promise<{ removed: number }> => m7("empty_dirs_run");
export const healthCheck = (_roots: string[]): Promise<HealthReport> => m7("health_check");
export const sanitizePreview = (
  _roots: string[],
  _style: "lowercase" | "title_case" | "spaces_to_underscores",
): Promise<SanitizePreview> => m7("sanitize_preview");
export const sanitizeRun = (
  _renames: { path: string; new_name: string }[],
): Promise<{ renamed: number; failed: number }> => m7("sanitize_run");
export const getSchedule = (): Promise<ScheduleConfig> => m7("get_schedule");
export const putSchedule = (_cfg: ScheduleConfig): Promise<ScheduleConfig> => m7("put_schedule");

export interface Preset {
  name: string;
  config: RunConfig;
}

export const listPresets = (): Promise<{ presets: Preset[] }> =>
  call<{ presets: Preset[] }>("list_presets");

export const savePreset = (name: string, config: RunConfig): Promise<void> =>
  call<void>("save_preset", { name, config });

export const deletePreset = (name: string): Promise<boolean> =>
  call<boolean>("delete_preset", { name });

export const runMaintenance = (
  keep = 25,
): Promise<{ pruned: number; db_size_bytes: number }> =>
  call<{ pruned: number; db_size_bytes: number }>("run_maintenance", { keep });

// ---- Resume (#9) ---- //

export interface ResumableCheckpoint {
  run_id: string;
  items: number;
  source_trees: string[];
}

export const listResumable = (): Promise<{ checkpoints: ResumableCheckpoint[] }> =>
  call<{ checkpoints: ResumableCheckpoint[] }>("list_resumable");

export const resumeRun = (runId: string): Promise<{ run_id: string; state: string }> =>
  call<{ run_id: string; state: string }>("resume_run", { runId });

export const discardCheckpoint = (runId: string): Promise<void> =>
  call<void>("discard_checkpoint", { runId }).then(() => undefined);

// ---- Tool sessions (FR-47/48) ------------------------------------------- //

export interface ToolResultsPage {
  total_groups: number;
  total_flats: number;
  groups: import("./types").DuplicateGroupPreview[];
  flats: { path: string; size_bytes: number; modified_date: number }[];
}

export type ToolId =
  | "duplicates"
  | "similar-images"
  | "similar-videos"
  | "same-music"
  | "empty-folders"
  | "empty-files"
  | "temporary-files"
  | "invalid-symlinks"
  | "broken-files"
  | "bad-extensions"
  | "bad-names"
  | "big-files";

export interface SessionParams {
  included_directories: string[];
  excluded_directories?: string[];
  reference_directories?: string[];
  minimal_file_size?: number;
  big_files_n?: number;
  sensitivity?: import("./types").RunConfig["sensitivity"];
}

export type SelectionRule =
  | "all"
  | "none"
  | "all-but-newest"
  | "all-but-oldest"
  | "all-but-largest"
  | "all-but-smallest"
  | "one-per-group";

export const toolScan = (
  tool: ToolId,
  params: SessionParams,
): Promise<{ ticket: string }> => call<{ ticket: string }>("tool_scan", { tool, params });

export const toolStop = (ticket: string): Promise<boolean> =>
  call<boolean>("tool_stop", { ticket });

export const toolResults = (
  ticket: string,
  offset = 0,
  limit = 500,
): Promise<ToolResultsPage> =>
  call<ToolResultsPage>("tool_results", { ticket, offset, limit });

export const toolSelectionApply = (
  ticket: string,
  rule: SelectionRule,
): Promise<number> => call<number>("tool_selection_apply", { ticket, rule });

export const toolToggleSelect = (ticket: string, path: string): Promise<number> =>
  call<number>("tool_toggle_select", { ticket, path });

export const toolActQuarantine = (ticket: string): Promise<BatchRecord> =>
  call<BatchRecord>("tool_act_quarantine", { ticket });

export const toolDiscard = (ticket: string): Promise<void> =>
  call<void>("tool_discard", { ticket }).then(() => undefined);

/** Subscribe to tool session state transitions. */
export const onToolState = (
  onEvent: (payload: { ticket: string; state: string; groups?: number; flats?: number }) => void,
): Promise<UnlistenFn> => listen<{ ticket: string; state: string }>("tool://state", (e) => onEvent(e.payload));
