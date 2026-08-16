import type { RunConfig } from "../types";

interface Props {
  config: RunConfig;
  onPatch: (p: Partial<RunConfig>) => void;
  configLocked: boolean;
}

const MODES: NonNullable<RunConfig["organization_mode"]>[] = [
  "InPlace",
  "ByDate",
  "ByLocation",
  "ByExtension",
];
const GRANULARITIES: NonNullable<RunConfig["date_granularity"]>[] = ["month", "year", "day"];
const RENAMES: NonNullable<RunConfig["rename_scheme"]>[] = ["None", "Location", "Custom", "Date"];
const RENAME_LABELS: Record<string, string> = {
  None: "Keep original names",
  Location: "By location",
  Custom: "Custom name",
  Date: "By date taken",
};

/** File-organization controls (Organize tab): destination, organize mode,
 * granularity. No Scan button — these configure where the scanned plan moves
 * files. Controlled by the lifted RunConfig; locked while a run is active. */
export default function OrganizeForm({ config, onPatch, configLocked }: Props) {
  const byDate = config.organization_mode === "ByDate";
  const renameScheme = config.rename_scheme ?? "None";

  return (
    <form className="run-form" onSubmit={(e) => e.preventDefault()}>
      <div className="form-section">
        <div className="form-section-title">
          <span>Destination</span>
        </div>
        <input
          type="text"
          value={config.destination_root ?? ""}
          onChange={(e) => onPatch({ destination_root: e.target.value.trim() || undefined })}
          placeholder="Optional — defaults to first source"
          disabled={configLocked}
          aria-label="Destination root"
        />
      </div>

      <div className="form-section">
        <div className="form-section-title">
          <span>Organization</span>
        </div>
        <label className="field">
          <span>Organize</span>
          <select
            value={config.organization_mode ?? "InPlace"}
            onChange={(e) =>
              onPatch({ organization_mode: e.target.value as RunConfig["organization_mode"] })
            }
            disabled={configLocked}
          >
            {MODES.map((m) => (
              <option key={m}>{m}</option>
            ))}
          </select>
        </label>
        <label className={"field" + (byDate ? "" : " hidden")}>
          <span>Granularity</span>
          <select
            value={config.date_granularity ?? "month"}
            onChange={(e) =>
              onPatch({ date_granularity: e.target.value as RunConfig["date_granularity"] })
            }
            disabled={configLocked || !byDate}
          >
            {GRANULARITIES.map((g) => (
              <option key={g}>{g}</option>
            ))}
          </select>
        </label>
      </div>

      <div className="form-section">
        <div className="form-section-title">
          <span>Rename</span>
        </div>
        <label className="field">
          <span>Scheme</span>
          <select
            value={renameScheme}
            onChange={(e) =>
              onPatch({ rename_scheme: e.target.value as RunConfig["rename_scheme"] })
            }
            disabled={configLocked}
          >
            {RENAMES.map((r) => (
              <option key={r} value={r}>
                {RENAME_LABELS[r]}
              </option>
            ))}
          </select>
        </label>
        {renameScheme === "Custom" && (
          <input
            type="text"
            value={config.rename_custom_name ?? ""}
            onChange={(e) => onPatch({ rename_custom_name: e.target.value || undefined })}
            placeholder="Base name, e.g. Trip"
            disabled={configLocked}
            aria-label="Custom rename base name"
          />
        )}
      </div>

      {configLocked ? (
        <p className="rail-hint muted">Settings locked while a run is active — start a New run to change them.</p>
      ) : (
        <p className="rail-hint muted">Applies on the next <b>Scan</b> (Duplicates tab).</p>
      )}
    </form>
  );
}
