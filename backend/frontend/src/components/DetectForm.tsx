import type { RunConfig } from "../types";

interface Props {
  config: RunConfig;
  onPatch: (p: Partial<RunConfig>) => void;
  onScan: () => void;
  busy: boolean;
  configLocked: boolean;
}

const STRATEGIES: NonNullable<RunConfig["retention_strategy"]>[] = ["Original", "MostRecent", "Largest"];
const SENSITIVITIES: NonNullable<RunConfig["sensitivity"]>[] = ["Balanced-Strict", "Balanced", "Balanced-Loose"];
const SENSITIVITY_LABELS: Record<string, string> = {
  "Balanced-Strict": "Strict",
  Balanced: "Balanced",
  "Balanced-Loose": "Loose",
};
const SENSITIVITY_HINTS: Record<string, string> = {
  "Balanced-Strict": "Only near-identical pairs group (fewest groups).",
  Balanced: "The calibrated default.",
  "Balanced-Loose": "Also catches re-saves/edits (more groups).",
};
const RUN_MODES: NonNullable<RunConfig["run_mode"]>[] = ["Dedupe", "Organize", "Dedupe+Organize"];
const RUN_MODE_LABELS: Record<string, string> = {
  Dedupe: "Dedupe only",
  Organize: "Organize only",
  "Dedupe+Organize": "Both",
};

/** Duplicate-detection controls (Duplicates tab): run mode, sources, keeper
 * strategy, RAW, and the Scan action. All fields are controlled by the lifted
 * RunConfig. */
export default function DetectForm({ config, onPatch, onScan, busy, configLocked }: Props) {
  const canRun = config.source_trees.length > 0 && !busy && !configLocked;
  const disabled = busy || configLocked;
  const organizeOnly = (config.run_mode ?? "Dedupe+Organize") === "Organize";

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!canRun) return;
    onScan();
  };

  return (
    <form className="run-form" onSubmit={submit}>
      <div className="form-section">
        <div className="form-section-title">
          <span>Run mode</span>
        </div>
        <div className="mode-seg" role="radiogroup" aria-label="Run mode">
          {RUN_MODES.map((m) => (
            <button
              key={m}
              type="button"
              className={"mode-btn" + ((config.run_mode ?? "Dedupe+Organize") === m ? " active" : "")}
              onClick={() => onPatch({ run_mode: m })}
              disabled={disabled}
              aria-pressed={(config.run_mode ?? "Dedupe+Organize") === m}
              title={RUN_MODE_LABELS[m]}
            >
              {RUN_MODE_LABELS[m]}
            </button>
          ))}
        </div>
        {organizeOnly && (
          <p className="rail-hint muted">
            Duplicate detection is <b>skipped</b> — every file is organized per the Organize tab.
          </p>
        )}
      </div>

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
          {organizeOnly && (
            <p className="rail-hint muted">Not used — no duplicates are detected in Organize-only mode.</p>
          )}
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
        <div className="field">
          <span>Sensitivity</span>
          <div className="mode-seg" role="radiogroup" aria-label="Sensitivity">
            {SENSITIVITIES.map((sv) => (
              <button
                key={sv}
                type="button"
                className={"mode-btn" + ((config.sensitivity ?? "Balanced") === sv ? " active" : "")}
                onClick={() => onPatch({ sensitivity: sv })}
                disabled={disabled || organizeOnly}
                aria-pressed={(config.sensitivity ?? "Balanced") === sv}
              >
                {SENSITIVITY_LABELS[sv]}
              </button>
            ))}
          </div>
          <p className="rail-hint muted">
            {organizeOnly
              ? "Not used in Organize-only mode."
              : SENSITIVITY_HINTS[config.sensitivity ?? "Balanced"]}
          </p>
        </div>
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
