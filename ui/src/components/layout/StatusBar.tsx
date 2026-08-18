// Status bar: status text + live progress (rate/ETA) on the left; compact
// icon PAUSE / STOP while running; single-icon theme dropdown on the right.

import Dropdown from "../common/Dropdown";
import Icon from "../common/Icon";
import type { ProgressPayload } from "../../types";

const PHASE_LABELS: Record<string, string> = {
  scanning: "Scanning",
  detecting: "Detecting",
  planning: "Planning",
  executing: "Moving files",
  previewed: "Preview ready",
};

function fmtEta(sec: number): string {
  if (!isFinite(sec) || sec <= 0) return "";
  if (sec < 60) return `${Math.round(sec)}s`;
  return `${Math.floor(sec / 60)}m ${Math.round(sec % 60)}s`;
}

export interface StatusOp {
  label: string;
  stage?: string;
  current: number;
  total: number | null;
  bytes?: number;
  bytesTotal?: number;
  startedAt?: number;
}

function fmtBytes(n: number): string {
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let v = n;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u++;
  }
  return `${v < 10 && u > 0 ? v.toFixed(1) : Math.round(v)} ${units[u]}`;
}

export type ThemeChoice = "light" | "dark" | "sepia";

export default function StatusBar({
  text,
  error,
  op,
  progress,
  startedAt,
  onStop,
  onTogglePause,
  paused,
  theme,
  onTheme,
}: {
  text?: string | null;
  error?: string | null;
  op?: StatusOp | null;
  progress?: ProgressPayload | null;
  startedAt?: number | null;
  onStop?: () => void;
  onTogglePause?: () => void;
  paused?: boolean;
  theme?: ThemeChoice;
  onTheme?: (t: ThemeChoice) => void;
}) {
  let head = text ?? "";
  let trackPct: number | null = null;
  let trackLabel = "";

  if (op) {
    const total = op.total ?? 0;
    const bytes = op.bytes ?? 0;
    const bytesTotal = op.bytesTotal ?? 0;
    // Hashing stages report byte totals — prefer those for the
    // headline (files hashed / bytes read) when present.
    if (bytesTotal > 0) {
      head = `${op.label}${op.stage ? ` — ${op.stage}` : ""} — ${fmtBytes(bytes)} / ${fmtBytes(bytesTotal)} (${op.current} files)`;
      trackPct = Math.min(100, (bytes / bytesTotal) * 100);
      const elapsed = op.startedAt ? (Date.now() - op.startedAt) / 1000 : 0;
      const rate = elapsed > 1 && bytes > 0 ? bytes / elapsed : 0;
      if (rate > 0 && bytes < bytesTotal) {
        trackLabel = `${fmtBytes(rate)}/s · ETA ${fmtEta((bytesTotal - bytes) / rate)}`;
      }
    } else {
      head = `${op.label}${op.stage ? ` — ${op.stage}` : ""}${
        total ? ` — ${op.current}/${total}` : ` — ${op.current}`
      }`;
      if (total) trackPct = Math.min(100, (op.current / total) * 100);
      const elapsed = op.startedAt ? (Date.now() - op.startedAt) / 1000 : 0;
      const rate = elapsed > 1 && op.current > 0 ? op.current / elapsed : 0;
      if (rate > 0 && total && op.current < total) {
        trackLabel = `${rate.toFixed(0)}/s · ETA ${fmtEta((total - op.current) / rate)}`;
      }
    }
  } else if (progress) {
    const total = progress.total ?? 0;
    const label = PHASE_LABELS[progress.phase] ?? progress.phase;
    head = `${label}${total ? ` — ${progress.current}/${total}` : ""}`;
    if (total) {
      trackPct = Math.min(100, (progress.current / total) * 100);
      const elapsed = startedAt ? (Date.now() - startedAt) / 1000 : 0;
      const rate = elapsed > 1 && progress.current > 0 ? progress.current / elapsed : 0;
      if (rate > 0 && progress.current < total) {
        trackLabel = `${rate.toFixed(0)}/s · ETA ${fmtEta((total - progress.current) / rate)}`;
      }
    }
  }

  const running = !!(op || progress);
  const finalText = error ? error : head;

  return (
    <div className={"status-bar" + (running ? " is-running" : "")} role="status" aria-live="polite">
      <span className={"status-text" + (error ? " is-error" : "")}>
        {finalText}
        {trackLabel && !error ? ` · ${trackLabel}` : ""}
      </span>
      {running && trackPct !== null && (
        <span className="status-track" aria-hidden="true">
          <span className="status-fill" style={{ width: `${trackPct}%` }} />
        </span>
      )}
      {running && onTogglePause && (
        <button
          className={"sb-icon-btn pause" + (paused ? " paused" : "")}
          onClick={onTogglePause}
          aria-label={paused ? "Resume operation" : "Pause operation"}
          title={paused ? "Resume" : "Pause"}
        >
          {paused ? (
            <svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5v14l11-7z" /></svg>
          ) : (
            <svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M6 5h4v14H6zM14 5h4v14h-4z" /></svg>
          )}
        </button>
      )}
      {running && onStop && (
        <button className="sb-icon-btn stop" onClick={onStop} aria-label="Stop operation" title="Stop">
          <svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><rect x="6" y="6" width="12" height="12" rx="2" /></svg>
        </button>
      )}
      {theme && onTheme && (
        <Dropdown
          label={<Icon name={theme === "light" ? "sun" : theme === "dark" ? "moon" : "coffee"} size={13} />}
          items={[
            { key: "light", label: "Light", hint: theme === "light" ? "✓" : undefined },
            { key: "dark", label: "Dark", hint: theme === "dark" ? "✓" : undefined },
            { key: "sepia", label: "Sepia", hint: theme === "sepia" ? "✓" : undefined },
          ]}
          onPick={(k) => onTheme(k as ThemeChoice)}
          align="right"
          title="Theme"
        />
      )}
    </div>
  );
}
