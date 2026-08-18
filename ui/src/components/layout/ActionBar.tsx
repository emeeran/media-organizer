// Bottom action bar: Scan (primary) · selection pill · Select ▾ · Move ·
// ⋯ overflow (Save, Sort, divider, Delete†, Trash† — the pair has no
// backing command; ADR-16 allows only undoable quarantine, so it stays
// visible but disabled).

import Dropdown, { type DropdownItem } from "../common/Dropdown";
import Icon from "../common/Icon";
import type { SelectionRule } from "../../api";

const RULES: { key: SelectionRule; label: string }[] = [
  { key: "all", label: "Select all" },
  { key: "none", label: "Select none" },
  { key: "all-but-newest", label: "All but newest" },
  { key: "all-but-oldest", label: "All but oldest" },
  { key: "all-but-largest", label: "All but largest" },
  { key: "all-but-smallest", label: "All but smallest" },
  { key: "one-per-group", label: "One per group" },
];

export interface SortOption {
  key: string;
  label: string;
}

export default function ActionBar({
  scanning,
  onScan,
  scanLabel,
  onSelectRule,
  onMove,
  moveLabel,
  moveDisabled,
  onSave,
  saveFormats,
  onSort,
  sorts,
  selectedCount,
  hasResults,
}: {
  scanning?: boolean;
  onScan: () => void;
  scanLabel?: string;
  onSelectRule?: (rule: SelectionRule) => void;
  onMove?: () => void;
  moveLabel?: string;
  moveDisabled?: boolean;
  onSave?: (format: string) => void;
  saveFormats?: SortOption[];
  onSort?: (key: string) => void;
  sorts?: SortOption[];
  selectedCount?: number;
  hasResults?: boolean;
}) {
  const selectDisabled = !hasResults;
  const moveDisabledFinal =
    moveDisabled || (selectedCount !== undefined && selectedCount === 0);

  const overflowItems: DropdownItem[] = [
    ...(saveFormats ?? [{ key: "csv", label: "Save as CSV" }]).map((f) => ({
      key: `save:${f.key}`,
      label: f.label,
      hint: (f as { hint?: string }).hint,
      disabled: !hasResults,
      title: !hasResults ? "Run a scan first" : undefined,
    })),
    ...(sorts ?? []).map((s) => ({
      key: `sort:${s.key}`,
      label: `Sort: ${s.label}`,
      disabled: !hasResults,
    })),
    { key: "d1", label: "", divider: true },
    { key: "delete", label: "Delete", disabled: true, title: "Not available — undoable quarantine only (ADR-16)" },
    { key: "trash", label: "Trash", disabled: true, title: "Not available — undoable quarantine only (ADR-16)" },
  ];

  const onOverflow = (k: string) => {
    if (k.startsWith("save:")) onSave?.(k.slice(5));
    else if (k.startsWith("sort:")) onSort?.(k.slice(5));
  };

  return (
    <footer className="action-bar" aria-label="results actions">
      <button
        type="button"
        className={"action-btn scan-btn" + (scanning ? " is-busy" : "")}
        disabled={scanning}
        onClick={onScan}
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <circle cx="11" cy="11" r="7" />
          <path d="m21 21-4.3-4.3" />
        </svg>
        {scanning ? "Scanning…" : (scanLabel ?? "Scan")}
      </button>

      {selectedCount !== undefined && selectedCount > 0 && (
        <span className="selection-pill">{selectedCount} selected</span>
      )}

      <Dropdown
        label="Select"
        items={RULES.map((r) => ({ key: r.key, label: r.label }))}
        onPick={(k) => onSelectRule?.(k as SelectionRule)}
        disabled={selectDisabled}
        title={selectDisabled ? "Run a scan first" : undefined}
      />

      <button
        type="button"
        className="action-btn"
        disabled={moveDisabledFinal}
        onClick={onMove}
        title="Move (undoable)"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z" />
        </svg>
        {moveLabel ?? "Move"}
      </button>

      <div className="action-overflow">
        <Dropdown
          label={<Icon name="drag" size={14} />}
          items={overflowItems}
          onPick={onOverflow}
          align="right"
          title="More actions"
        />
      </div>
    </footer>
  );
}
