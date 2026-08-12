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

const base = "";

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

export const createRun = (cfg: RunConfig): Promise<RunCreated> =>
  fetch(base + "/runs", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(cfg),
  }).then(asJson<RunCreated>);

export const getRun = (id: string): Promise<RunPreview | ProgressPayload> =>
  fetch(base + `/runs/${encodeURIComponent(id)}`).then(asJson<RunPreview | ProgressPayload>);

export const confirmRun = (id: string): Promise<BatchRecord> =>
  fetch(base + `/runs/${encodeURIComponent(id)}/confirm`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: "{}",
  }).then(asJson<BatchRecord>);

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
