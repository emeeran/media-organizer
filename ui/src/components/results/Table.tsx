// -style unified results table: Sel | Size | File Name | Path |
// Modification Date (UX concept replicated from ; all code original).
// Virtualized via react-virtuoso; supports flat entries and grouped results
// (group-header separator rows, keeper ★, reference-locked rows).

import { memo } from "react";
import { Virtuoso } from "react-virtuoso";
import Thumbnail from "../Thumbnail";

export interface KRow {
  key: string;
  kind: "entry" | "group-header";
  selected: boolean;
  /** Reference-folder member — locked from selection. */
  disabled?: boolean;
  keeper?: boolean;
  /** Clicking the ★ re-keeps this row (pipeline only). */
  onRekeeper?: () => void;
  sizeBytes?: number | null;
  name?: string;
  path?: string;
  /** Epoch seconds or ISO capture date. */
  modDate?: number | string | null;
  thumbPath?: string;
  groupInfo?: string;
  /** Alternate background for odd group headers. */
  groupTint?: boolean;
  onToggle: () => void;
}

export function formatBytes(n: number | null | undefined): string {
  if (n == null) return "—";
  if (n < 1024) return `${n} B`;
  const units = ["KiB", "MiB", "GiB", "TiB"];
  let v = n / 1024;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u++;
  }
  return `${v < 10 ? v.toFixed(2) : v.toFixed(1)} ${units[u]}`;
}

export function formatDate(d: number | string | null | undefined): string {
  if (d == null) return "—";
  if (typeof d === "number") {
    // Epoch seconds → YYYY-MM-DD (local).
    const dt = new Date(d * 1000);
    if (isNaN(dt.getTime())) return "—";
    return dt.toLocaleDateString("sv-SE");
  }
  // ISO-ish capture dates render as-is (already YYYY-MM-DD…).
  return d.slice(0, 10);
}

const KRowItem = memo(function KRowItem({
  row,
  showThumbs,
}: {
  row: KRow;
  showThumbs?: boolean;
}) {
  if (row.kind === "group-header") {
    return (
      <div className={"kt-group-header" + (row.groupTint ? " tint-2" : "")}>
        <span className="gh-info">{row.groupInfo}</span>
      </div>
    );
  }
  return (
    <div
      className={
        "kt-row" +
        (row.keeper ? " is-keeper" : "") +
        (row.disabled ? " is-ref" : "") +
        (row.selected && !row.disabled ? " selected" : "")
      }
    >
      <span className="kt-col kt-col--sel">
        <input
          type="checkbox"
          checked={row.selected}
          disabled={row.disabled}
          onChange={() => row.onToggle()}
          aria-label={`select ${row.name}`}
        />
      </span>
      <span className="kt-col kt-col--size">{formatBytes(row.sizeBytes)}</span>
      <span className="kt-col kt-col--name kt-name">
        {row.thumbPath && showThumbs && (
          <span className="thumb">
            <Thumbnail path={row.thumbPath} />
          </span>
        )}
        {row.keeper && (
          <span
            className="keeper-star"
            title="Keeper — click a non-keeper row's ☆ to change"
            onClick={row.onRekeeper ?? undefined}
          >
            ★
          </span>
        )}
        <span className="name-text" title={`${row.path}/${row.name}`}>
          {row.name}
        </span>
      </span>
      <span className="kt-col kt-col--path">{row.path}</span>
      <span className="kt-col kt-col--date">{formatDate(row.modDate)}</span>
    </div>
  );
});

export default function Table({
  rows,
  showThumbs,
}: {
  rows: KRow[];
  showThumbs?: boolean;
}) {
  return (
    <div className="results-table">
      <div className="kt-head">
        <span className="kt-col kt-col--sel">Sel</span>
        <span className="kt-col kt-col--size">Size</span>
        <span className="kt-col kt-col--name">File Name</span>
        <span className="kt-col kt-col--path">Path</span>
        <span className="kt-col kt-col--date">Modification Date</span>
      </div>
      <Virtuoso
        style={{ flex: 1, minHeight: 0 }}
        totalCount={rows.length}
        itemContent={(i) => <KRowItem row={rows[i]} showThumbs={showThumbs} />}
      />
    </div>
  );
}
