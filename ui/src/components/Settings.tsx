import { useEffect, useState } from "react";
import {
  deletePreset,
  getSchedule,
  getSettings,
  listPresets,
  putSchedule,
  runMaintenance,
  savePreset,
  type AppSettings,
  type Preset,
  type ScheduleConfig,
} from "../api";
import type { ApiError, RunConfig } from "../types";
import About from "./About";

type Theme = "light" | "dark" | "sepia";

interface Props {
  theme: Theme;
  onTheme: (t: Theme) => void;
  /** Current run config — used by preset save/apply. */
  config: RunConfig;
  onApplyConfig: (patch: Partial<RunConfig>) => void;
}

/** Settings tab: appearance, live app info, presets (#5), maintenance (#6),
 * scheduled scans (#12), and the About/dedication section (items 6/7). */
export default function Settings({ theme, onTheme, config, onApplyConfig }: Props) {
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [presets, setPresets] = useState<Preset[]>([]);
  const [presetName, setPresetName] = useState("");
  const [selectedPreset, setSelectedPreset] = useState("");
  const [schedule, setSchedule] = useState<ScheduleConfig | null>(null);
  const [maintMsg, setMaintMsg] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const loadAll = () => {
    getSettings().then(setSettings).catch(() => {});
    listPresets()
      .then((r) => setPresets(r.presets))
      .catch(() => {});
    getSchedule().then(setSchedule).catch(() => {});
  };
  useEffect(loadAll, []);

  const act = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    setErr(null);
    try {
      await fn();
    } catch (e) {
      setErr((e as ApiError).message);
    } finally {
      setBusy(false);
    }
  };

  const fmtBytes = (b: number) =>
    b > 1024 * 1024 ? `${(b / 1024 / 1024).toFixed(1)} MB` : `${Math.round(b / 1024)} KB`;

  return (
    <section className="settings">
      <div className="settings-block">
        <h3>Appearance</h3>
        <div className="seg" role="group" aria-label="Theme">
          <button
            type="button"
            className={"seg-btn" + (theme === "light" ? " active" : "")}
            onClick={() => onTheme("light")}
            aria-pressed={theme === "light"}
          >
            Light
          </button>
          <button
            type="button"
            className={"seg-btn" + (theme === "dark" ? " active" : "")}
            onClick={() => onTheme("dark")}
            aria-pressed={theme === "dark"}
          >
            Dark
          </button>
          <button
            type="button"
            className={"seg-btn" + (theme === "sepia" ? " active" : "")}
            onClick={() => onTheme("sepia")}
            aria-pressed={theme === "sepia"}
          >
            Sepia
          </button>
        </div>
      </div>

      <div className="settings-block">
        <h3>App</h3>
        <div className="settings-facts">
          <div>
            <span className="fact-label">Scannable roots (live)</span>
            <div className="roots">
              {settings === null ? (
                <span className="muted">Loading…</span>
              ) : settings.allowed_roots.length === 0 ? (
                <span className="muted">None — allowlist empty (all paths permitted; set MEDIA_ORG_ALLOWED_ROOTS to restrict)</span>
              ) : (
                settings.allowed_roots.map((r) => (
                  <code key={r} className="root-chip">
                    {r}
                  </code>
                ))
              )}
            </div>
          </div>
        </div>
      </div>

      {/* #5 presets */}
      <div className="settings-block">
        <h3>Presets</h3>
        {presets.length > 0 ? (
          <div className="preset-row">
            <select
              value={selectedPreset}
              onChange={(e) => setSelectedPreset(e.target.value)}
              aria-label="Saved preset"
            >
              <option value="">— choose —</option>
              {presets.map((p) => (
                <option key={p.name}>{p.name}</option>
              ))}
            </select>
            <div className="convert-actions">
              <button
                type="button"
                className="ghost"
                disabled={!selectedPreset || busy}
                onClick={() => {
                  const p = presets.find((x) => x.name === selectedPreset);
                  if (p) onApplyConfig(p.config);
                }}
              >
                Apply
              </button>
              <button
                type="button"
                className="ghost"
                disabled={!selectedPreset || busy}
                onClick={() =>
                  act(async () => {
                    await deletePreset(selectedPreset);
                    setSelectedPreset("");
                    setPresets((await listPresets()).presets);
                  })
                }
              >
                Delete
              </button>
            </div>
          </div>
        ) : (
          <p className="rail-hint muted">No saved presets yet.</p>
        )}
        <div className="preset-row">
          <input
            type="text"
            value={presetName}
            onChange={(e) => setPresetName(e.target.value)}
            placeholder="Save current settings as…"
            aria-label="Preset name"
          />
          <button
            type="button"
            className="ghost"
            disabled={!presetName.trim() || busy}
            onClick={() =>
              act(async () => {
                await savePreset(presetName.trim(), config);
                setPresetName("");
                setPresets((await listPresets()).presets);
              })
            }
          >
            Save
          </button>
        </div>
      </div>

      {/* #6 maintenance */}
      <div className="settings-block">
        <h3>Maintenance</h3>
        <div className="convert-actions">
          <button
            type="button"
            className="ghost"
            disabled={busy}
            onClick={() =>
              act(async () => {
                const r = await runMaintenance();
                setMaintMsg(
                  `Vacuum: ${fmtBytes(r.db_size_bytes)} → ${fmtBytes(r.db_size_bytes)}`
                );
              })
            }
          >
            Optimize database
          </button>
          <button
            type="button"
            className="ghost"
            disabled={busy}
            onClick={() =>
              act(async () => {
                const r = await runMaintenance(25);
                setMaintMsg(
                  `Pruned ${r.pruned ?? 0} batches · ${fmtBytes(r.db_size_bytes)} → ${fmtBytes(r.db_size_bytes)}`
                );
              })
            }
          >
            Prune history (keep 25)
          </button>
        </div>
        {maintMsg && <p className="rail-hint">{maintMsg}</p>}
      </div>

      {/* #12 scheduled scans */}
      <div className="settings-block">
        <h3>Scheduled scans</h3>
        {presets.length === 0 ? (
          <p className="rail-hint muted">Save a preset first — schedules run presets.</p>
        ) : (
          schedule && (
            <>
              <label className="field checkbox">
                <input
                  type="checkbox"
                  checked={schedule.enabled}
                  disabled={busy}
                  onChange={(e) => setSchedule({ ...schedule, enabled: e.target.checked })}
                />
                <span>Run preview-only scan on a schedule</span>
              </label>
              <div className="preset-row">
                <select
                  value={schedule.preset_name}
                  disabled={busy}
                  onChange={(e) => setSchedule({ ...schedule, preset_name: e.target.value })}
                  aria-label="Scheduled preset"
                >
                  <option value="">— choose preset —</option>
                  {presets.map((p) => (
                    <option key={p.name}>{p.name}</option>
                  ))}
                </select>
              </div>
              <div className="preset-row">
                <input
                  type="number"
                  min={1}
                  max={1440}
                  value={schedule.interval_minutes}
                  disabled={busy}
                  onChange={(e) =>
                    setSchedule({ ...schedule, interval_minutes: Number(e.target.value) || 60 })
                  }
                  aria-label="Interval minutes"
                />
                <span className="rail-hint muted">minutes</span>
              </div>
              <div className="convert-actions">
                <button
                  type="button"
                  className="ghost"
                  disabled={busy || !schedule.preset_name}
                  onClick={() =>
                    act(async () => {
                      setSchedule(await putSchedule(schedule));
                    })
                  }
                >
                  Save schedule
                </button>
              </div>
              <p className="rail-hint muted">
                Scheduled scans produce previews only — you review and confirm manually.
              </p>
            </>
          )
        )}
      </div>

      {err && <div className="error">⚠ {err}</div>}

      <div className="settings-block">
        <h3>About</h3>
        <About />
      </div>
    </section>
  );
}
