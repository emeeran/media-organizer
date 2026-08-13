import { useState } from "react";
import type {
  DateGranularity,
  OrganizationMode,
  RetentionStrategy,
  RunConfig,
} from "../types";

interface Props {
  busy: boolean;
  onRun: (cfg: RunConfig) => void;
}

const STRATEGIES: RetentionStrategy[] = ["Original", "MostRecent", "Largest"];
const MODES: OrganizationMode[] = ["InPlace", "ByDate", "ByLocation"];
const GRANULARITIES: DateGranularity[] = ["month", "year", "day"];

/** Source-tree picker (one absolute path per line) + run options. Browsers
 * can't pick arbitrary folders portably, so paths are text inputs. */
export default function RunForm({ busy, onRun }: Props) {
  const [sourcesText, setSourcesText] = useState("");
  const [destinationRoot, setDestinationRoot] = useState("");
  const [strategy, setStrategy] = useState<RetentionStrategy>("Original");
  const [mode, setMode] = useState<OrganizationMode>("InPlace");
  const [granularity, setGranularity] = useState<DateGranularity>("month");
  const [includeRaw, setIncludeRaw] = useState(false);

  const sourceTrees = sourcesText
    .split("\n")
    .map((s) => s.trim())
    .filter((s) => s.length > 0);
  const canRun = sourceTrees.length > 0 && !busy;

  /** Clear both the source and destination fields. */
  const clearPaths = () => {
    setSourcesText("");
    setDestinationRoot("");
  };

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!canRun) return;
    onRun({
      source_trees: sourceTrees,
      destination_root: destinationRoot.trim() || undefined,
      retention_strategy: strategy,
      organization_mode: mode,
      date_granularity: granularity,
      include_raw: includeRaw,
    });
  };

  return (
    <form className="run-form" onSubmit={submit}>
      <label className="field grow">
        <span>Source trees (one absolute path per line)</span>
        <textarea
          value={sourcesText}
          onChange={(e) => setSourcesText(e.target.value)}
          placeholder={"/home/em/Pictures\n/media/em/LAP BAKUP/Kerala Family Tour 2025"}
          rows={3}
          disabled={busy}
          autoFocus
        />
      </label>
      <div className="form-row">
        <label className="field grow">
          <span>Destination root (optional — defaults to first source)</span>
          <input
            type="text"
            value={destinationRoot}
            onChange={(e) => setDestinationRoot(e.target.value)}
            placeholder="/media/em/LAP BAKUP/dedup-output"
            disabled={busy}
          />
        </label>
        <label className="field">
          <span>Keep</span>
          <select value={strategy} onChange={(e) => setStrategy(e.target.value as RetentionStrategy)} disabled={busy}>
            {STRATEGIES.map((s) => (
              <option key={s}>{s}</option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>Organize</span>
          <select value={mode} onChange={(e) => setMode(e.target.value as OrganizationMode)} disabled={busy}>
            {MODES.map((m) => (
              <option key={m}>{m}</option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>Granularity</span>
          <select
            value={granularity}
            onChange={(e) => setGranularity(e.target.value as DateGranularity)}
            disabled={busy || mode !== "ByDate"}
          >
            {GRANULARITIES.map((g) => (
              <option key={g}>{g}</option>
            ))}
          </select>
        </label>
        <label className="field checkbox">
          <input type="checkbox" checked={includeRaw} onChange={(e) => setIncludeRaw(e.target.checked)} disabled={busy} />
          <span>RAW</span>
        </label>
      </div>
      <div className="form-actions">
        <span className="src-count">
          {sourceTrees.length > 0 ? (
            <>
              <b>{sourceTrees.length}</b> source{sourceTrees.length > 1 ? "s" : ""}
            </>
          ) : (
            "No sources yet"
          )}
        </span>
        <button
          type="button"
          className="ghost"
          onClick={clearPaths}
          disabled={busy || (!sourcesText && !destinationRoot)}
          title="Clear source and destination fields"
        >
          Clear
        </button>
        <button type="submit" disabled={!canRun} title={canRun ? "" : "Enter at least one source path"}>
          {busy ? "Working…" : "Preview"}
        </button>
      </div>
    </form>
  );
}
