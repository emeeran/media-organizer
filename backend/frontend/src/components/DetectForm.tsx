import type { RunConfig } from "../types";

interface Props {
  config: RunConfig;
  onPatch: (p: Partial<RunConfig>) => void;
  onScan: () => void;
  busy: boolean;
  configLocked: boolean;
}

const STRATEGIES: NonNullable<RunConfig["retention_strategy"]>[] = ["Original", "MostRecent", "Largest"];

/** Duplicate-detection controls (Duplicates tab): sources, keeper strategy,
 * RAW, and the Scan action. All fields are controlled by the lifted RunConfig. */
export default function DetectForm({ config, onPatch, onScan, busy, configLocked }: Props) {
  const canRun = config.source_trees.length > 0 && !busy && !configLocked;
  const disabled = busy || configLocked;

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!canRun) return;
    onScan();
  };

  return (
    <form className="run-form" onSubmit={submit}>
      <div className="form-section">
        <div className="form-section-title">
          <span>Sources</span>
          <span className={"src-count" + (config.source_trees.length ? "" : " off")}>
            {config.source_trees.length > 0 ? `${config.source_trees.length} added` : "none yet"}
          </span>
        </div>
        <textarea
          value={config.source_trees.join("\n")}
          onChange={(e) =>
            onPatch({
              source_trees: e.target.value
                .split("\n")
                .map((s) => s.trim())
                .filter((s) => s.length > 0),
            })
          }
          placeholder={"/home/em/Pictures\n/media/em/LAP BAKUP/Kerala Family Tour 2025"}
          rows={4}
          disabled={disabled}
          autoFocus
          aria-label="Source trees, one absolute path per line"
        />
      </div>

      <div className="form-section">
        <div className="form-section-title">
          <span>Keeper strategy</span>
        </div>
        <label className="field">
          <span>Keep</span>
          <select
            value={config.retention_strategy ?? "Original"}
            onChange={(e) =>
              onPatch({ retention_strategy: e.target.value as RunConfig["retention_strategy"] })
            }
            disabled={disabled}
          >
            {STRATEGIES.map((s) => (
              <option key={s}>{s}</option>
            ))}
          </select>
        </label>
        <label className="field checkbox">
          <input
            type="checkbox"
            checked={config.include_raw ?? false}
            onChange={(e) => onPatch({ include_raw: e.target.checked })}
            disabled={disabled}
          />
          <span>Include RAW files</span>
        </label>
      </div>

      <div className="form-actions">
        <button
          type="submit"
          className="primary"
          disabled={!canRun}
          title={canRun ? "" : "Enter at least one source path"}
        >
          {busy ? "Scanning…" : "Scan"}
        </button>
      </div>

      {configLocked && (
        <p className="rail-hint muted">Settings locked while a run is active — start a New run to change them.</p>
      )}
    </form>
  );
}
