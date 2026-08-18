// Typed IPC client for the native Rust backend (Tauri commands + events).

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
 * Stream live run progress over Tauri events (`run://progress`).
 * The backend emits a terminal `run://state` event (previewed /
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

/** Undo a specific executed batch (FR-35). */
export const undoBatch = (batchId: string): Promise<BatchRecord> =>
  call<BatchRecord>("undo_batch", { batchId });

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
  invalid_symlinks: string[];
  bad_extensions: { path: string; size_bytes: number }[];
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

export const convertPreview = (sourceTree: string): Promise<ConvertPreview> =>
  call<ConvertPreview>("convert_preview", { sourceTree });

export const convertRun = (
  paths: string[],
  quality = 90,
): Promise<OpStarted> => call<OpStarted>("convert_run", { paths, quality });

// ---- Converter suite (FR-41 addendum: png↔jpg, heic→jpg) ---------------- //

export type ConvertMode = "png-to-jpg" | "jpg-to-png" | "heic-to-jpg";

export const convertGenericPreview = (
  sourceTree: string,
  mode: ConvertMode,
): Promise<ConvertPreview> =>
  call<ConvertPreview>("convert_generic_preview", { sourceTree, mode });

export const convertGenericRun = (
  paths: string[],
  mode: ConvertMode,
  quality = 90,
  deleteOriginals = false,
): Promise<OpStarted> =>
  call<OpStarted>("convert_generic_run", { paths, mode, quality, deleteOriginals });

/** Await an op's summary via the op://done event (background ops). */
export const awaitOpDone = (
  opId: string,
): Promise<unknown> =>
  new Promise((resolve) => {
    void (async () => {
      const un = await listen<{ op_id: string; summary: unknown }>(
        "op://done",
        (e) => {
          if (e.payload.op_id === opId) {
            un();
            resolve(e.payload.summary);
          }
        },
      );
    })();
  });

export const emptyDirsPreview = (roots: string[]): Promise<EmptyDirsPreview> =>
  call<EmptyDirsPreview>("empty_dirs_preview", { roots });

export const emptyDirsRun = (dirs: string[]): Promise<{ removed: number }> =>
  call<{ removed: number }>("empty_dirs_run", { dirs });

/** Non-destructive EXIF strip: cleaned copies into outputDir (FR-52). */
export const exifRemove = (
  roots: string[],
  outputDir: string,
): Promise<OpStarted> => call<OpStarted>("exif_remove", { roots, outputDir });

export const healthCheck = (roots: string[]): Promise<HealthReport> =>
  call<HealthReport>("health_check", { roots });

export const sanitizePreview = (
  roots: string[],
  style: "lowercase" | "title_case" | "spaces_to_underscores",
): Promise<SanitizePreview> =>
  call<SanitizePreview>("sanitize_preview", { roots, style });

export const sanitizeRun = (
  renames: { path: string; new_name: string }[],
): Promise<OpStarted> => call<OpStarted>("sanitize_run", { renames });

export const getSchedule = (): Promise<ScheduleConfig> =>
  call<ScheduleConfig>("get_schedule");

export const putSchedule = (config: ScheduleConfig): Promise<ScheduleConfig> =>
  call<ScheduleConfig>("put_schedule", { config });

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
  allowed_extensions?: string[];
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

/** Subscribe to tool session state transitions. */
export const onToolState = (
  onEvent: (payload: { ticket: string; state: string; groups?: number; flats?: number }) => void,
): Promise<UnlistenFn> => listen<{ ticket: string; state: string }>("tool://state", (e) => onEvent(e.payload));

// ---- Background operations (convert / sanitize / exif) ------------------- //

export interface OpStarted {
  op_id: string;
  total?: number;
}

export const opCancel = (opId: string): Promise<boolean> =>
  call<boolean>("op_cancel", { opId });

/** Pause / resume a utility operation. Returns new paused state. */
export const opPause = (opId: string, paused: boolean): Promise<boolean | null> =>
  call<boolean | null>("op_pause", { opId, paused });

/** Pause / resume a tool scan session. */
export const toolPause = (ticket: string, paused: boolean): Promise<boolean | null> =>
  call<boolean | null>("tool_pause", { ticket, paused });

// ---- Renamer + MP3 tags -------------------------------------------------- //

export interface RenameOp {
  path: string;
  new_name: string;
  note?: string;
}

export interface RenameTags {
  title?: string;
  author?: string;
  edition?: string;
}

export const renamePreview = (
  roots: string[],
  pattern: string,
  extensions?: string[],
  tags?: Record<string, RenameTags>,
): Promise<{ count: number; renames: RenameOp[] }> =>
  call<{ count: number; renames: RenameOp[] }>("rename_preview", {
    roots,
    pattern,
    extensions,
    tags,
  });

export const renameRun = (renames: RenameOp[]): Promise<OpStarted> =>
  call<OpStarted>("rename_run", { renames });

export interface Mp3Tags {
  path: string;
  title?: string;
  artist?: string;
  album?: string;
  track?: number;
}

export const mp3List = (roots: string[]): Promise<{ count: number; files: Mp3Tags[] }> =>
  call<{ count: number; files: Mp3Tags[] }>("mp3_list", { roots });

export const mp3SetTags = (
  edits: { path: string; title?: string; artist?: string; album?: string }[],
): Promise<OpStarted> => call<OpStarted>("mp3_set_tags", { edits });

export interface OpProgress {
  op_id: string;
  label: string;
  current: number;
  total: number;
}

export interface ToolProgressEvent {
  op_id: string;
  label: string;
  stage: string;
  current: number;
  total: number | null;
  bytes: number;
  bytes_total: number;
}

/** Live progress for scan tools (tool://progress) and utility ops (op://progress). */
export const onProgress = (
  handlers: {
    onTool?: (p: ToolProgressEvent) => void;
    onOp?: (p: OpProgress) => void;
    onOpDone?: (payload: { op_id: string; summary: unknown }) => void;
  },
): Promise<() => void> => {
  return (async () => {
    const u1 = await listen<ToolProgressEvent>("tool://progress", (e) =>
      handlers.onTool?.(e.payload),
    );
    const u2 = await listen<OpProgress>("op://progress", (e) => handlers.onOp?.(e.payload));
    const u3 = await listen<{ op_id: string; summary: unknown }>("op://done", (e) =>
      handlers.onOpDone?.(e.payload),
    );
    return () => {
      u1();
      u2();
      u3();
    };
  })();
};
