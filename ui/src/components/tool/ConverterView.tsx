// Converter suite (exclusive view): PNG→JPG, HEIC→JPG, JPG→PNG with the
// shared path-panel roots, preview→confirm flow, live progress + cancel.

import { useState } from "react";
import {
  awaitOpDone,
  convertGenericPreview,
  convertGenericRun,
  type ConvertMode,
} from "../../api";
import type { ApiError } from "../../types";
import ToolPage from "./ToolPage";

const MODES: { key: ConvertMode; label: string; hint: string }[] = [
  { key: "png-to-jpg", label: "PNG → JPG", hint: "lossy, smaller" },
  { key: "heic-to-jpg", label: "HEIC → JPG", hint: "via ffmpeg" },
  { key: "jpg-to-png", label: "JPG → PNG", hint: "lossless, larger" },
];

export default function ConverterView({
  included,
  disabled,
}: {
  included: string[];
  disabled?: boolean;
}) {
  const [mode, setMode] = useState<ConvertMode>("png-to-jpg");
  const [quality, setQuality] = useState(90);
  const [deleteOriginals, setDeleteOriginals] = useState(false);
  const [previewPaths, setPreviewPaths] = useState<string[] | null>(null);
  const [loading, setLoading] = useState(false);
  const [running, setRunning] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [summary, setSummary] = useState<{ converted: number; failed: number } | null>(null);
  const [err, setErr] = useState<string | null>(null);

  const root = included[0] ?? "";
  const busy = loading || running || disabled;

  const doPreview = async () => {
    if (!root.trim() || busy) return;
    setLoading(true);
    setErr(null);
    setPreviewPaths(null);
    setSummary(null);
    try {
      const r = await convertGenericPreview(root.trim(), mode);
      setPreviewPaths(r.paths);
    } catch (e) {
      setErr((e as ApiError).message);
    } finally {
      setLoading(false);
    }
  };

  const doConvert = async () => {
    if (!previewPaths || previewPaths.length === 0 || running) return;
    setConfirming(false);
    setRunning(true);
    setErr(null);
    try {
      const started = await convertGenericRun(previewPaths, mode, quality, deleteOriginals);
      const s = (await awaitOpDone(started.op_id)) as {
        converted?: number;
        failed?: number;
        error?: string;
      };
      if (s.error) setErr(s.error);
      else setSummary({ converted: s.converted ?? 0, failed: s.failed ?? 0 });
    } catch (e) {
      setErr((e as ApiError).message);
    } finally {
      setRunning(false);
    }
  };

  return (
    <ToolPage
      title="Converter"
      description="Re-encode images between PNG, JPG and HEIC. Sources: Included Paths (first entry, recursive)."
    >
      <div className="mode-seg" role="radiogroup" aria-label="conversion mode">
        {MODES.map((m) => (
          <button
            key={m.key}
            type="button"
            className={"mode-btn" + (mode === m.key ? " active" : "")}
            onClick={() => {
              setMode(m.key);
              setPreviewPaths(null);
              setSummary(null);
            }}
            disabled={busy}
            aria-pressed={mode === m.key}
            title={m.hint}
          >
            {m.label}
          </button>
        ))}
      </div>

      <div className="converter-controls">
        <label className="filter-field">
          Quality {mode === "jpg-to-png" ? "(unused for PNG)" : `(${quality})`}
          <input
            type="range"
            min={1}
            max={100}
            value={quality}
            disabled={busy || mode === "jpg-to-png"}
            onChange={(e) => setQuality(Number(e.target.value))}
          />
        </label>
        <label className="filter-field checkbox">
          <input
            type="checkbox"
            checked={deleteOriginals}
            disabled={busy}
            onChange={(e) => setDeleteOriginals(e.target.checked)}
          />
          Delete originals after verify
        </label>
        <button
          className="primary"
          disabled={busy || !root.trim()}
          onClick={() => void doPreview()}
        >
          {loading ? "Scanning…" : `Preview ${MODES.find((m) => m.key === mode)?.label}`}
        </button>
        {previewPaths && previewPaths.length > 0 && (
          <button
            className="danger"
            disabled={busy}
            onClick={() => setConfirming(true)}
          >
            Convert {previewPaths.length} file{previewPaths.length === 1 ? "" : "s"}
          </button>
        )}
      </div>

      <p className="path-hint">
        Sources come from <b>Included Paths</b> below (first entry, recursive).
      </p>
      {err && <div className="error">⚠ {err}</div>}
      {summary && (
        <div className="status">
          ✓ {summary.converted} converted{summary.failed > 0 ? `, ${summary.failed} failed` : ""}.
        </div>
      )}

      {previewPaths && (
        <div className="results-table converter-list">
          <div className="kt-head">
            <span className="kt-col kt-col--sel">Sel</span>
            <span className="kt-col kt-col--size">Size</span>
            <span className="kt-col kt-col--name">File Name</span>
            <span className="kt-col kt-col--path">Path</span>
            <span className="kt-col kt-col--date">Modification Date</span>
          </div>
          <div className="converter-rows">
            {previewPaths.slice(0, 500).map((p) => {
              const i = p.lastIndexOf("/");
              return (
                <div className="kt-row" key={p}>
                  <span className="kt-col kt-col--sel">
                    <input type="checkbox" defaultChecked disabled />
                  </span>
                  <span className="kt-col kt-col--size">—</span>
                  <span className="kt-col kt-col--name">{p.slice(i + 1)}</span>
                  <span className="kt-col kt-col--path">{i > 0 ? p.slice(0, i) : "/"}</span>
                  <span className="kt-col kt-col--date">—</span>
                </div>
              );
            })}
            {previewPaths.length > 500 && (
              <div className="converter-more muted">
                … and {previewPaths.length - 500} more
              </div>
            )}
          </div>
        </div>
      )}

      {confirming && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Confirm conversion"
          onClick={() => setConfirming(false)}
        >
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <h3>
              Convert {previewPaths?.length} file{previewPaths?.length === 1 ? "" : "s"}?
            </h3>
            <p className="muted">
              {MODES.find((m) => m.key === mode)?.label}
              {deleteOriginals
                ? " — originals are DELETED after each verified write (no undo)."
                : " — originals are kept; siblings gain the new extension."}
            </p>
            <div className="modal-actions">
              <button className="ghost" onClick={() => setConfirming(false)}>
                Cancel
              </button>
              <button className="primary" onClick={() => void doConvert()}>
                Convert
              </button>
            </div>
          </div>
        </div>
      )}
    </ToolPage>
  );
}
