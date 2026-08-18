// Clean-tools suite (exclusive view): empty-dirs cleanup, library health
// check, filename sanitizer — promoted out of the Organize popover. All
// preview-first; mutating actions confirm (same contracts as Tools.tsx).

import { useState } from "react";
import {
  awaitOpDone,
  emptyDirsPreview,
  emptyDirsRun,
  healthCheck,
  sanitizePreview,
  sanitizeRun,
  type HealthReport,
} from "../../api";
import type { ApiError } from "../../types";
import ToolPage from "./ToolPage";

type Tab = "empty-dirs" | "health" | "sanitizer";

const TABS: { key: Tab; label: string }[] = [
  { key: "empty-dirs", label: "Empty Dirs" },
  { key: "health", label: "Health Check" },
  { key: "sanitizer", label: "Sanitizer" },
];

const STYLES = ["lowercase", "title_case", "spaces_to_underscores"] as const;

export default function CleanToolsView({
  included,
  disabled,
}: {
  included: string[];
  disabled?: boolean;
}) {
  const [tab, setTab] = useState<Tab>("empty-dirs");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const roots = included.length > 0 ? included : [];

  // empty-dirs
  const [dirs, setDirs] = useState<string[] | null>(null);
  const [confirmDirs, setConfirmDirs] = useState(false);
  const [removed, setRemoved] = useState<number | null>(null);

  // health
  const [health, setHealth] = useState<HealthReport | null>(null);

  // sanitizer
  const [style, setStyle] = useState<(typeof STYLES)[number]>("lowercase");
  const [renames, setRenames] = useState<{ path: string; new_name: string }[] | null>(null);
  const [confirmSan, setConfirmSan] = useState(false);

  const lock = busy || disabled || roots.length === 0;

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
    <ToolPage
      title="Clean Tools"
      description="Empty-folder cleanup, library health check and filename sanitizer. Sources: Included Paths."
    >
      <div className="mode-seg" role="radiogroup" aria-label="clean tool">
        {TABS.map((t) => (
          <button
            key={t.key}
            type="button"
            className={"mode-btn" + (tab === t.key ? " active" : "")}
            onClick={() => setTab(t.key)}
            disabled={busy}
            aria-pressed={tab === t.key}
          >
            {t.label}
          </button>
        ))}
      </div>

      {roots.length === 0 && (
        <p className="path-hint">Add folders in <b>Included Paths</b> below first.</p>
      )}
      {err && <div className="error">⚠ {err}</div>}

      {tab === "empty-dirs" && (
        <section className="tool-section">
          <div className="tool-row">
            <button
              className="ghost"
              disabled={lock}
              onClick={() =>
                void run(async () => {
                  const r = await emptyDirsPreview(roots);
                  setDirs(r.dirs);
                  setRemoved(null);
                })
              }
            >
              Preview empty folders
            </button>
            {dirs && dirs.length > 0 && (
              <button className="danger" disabled={lock} onClick={() => setConfirmDirs(true)}>
                Delete {dirs.length} folder{dirs.length === 1 ? "" : "s"}
              </button>
            )}
          </div>
          {removed !== null && <div className="status">✓ Removed {removed} folders.</div>}
          {dirs && (
            <ul className="plain-list">
              {dirs.map((d) => (
                <li key={d}>
                  <code>{d}</code>
                </li>
              ))}
              {dirs.length === 0 && <li className="muted">None found.</li>}
            </ul>
          )}
        </section>
      )}

      {tab === "health" && (
        <section className="tool-section">
          <div className="tool-row">
            <button
              className="ghost"
              disabled={lock}
              onClick={() =>
                void run(async () => {
                  setHealth(await healthCheck(roots));
                })
              }
            >
              Run health check
            </button>
          </div>
          {health && (
            <div className="health-grid">
              <div>
                <b>{health.scanned}</b> scanned
              </div>
              <div>
                <b>{health.zero_byte.length}</b> zero-byte
              </div>
              <div>
                <b>{health.unreadable.length}</b> unreadable
              </div>
              <div>
                <b>{health.invalid_symlinks.length}</b> invalid symlinks
              </div>
              <div>
                <b>{health.bad_extensions.length}</b> bad extensions
              </div>
              <pre className="health-detail">
                {JSON.stringify(
                  {
                    zero_byte: health.zero_byte.slice(0, 20),
                    unreadable: health.unreadable.slice(0, 20),
                    invalid_symlinks: health.invalid_symlinks.slice(0, 20),
                    bad_extensions: health.bad_extensions.slice(0, 20),
                  },
                  null,
                  2
                )}
              </pre>
            </div>
          )}
        </section>
      )}

      {tab === "sanitizer" && (
        <section className="tool-section">
          <div className="tool-row">
            <select
              value={style}
              disabled={lock}
              onChange={(e) => setStyle(e.target.value as (typeof STYLES)[number])}
            >
              {STYLES.map((s) => (
                <option key={s} value={s}>
                  {s.replaceAll("_", " ")}
                </option>
              ))}
            </select>
            <button
              className="ghost"
              disabled={lock}
              onClick={() =>
                void run(async () => {
                  const r = await sanitizePreview(roots, style);
                  setRenames(r.renames);
                })
              }
            >
              Preview renames
            </button>
            {renames && renames.length > 0 && (
              <button className="danger" disabled={lock} onClick={() => setConfirmSan(true)}>
                Rename {renames.length} file{renames.length === 1 ? "" : "s"}
              </button>
            )}
          </div>
          {renames && (
            <ul className="plain-list">
              {renames.slice(0, 200).map((r) => (
                <li key={r.path}>
                  <code>{r.path}</code> → <b>{r.new_name}</b>
                </li>
              ))}
              {renames.length === 0 && <li className="muted">Nothing to rename.</li>}
            </ul>
          )}
        </section>
      )}

      {confirmDirs && dirs && (
        <div className="modal-backdrop" role="dialog" aria-modal="true" onClick={() => setConfirmDirs(false)}>
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <h3>Delete {dirs.length} empty folders?</h3>
            <p className="muted">Only truly empty directories are removed.</p>
            <div className="modal-actions">
              <button className="ghost" onClick={() => setConfirmDirs(false)}>Cancel</button>
              <button
                className="danger"
                onClick={() =>
                  void run(async () => {
                    setConfirmDirs(false);
                    const r = await emptyDirsRun(dirs);
                    setRemoved(r.removed);
                    setDirs(null);
                  })
                }
              >
                Delete
              </button>
            </div>
          </div>
        </div>
      )}

      {confirmSan && renames && (
        <div className="modal-backdrop" role="dialog" aria-modal="true" onClick={() => setConfirmSan(false)}>
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <h3>Rename {renames.length} files?</h3>
            <p className="muted">In-place same-directory renames; re-run with the inverse style to undo.</p>
            <div className="modal-actions">
              <button className="ghost" onClick={() => setConfirmSan(false)}>Cancel</button>
              <button
                className="primary"
                onClick={() =>
                  void run(async () => {
                    setConfirmSan(false);
                    const started = await sanitizeRun(renames);
                    await awaitOpDone(started.op_id);
                    setRenames(null);
                  })
                }
              >
                Rename
              </button>
            </div>
          </div>
        </div>
      )}
    </ToolPage>
  );
}
