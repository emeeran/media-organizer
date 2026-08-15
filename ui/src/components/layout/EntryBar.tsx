// Czkawka-style bottom entry bar: selection controls, selection rules, act
// buttons. Rules apply over grouped results; acting converts the selection to
// an undoable Operation batch (ADR-16).

export type SelectionRule =
  | "all"
  | "none"
  | "all-but-newest"
  | "all-but-oldest"
  | "all-but-largest"
  | "all-but-smallest"
  | "one-per-group";

const RULES: { key: SelectionRule; label: string }[] = [
  { key: "all", label: "Select all" },
  { key: "none", label: "Select none" },
  { key: "all-but-newest", label: "All but newest" },
  { key: "all-but-oldest", label: "All but oldest" },
  { key: "all-but-largest", label: "All but largest" },
  { key: "all-but-smallest", label: "All but smallest" },
  { key: "one-per-group", label: "One per group" },
];

export default function EntryBar({
  selectedCount,
  total,
  onRule,
  onExport,
  onAct,
  actLabel,
  busy,
}: {
  selectedCount: number;
  total: number;
  onRule: (rule: SelectionRule) => void;
  onExport: () => void;
  onAct: () => void;
  actLabel?: string;
  busy?: boolean;
}) {
  return (
    <footer className="entry-bar" aria-label="results actions">
      <span className="entry-count">
        {selectedCount}/{total} selected
      </span>
      <div className="entry-rules">
        {RULES.map((r) => (
          <button key={r.key} className="rule-btn" onClick={() => onRule(r.key)}>
            {r.label}
          </button>
        ))}
      </div>
      <div className="entry-actions">
        <button className="ghost-btn" onClick={onExport}>
          Export
        </button>
        <button
          className="primary-btn"
          disabled={selectedCount === 0 || busy}
          onClick={onAct}
        >
          {actLabel ?? "Quarantine selected"}
        </button>
      </div>
    </footer>
  );
}
