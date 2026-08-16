// Progress header with STOP — the prominent 2x progress card relocated to a
// persistent header position (czkawka layout).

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

export interface OpDisplay {
  label: string;
  stage?: string;
  current: number;
  total: number | null;
}

export default function ProgressHeader({
  progress,
  op,
  startedAt,
  onStop,
  running,
}: {
  progress: ProgressPayload | null;
  op?: OpDisplay | null;
  startedAt: number | null;
  onStop: () => void;
  running: boolean;
}) {
  if (!running) return null;
  if (op) {
    const total = op.total ?? 0;
    const pct = total ? Math.min(100, (op.current / total) * 100) : 0;
    return (
      <header className="progress-header" role="status">
        <div className="progress-info">
          <div className="progress-head">
            {op.label}
            {op.stage ? ` — ${op.stage}` : ""}
            {total ? ` — ${op.current}/${total}` : ` — ${op.current}`}
          </div>
        </div>
        <div className="progress-track" aria-hidden="true">
          <div className="progress-fill" style={{ width: `${pct}%` }} />
        </div>
        <button className="stop-btn" onClick={onStop} aria-label="stop operation">
          STOP
        </button>
      </header>
    );
  }
  const p = progress;
  const total = p?.total ?? 0;
  const current = p?.current ?? 0;
  const pct = total ? Math.min(100, (current / total) * 100) : 0;
  const label = PHASE_LABELS[p?.phase ?? ""] ?? p?.phase ?? "Working";
  const elapsed = startedAt ? (Date.now() - startedAt) / 1000 : 0;
  const rate = elapsed > 1 && current > 0 ? current / elapsed : 0;
  const eta = rate > 0 && total && current < total ? (total - current) / rate : null;

  return (
    <header className="progress-header" role="status">
      <div className="progress-info">
        <div className="progress-head">
          {label}
          {total ? ` — ${current}/${total}` : ""}
        </div>
        <div className="progress-sub">
          {rate > 0 ? `${rate.toFixed(0)}/s` : ""}
          {eta ? ` · ETA ${fmtEta(eta)}` : ""}
          {p?.message ? ` · ${p.message}` : ""}
        </div>
      </div>
      <div className="progress-track" aria-hidden="true">
        <div className="progress-fill" style={{ width: `${pct}%` }} />
      </div>
      <button className="stop-btn" onClick={onStop} aria-label="stop scan">
        STOP
      </button>
    </header>
  );
}
