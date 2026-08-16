import { useState } from "react";
import { convertPreview, convertRun, awaitOpDone } from "../api";
import type { ApiError } from "../types";
import { basename } from "../format";

interface Props {
  defaultSource: string;
  disabled?: boolean;
}


/** PNG → JPG converter (Organize sidebar). Destructive: originals are deleted
 * after conversion — the confirm modal says so, and there is no undo. */
export default function Convert({ defaultSource, disabled = false }: Props) {
  const [source, setSource] = useState(defaultSource);
  const [previewPaths, setPreviewPaths] = useState<string[] | null>(null);
  const [loading, setLoading] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [running, setRunning] = useState(false);
  const [summary, setSummary] = useState<{
    converted: number;
    failed: number;
    results: { source: string; jpg?: string; error?: string }[];
  } | null>(null);
  const [err, setErr] = useState<string | null>(null);

  const doPreview = async () => {
    if (!source.trim() || loading || running) return;
    setLoading(true);
    setErr(null);
    setPreviewPaths(null);
    setSummary(null);
    try {
      const r = await convertPreview(source.trim());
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
      const started = await convertRun(previewPaths);
      const summary = (await awaitOpDone(started.op_id)) as {
        converted: number;
        failed: number;
        results: { source: string; jpg?: string; error?: string }[];
      };
      setSummary(summary);
      setPreviewPaths(null);
    } catch (e) {
      setErr((e as ApiError).message);
    } finally {
      setRunning(false);
    }
  };

  const lock = disabled || loading || running;

  return (
    <div className="convert-tool">
      <div className="form-section-title">
        <span>Convert PNG/HEIC → JPG</span>
      </div>
      <input
        type="text"
        value={source}
        onChange={(e) => setSource(e.target.value)}
        placeholder="Folder containing PNG/HEIC files"
        disabled={lock}
        aria-label="PNG source folder"
      />
      <div className="convert-actions">
        <button type="button" className="ghost" onClick={doPreview} disabled={lock || !source.trim()}>
          {loading ? "Listing…" : "Preview files"}
        </button>
        {previewPaths && previewPaths.length > 0 && (
          <button
            type="button"
            className="danger"
            onClick={() => setConfirming(true)}
            disabled={lock}
          >
            Convert {previewPaths.length}
          </button>
        )}
      </div>

      {previewPaths && (
        <div className="convert-preview">
          {previewPaths.length === 0 ? (
            <p className="rail-hint muted">No PNG/HEIC files found in that folder.</p>
          ) : (
            <>
              <p className="rail-hint">
                <b>{previewPaths.length}</b> file{previewPaths.length === 1 ? "" : "s"} found
              </p>
              <details>
                <summary>show first 20</summary>
                <ul>
                  {previewPaths.slice(0, 20).map((p) => (
                    <li key={p}>
                      <code>{basename(p)}</code>
                    </li>
                  ))}
                </ul>
              </details>
            </>
          )}
        </div>
      )}

      {summary && (
        <div className="convert-summary">
          <p>
            <b>{summary.converted}</b> converted · <b>{summary.failed}</b> failed
          </p>
          {summary.results.filter((r) => r.error).length > 0 && (
            <details>
              <summary>errors</summary>
              <ul>
                {summary.results
                  .filter((r) => r.error)
                  .map((r) => (
                    <li key={r.source}>
                      <code>{basename(r.source)}</code> — {r.error}
                    </li>
                  ))}
              </ul>
            </details>
          )}
        </div>
      )}

      {err && <div className="error">⚠ {err}</div>}

      {confirming && previewPaths && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Confirm conversion"
          onClick={() => setConfirming(false)}
        >
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <h3>Convert {previewPaths.length} → JPG?</h3>
            <p className="muted">
              Each JPG is written beside its original, then the <b>original is deleted</b>.
              This <b>cannot be undone</b>.
            </p>
            <div className="modal-actions">
              <button className="ghost" onClick={() => setConfirming(false)}>
                Cancel
              </button>
              <button className="danger" onClick={doConvert}>
                Convert &amp; delete originals
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
