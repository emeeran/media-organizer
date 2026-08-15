// Flat results table for non-grouped tools (empty files, temp files, broken
// files, bad extensions, big files, ...).
import { Virtuoso } from "react-virtuoso";

export interface FlatItem {
  path: string;
  size_bytes?: number;
  modified_date?: number | string | null;
}

export default function FlatResults({
  items,
  selection,
  onToggle,
}: {
  items: FlatItem[];
  selection: Set<string>;
  onToggle: (path: string) => void;
}) {
  return (
    <div className="flat-results">
      <div className="flat-head">
        <span className="col-check" />
        <span className="col-path">Path</span>
        <span className="col-size">Size</span>
      </div>
      <Virtuoso
        style={{ height: "calc(100% - 36px)" }}
        totalCount={items.length}
        itemContent={(i) => {
          const it = items[i];
          const size =
            it.size_bytes != null ? `${(it.size_bytes / 1024).toFixed(1)} KB` : "—";
          return (
            <div className="flat-row">
              <span className="col-check">
                <input
                  type="checkbox"
                  checked={selection.has(it.path)}
                  onChange={() => onToggle(it.path)}
                  aria-label={`select ${it.path}`}
                />
              </span>
              <span className="col-path" title={it.path}>
                {it.path}
              </span>
              <span className="col-size">{size}</span>
            </div>
          );
        }}
      />
    </div>
  );
}
