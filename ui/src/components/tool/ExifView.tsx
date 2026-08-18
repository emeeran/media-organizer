// Exif Remover view (FR-52): non-destructive strip — cleaned copies into a
// user-chosen output folder; originals are never mutated. Uses the shared
// PathPanels config for included dirs.

import { useState } from "react";
import { awaitOpDone, exifRemove } from "../../api";
import type { ApiError } from "../../types";
import ToolPage from "./ToolPage";

export default function ExifView({
  included,
  disabled,
}: {
  included: string[];
  disabled?: boolean;
}) {
  const [outputDir, setOutputDir] = useState("");
  const [running, setRunning] = useState(false);
  const [written, setWritten] = useState<{ written: number; note?: string } | null>(null);
  const [err, setErr] = useState<string | null>(null);

  const start = async () => {
    if (included.length === 0 || !outputDir.trim() || running) return;
    setRunning(true);
    setErr(null);
    setWritten(null);
    try {
      const started = await exifRemove(included, outputDir.trim());
      const summary = (await awaitOpDone(started.op_id)) as {
        written?: number;
        error?: string;
        note?: string;
      };
      if (summary.error) {
        setErr(summary.error);
      } else {
        setWritten({ written: summary.written ?? 0, note: summary.note });
      }
    } catch (e) {
      setErr((e as ApiError).message);
    } finally {
      setRunning(false);
    }
  };

  return (
    <ToolPage
      title="Exif Remover"
      description="Non-destructive strip — cleaned JPEG copies into a chosen folder; originals untouched. Sources: Included Paths."
    >
      <div className="exif-config">
        <label className="filter-field">
          Output folder (cleaned copies land here)
          <input
            value={outputDir}
            placeholder="/path/to/clean-copies"
            onChange={(e) => setOutputDir(e.target.value)}
            disabled={running || disabled}
          />
        </label>
        <button
          className="primary"
          disabled={running || disabled || included.length === 0 || !outputDir.trim()}
          onClick={() => void start()}
        >
          {running ? "Stripping EXIF…" : "Strip EXIF (non-destructive)"}
        </button>
      </div>
      <p className="path-hint">
        Sources come from <b>Included Paths</b> below. Originals are never touched —
        cleaned JPEG copies are written to the output folder.
      </p>
      {err && <div className="error">⚠ {err}</div>}
      {written && (
        <div className="status">
          ✓ {written.written} cleaned copies written{written.note ? ` — ${written.note}` : ""}.
        </div>
      )}
    </ToolPage>
  );
}
