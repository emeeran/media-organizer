import { useState } from "react";
import {
  awaitOpDone,
  emptyDirsPreview,
  emptyDirsRun,
  healthCheck,
  sanitizePreview,
  sanitizeRun,
  type HealthReport,
} from "../api";
import type { ApiError } from "../types";
import { basename } from "../format";

interface Props {
  defaultRoot: string;
  disabled?: boolean;
}


/** Organize-tab utilities: empty-folder cleanup (#1), library health check (#8),
 * filename sanitizer (#11). All preview-first; mutating actions confirm. */
export default function Tools({ defaultRoot, disabled = false }: Props) {
  const [root, setRoot] = useState(defaultRoot);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  // #1 state
  const [emptyDirs, setEmptyDirs] = useState<string[] | null>(null);
  const [removedCount, setRemovedCount] = useState<number | null>(null);
  // #8 state
  const [health, setHealth] = useState<HealthReport | null>(null);
  // #11 state
  const [style, setStyle] = useState<"lowercase" | "title_case" | "spaces_to_underscores">(
    "lowercase"
  );
  const [renames, setRenames] = useState<{ path: string; new_name: string }[] | null>(null);
  const [renamedCount, setRenamedCount] = useState<number | null>(null);
  const [confirmSanitize, setConfirmSanitize] = useState(false);

  const lock = busy || disabled || !root.trim();

  const run = async <T,>(fn: () => Promise<T>): Promise<T | null> => {
    setBusy(true);
    setErr(null);
    try {
      return await fn();
    } catch (e) {
      setErr((e as ApiError).message);
      return null;
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="tools-stack">
      {/* #1 empty-folder cleanup */}
      <div className="convert-tool">
        <div className="form-section-title">
          <span>Clean empty folders</span>
        </div>
        <input
          type="text"
          value={root}
          onChange={(e) => setRoot(e.target.value)}
          placeholder="Root folder"
          disabled={lock}
          aria-label="Cleanup root folder"
        />
        <div className="convert-actions">
          <button
            type="button"
            className="ghost"
            disabled={lock}
            onClick={async () => {
              setRemovedCount(null);
              const r = await run(() => emptyDirsPreview([root.trim()]));
              setEmptyDirs(r ? r.dirs : null);
            }}
          >
            Preview
          </button>
          {emptyDirs && emptyDirs.length > 0 && (
            <button
              type="button"
              className="danger"
              disabled={lock}
              onClick={async () => {
                const r = await run(() => emptyDirsRun(emptyDirs));
                setRemovedCount(r ? r.removed : null);
                setEmptyDirs(null);
              }}
            >
              Remove {emptyDirs.length}
            </button>
          )}
        </div>
        {emptyDirs && (
          <p className="rail-hint">
            {emptyDirs.length === 0
              ? "No empty folders found."
              : `${emptyDirs.length} empty folder${emptyDirs.length === 1 ? "" : "s"} (provably empty; rmdir-only).`}
          </p>
        )}
        {removedCount !== null && (
          <p className="rail-hint">
            Removed <b>{removedCount}</b> folder{removedCount === 1 ? "" : "s"}.
          </p>
        )}
      </div>

      {/* #8 health check */}
      <div className="convert-tool">
        <div className="form-section-title">
          <span>Library health check</span>
        </div>
        <div className="convert-actions">
          <button
            type="button"
            className="ghost"
            disabled={lock}
            onClick={async () => setHealth(await run(() => healthCheck([root.trim()])))}
          >
            {busy ? "Checking…" : "Check now"}
          </button>
        </div>
        {health && (
          <div className="rail-hint">
            <p>
              Scanned <b>{health.scanned}</b> · <b>{health.zero_byte.length}</b> zero-byte ·{" "}
              <b>{health.unreadable.length}</b> unreadable
            </p>
            {health.zero_byte.length + health.unreadable.length > 0 && (
              <details>
                <summary>show files</summary>
                <ul>
                  {[...health.zero_byte, ...health.unreadable].slice(0, 30).map((p) => (
                    <li key={p}>
                      <code>{basename(p)}</code>
                    </li>
                  ))}
                </ul>
              </details>
            )}
          </div>
        )}
      </div>

      {/* #11 sanitizer */}
      <div className="convert-tool">
        <div className="form-section-title">
          <span>Sanitize filenames</span>
        </div>
        <select
          value={style}
          onChange={(e) => setStyle(e.target.value as typeof style)}
          disabled={lock}
          aria-label="Sanitize style"
        >
          <option value="lowercase">lowercase everything</option>
          <option value="title_case">Title Case</option>
          <option value="spaces_to_underscores">spaces_to_underscores</option>
        </select>
        <div className="convert-actions">
          <button
            type="button"
            className="ghost"
            disabled={lock}
            onClick={async () => {
              setRenamedCount(null);
              const r = await run(() => sanitizePreview([root.trim()], style));
              setRenames(r ? r.renames : null);
            }}
          >
            Preview
          </button>
          {renames && renames.length > 0 && (
            <button
              type="button"
              className="danger"
              disabled={lock}
              onClick={() => setConfirmSanitize(true)}
            >
              Rename {renames.length}
            </button>
          )}
        </div>
        {renames && (
          <div className="rail-hint">
            {renames.length === 0 ? (
              <p>Nothing to change.</p>
            ) : (
              <>
                <p>
                  <b>{renames.length}</b> file{renames.length === 1 ? "" : "s"} would be renamed.
                </p>
                <details>
                  <summary>first 20</summary>
                  <ul>
                    {renames.slice(0, 20).map((r) => (
                      <li key={r.path}>
                        <code>{basename(r.path)}</code> → <code>{r.new_name}</code>
                      </li>
                    ))}
                  </ul>
                </details>
              </>
            )}
          </div>
        )}
        {renamedCount !== null && (
          <p className="rail-hint">
            Renamed <b>{renamedCount}</b> file{renamedCount === 1 ? "" : "s"}.
          </p>
        )}
      </div>

      {err && <div className="error">⚠ {err}</div>}

      {confirmSanitize && renames && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Confirm rename"
          onClick={() => setConfirmSanitize(false)}
        >
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <h3>Rename {renames.length} files?</h3>
            <p className="muted">
              Files are renamed in place (collision-safe). This <b>cannot be undone</b>.
            </p>
            <div className="modal-actions">
              <button className="ghost" onClick={() => setConfirmSanitize(false)}>
                Cancel
              </button>
              <button
                className="danger"
                onClick={async () => {
                  setConfirmSanitize(false);
                  const started = await run(() => sanitizeRun(renames));
                  const summary = (await awaitOpDone(
                    (started as { op_id: string }).op_id,
                  )) as { renamed?: number } | null;
                  setRenamedCount(summary?.renamed ?? null);
                  setRenames(null);
                }}
              >
                Rename
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
