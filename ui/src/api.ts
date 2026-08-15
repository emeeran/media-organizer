// Typed fetch client for the media-organizer API. Same-origin in production
// (FastAPI serves the SPA); in dev the Vite proxy forwards these paths to :8000.

import type {
  ApiError,
  BatchRecord,
  ProgressPayload,
  RunConfig,
  RunCreated,
  RunPreview,
} from "./types";

// Same-origin in web dev (Vite proxy). In the Tauri desktop build this is set
// to the loopback sidecar URL (http://127.0.0.1:8765) at build time.
const base = import.meta.env.VITE_API_BASE ?? "";

async function asJson<T>(res: Response): Promise<T> {
  if (!res.ok) {
    let err: ApiError;
    try {
      err = (await res.json()) as ApiError;
    } catch {
      err = { code: `http_${res.status}`, message: res.statusText || "request failed" };
    }
    throw err;
  }
  return (await res.json()) as T;
}

export const isBackendReady = (): Promise<boolean> =>
  fetch(base + "/health")
    .then((r) => r.ok)
    .catch(() => false);

export const createRun = (cfg: RunConfig): Promise<RunCreated> =>
  fetch(base + "/runs", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(cfg),
  }).then(asJson<RunCreated>);

export const getRun = (id: string): Promise<RunPreview | ProgressPayload> =>
  fetch(base + `/runs/${encodeURIComponent(id)}`).then(asJson<RunPreview | ProgressPayload>);

/**
 * Stream live run progress over SSE (GET /runs/{id}/events) instead of polling.
 * Progress events arrive as `data:` messages; the server sends a terminal
 * `end` event (then closes) when the run reaches a terminal state — at which
 * point the caller should fetch the final RunPreview once via getRun().
 */
export const streamRun = (
  id: string,
  onProgress: (p: ProgressPayload) => void,
  onDone: () => void,
): EventSource => {
  const es = new EventSource(base + `/runs/${encodeURIComponent(id)}/events`);
  es.onmessage = (e) => {
    try {
      onProgress(JSON.parse(e.data) as ProgressPayload);
    } catch {
      /* ignore malformed keepalive/ping lines */
    }
  };
  es.addEventListener("end", () => {
    es.close();
    onDone();
  });
  es.onerror = () => {
    // Only treat a truly-closed stream as terminal; transient blips reconnect.
    if (es.readyState === EventSource.CLOSED) {
      es.close();
      onDone();
    }
  };
  return es;
};

export const confirmRun = (id: string): Promise<BatchRecord> =>
  fetch(base + `/runs/${encodeURIComponent(id)}/confirm`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: "{}",
  }).then(asJson<BatchRecord>);

/** Override the auto-chosen keeper per group and recompute the plan (#8). */
export const overrideKeepers = (
  runId: string,
  overrides: Record<string, string>,
): Promise<RunPreview> =>
  fetch(base + `/runs/${encodeURIComponent(runId)}/keepers`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ overrides }),
  }).then(asJson<RunPreview>);

export const discardRun = (id: string): Promise<void> =>
  fetch(base + `/runs/${encodeURIComponent(id)}`, { method: "DELETE" }).then(() => undefined);

export const undoLast = (): Promise<BatchRecord> =>
  fetch(base + "/undo/last", { method: "POST" }).then(asJson<BatchRecord>);

export const listHistory = (
  limit = 50,
): Promise<{ batches: BatchRecord[]; total: number }> =>
  fetch(base + `/history?limit=${limit}`).then(
    asJson<{ batches: BatchRecord[]; total: number }>,
  );

export const thumbUrl = (path: string, size = 256): string =>
  base + `/media/thumb?path=${encodeURIComponent(path)}&size=${size}`;

export interface AppSettings {
  allowed_roots: string[];
  thumbnail_size: number;
  history_db_path: string;
}

/** Read-only runtime settings (allowed_roots, etc.) for the Settings tab (#18). */
export const getSettings = (): Promise<AppSettings> =>
  fetch(base + "/settings").then(asJson<AppSettings>);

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

/** List convertible PNGs under a folder (recursive; no side effects). */
export const convertPreview = (sourceTree: string): Promise<ConvertPreview> =>
  fetch(base + "/convert/preview", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ source_tree: sourceTree }),
  }).then(asJson<ConvertPreview>);

/** Convert PNGs to JPGs and DELETE the originals (destructive, not undoable). */
export const convertRun = (paths: string[], quality = 90): Promise<ConvertRunSummary> =>
  fetch(base + "/convert/run", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ paths, quality }),
  }).then(asJson<ConvertRunSummary>);

// ---- Utilities batch (#1 cleanup, #8 health, #11 sanitize) ---- //

export interface EmptyDirsPreview {
  count: number;
  dirs: string[];
}

export const emptyDirsPreview = (roots: string[]): Promise<EmptyDirsPreview> =>
  fetch(base + "/cleanup/empty-dirs/preview", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ roots }),
  }).then(asJson<EmptyDirsPreview>);

export const emptyDirsRun = (dirs: string[]): Promise<{ removed: number }> =>
  fetch(base + "/cleanup/empty-dirs/run", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ dirs }),
  }).then(asJson<{ removed: number }>);

export interface HealthReport {
  scanned: number;
  zero_byte: string[];
  unreadable: string[];
}

export const healthCheck = (roots: string[]): Promise<HealthReport> =>
  fetch(base + "/utilities/health-check", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ roots }),
  }).then(asJson<HealthReport>);

export interface SanitizePreview {
  count: number;
  renames: { path: string; new_name: string }[];
}

export const sanitizePreview = (
  roots: string[],
  style: "lowercase" | "title_case" | "spaces_to_underscores"
): Promise<SanitizePreview> =>
  fetch(base + "/sanitize/preview", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ roots, style }),
  }).then(asJson<SanitizePreview>);

export const sanitizeRun = (
  renames: { path: string; new_name: string }[]
): Promise<{ renamed: number; failed: number }> =>
  fetch(base + "/sanitize/run", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ renames }),
  }).then(asJson<{ renamed: number; failed: number }>);

// ---- Presets (#5) / Maintenance (#6) / Schedule (#12) ---- //

export interface Preset {
  name: string;
  config: RunConfig;
}

export const listPresets = (): Promise<{ presets: Preset[] }> =>
  fetch(base + "/presets").then(asJson<{ presets: Preset[] }>);

export const savePreset = (name: string, config: RunConfig): Promise<{ saved: string }> =>
  fetch(base + `/presets/${encodeURIComponent(name)}`, {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ config }),
  }).then(asJson<{ saved: string }>);

export const deletePreset = (name: string): Promise<{ deleted: string }> =>
  fetch(base + `/presets/${encodeURIComponent(name)}`, { method: "DELETE" }).then(
    asJson<{ deleted: string }>
  );

export const runMaintenance = (
  action: "vacuum" | "prune",
  keep = 25
): Promise<{ pruned?: number; bytes_before: number; bytes_after: number }> =>
  fetch(base + "/maintenance", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ action, keep }),
  }).then(asJson<{ pruned?: number; bytes_before: number; bytes_after: number }>);

export interface ScheduleConfig {
  enabled: boolean;
  interval_minutes: number;
  preset_name: string;
}

export const getSchedule = (): Promise<ScheduleConfig> =>
  fetch(base + "/schedule").then(asJson<ScheduleConfig>);

export const putSchedule = (cfg: ScheduleConfig): Promise<ScheduleConfig> =>
  fetch(base + "/schedule", {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(cfg),
  }).then(asJson<ScheduleConfig>);

// ---- Resume (#9) ---- //

export interface ResumableCheckpoint {
  run_id: string;
  items: number;
  source_trees: string[];
}

export const listResumable = (): Promise<{ checkpoints: ResumableCheckpoint[] }> =>
  fetch(base + "/runs/resumable").then(asJson<{ checkpoints: ResumableCheckpoint[] }>);

export const resumeRun = (runId: string): Promise<{ run_id: string; state: string }> =>
  fetch(base + `/runs/${encodeURIComponent(runId)}/resume`, { method: "POST" }).then(
    asJson<{ run_id: string; state: string }>
  );

export const discardCheckpoint = (runId: string): Promise<void> =>
  fetch(base + `/runs/${encodeURIComponent(runId)}/checkpoint`, { method: "DELETE" }).then(
    () => undefined
  );
