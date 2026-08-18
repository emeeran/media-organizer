// -style bottom path panels: Included Paths (rows carry a ref-path
// checkbox — checked ⇒ the dir is also a reference directory) and Excluded
// Paths, each with +/− controls. Ports the Tauri drag-drop handler.

import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type { PathConfig } from "../../hooks/useToolSessionController";
import Icon from "../common/Icon";

const PP_HEIGHT_KEY = "mo-paths-height";
const PP_MIN_H = 96;
const PP_MAX_H = 420;
const PP_DEFAULT_H = 150;

/** Which filter inputs each view actually uses. Scan tools honor min-size;
 *  the extension allowlist is honored by the duplicate/similar-image finders;
 *  N applies to Big Files only; reference dirs to group-based tools only. */
export interface FilterRelevance {
  minSize: boolean;
  extensions: boolean;
  bigN: boolean;
  refCheckbox: boolean;
}

export const SCAN_FILTERS: FilterRelevance = {
  minSize: true, extensions: true, bigN: false, refCheckbox: true,
};

const RELEVANCE: Record<string, FilterRelevance> = {
  // Duplicates + similar images: engine honors the extension allowlist.
  "duplicates": { minSize: true, extensions: true, bigN: false, refCheckbox: true },
  "similar-images": { minSize: true, extensions: true, bigN: false, refCheckbox: true },
  // Other scans honor min-size but not the allowlist at the engine level.
  "similar-videos": { minSize: true, extensions: false, bigN: false, refCheckbox: true },
  "same-music": { minSize: true, extensions: false, bigN: false, refCheckbox: true },
  "empty-folders": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "empty-files": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "temporary-files": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "invalid-symlinks": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "broken-files": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "bad-extensions": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "bad-names": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "big-files": { minSize: true, extensions: false, bigN: true, refCheckbox: false },
  // Non-scan views: no filters, no ref semantics (plain source roots).
  "converter": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "exif-remover": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "clean-tools": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "renamer": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "organize": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "duplicates-pipeline": { minSize: true, extensions: true, bigN: false, refCheckbox: true },
  "history": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "settings": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
  "dedication": { minSize: false, extensions: false, bigN: false, refCheckbox: false },
};

export function filtersFor(view?: string): FilterRelevance | null {
  return view ? RELEVANCE[view] ?? null : null;
}

function PathPanel({
  title,
  dirs,
  color,
  onAdd,
  onRemove,
  onToggleRef,
  refSet,
  disabled,
  relevance,
  config,
  onFilter,
}: {
  title: string;
  dirs: string[];
  color: "green" | "red";
  onAdd: (path: string) => void;
  onRemove: (path: string) => void;
  onToggleRef?: (path: string, isRef: boolean) => void;
  refSet?: Set<string>;
  disabled?: boolean;
  relevance?: FilterRelevance | null;
  config?: PathConfig;
  onFilter?: (patch: Partial<PathConfig>) => void;
}) {
  const [adding, setAdding] = useState(false);
  const [value, setValue] = useState("");
  const [highlighted, setHighlighted] = useState<string | null>(null);

  const add = () => {
    const v = value.trim();
    if (v && !dirs.includes(v)) onAdd(v);
    setValue("");
    setAdding(false);
  };

  return (
    <div className={`path-panel ${color}`} data-testid={`pp-${title.toLowerCase().replace(/\s/g, "-")}`}>
      <div className="path-panel-head">
        <span className="pp-title">{title}</span>
        <span className="pp-count">{dirs.length}</span>
        <button
          type="button"
          className="pp-btn"
          disabled={disabled}
          onClick={() => setAdding((a) => !a)}
          aria-label={`add path to ${title}`}
          title="Add a path"
        >
          +
        </button>
        <button
          type="button"
          className="pp-btn"
          disabled={disabled || !highlighted}
          onClick={() => {
            if (highlighted) {
              onRemove(highlighted);
              setHighlighted(null);
            }
          }}
          aria-label={`remove highlighted path from ${title}`}
          title={highlighted ? `Remove ${highlighted}` : "Click a row to highlight it, then − removes"}
        >
          −
        </button>
      </div>
      <div className="path-panel-rows">
        {dirs.map((d) => {
          const isRef = refSet?.has(d) ?? false;
          return (
            <div
              key={d}
              className={"path-row-item" + (highlighted === d ? " highlighted" : "")}
              onClick={() => setHighlighted((cur) => (cur === d ? null : d))}
            >
              {onToggleRef ? (
                <input
                  type="checkbox"
                  checked={isRef}
                  onChange={(e) => onToggleRef(d, e.target.checked)}
                  onClick={(e) => e.stopPropagation()}
                  title="Reference path — compared against, never selected for mutation"
                  aria-label={`${d} is a reference path`}
                />
              ) : (
                <span className="pp-dot" aria-hidden="true" />
              )}
              <span className="pp-path" title={d}>
                {d}
              </span>
              <button
                type="button"
                className="pp-remove"
                onClick={(e) => {
                  e.stopPropagation();
                  onRemove(d);
                }}
                aria-label={`remove ${d}`}
              >
                ×
              </button>
            </div>
          );
        })}
        {dirs.length === 0 && <div className="dir-empty">—</div>}
        {adding && (
          <div className="path-add-row" onClick={(e) => e.stopPropagation()}>
            <input
              autoFocus
              value={value}
              placeholder="/path/to/folder"
              onChange={(e) => setValue(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") add();
                if (e.key === "Escape") {
                  setAdding(false);
                  setValue("");
                }
              }}
              onBlur={add}
            />
          </div>
        )}
      </div>
      {title === "Included Paths" && config && onFilter && relevance &&
        (relevance.minSize || relevance.extensions || relevance.bigN) && (
        <div className="path-filters-row">
          {relevance.minSize && (
            <label>
              Min size
              <input
                type="number"
                min={0}
                value={config.minimalFileSize}
                onChange={(e) => onFilter({ minimalFileSize: Number(e.target.value) || 0 })}
                title="Minimal file size (bytes)"
              />
            </label>
          )}
          {relevance.extensions && (
            <label>
              Extensions
              <input
                className="pp-ext"
                value={config.extensions}
                placeholder="jpg,png — empty = all"
                onChange={(e) => onFilter({ extensions: e.target.value })}
              />
            </label>
          )}
          {relevance.bigN && (
            <label>
              N
              <input
                type="number"
                min={1}
                value={config.bigFilesN}
                onChange={(e) => onFilter({ bigFilesN: Number(e.target.value) || 50 })}
                title="Number of biggest files to list"
              />
            </label>
          )}
        </div>
      )}
    </div>
  );
}

export default function PathPanels({
  config,
  onChange,
  view,
  disabled,
}: {
  config: PathConfig;
  onChange: (c: PathConfig) => void;
  view?: string;
  disabled?: boolean;
}) {
  // Panel height is user-resizable (drag the top edge) and persisted.
  const [height, setHeight] = useState<number>(() => {
    const saved = Number(localStorage.getItem(PP_HEIGHT_KEY));
    return saved >= PP_MIN_H && saved <= PP_MAX_H ? saved : PP_DEFAULT_H;
  });
  const dragRef = useRef<{ startY: number; startH: number } | null>(null);

  useEffect(() => {
    localStorage.setItem(PP_HEIGHT_KEY, String(height));
  }, [height]);

  const onHandleDown = useCallback(
    (e: React.PointerEvent) => {
      e.preventDefault();
      dragRef.current = { startY: e.clientY, startH: height };
      (e.target as HTMLElement).setPointerCapture(e.pointerId);
    },
    [height]
  );
  const onHandleMove = useCallback((e: React.PointerEvent) => {
    if (!dragRef.current) return;
    // Dragging the top edge UP grows the panel.
    const next = dragRef.current.startH + (dragRef.current.startY - e.clientY);
    setHeight(Math.min(PP_MAX_H, Math.max(PP_MIN_H, next)));
  }, []);
  const onHandleUp = useCallback(() => {
    dragRef.current = null;
  }, []);

  // Tauri drag-drop lands as absolute paths on the window (dragDropEnabled).
  const cfgRef = useRef(config);
  useEffect(() => {
    cfgRef.current = config;
  }, [config]);
  useEffect(() => {
    let dead = false;
    let unlisten: (() => void) | null = null;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type === "drop") {
          const paths = event.payload.paths;
          const c = cfgRef.current;
          onChange({
            ...c,
            included: [
              ...c.included,
              ...paths.filter((p: string) => !c.included.includes(p)),
            ],
          });
        }
      })
      .then((f) => {
        if (dead) f();
        else unlisten = f;
      })
      .catch(() => {});
    return () => {
      dead = true;
      unlisten?.();
    };
  }, [onChange]);

  const relevance = filtersFor(view);
  const refSet = new Set(config.reference);
  const maxRows = Math.max(config.included.length, config.excluded.length);
  const hasFilters = !!(relevance?.minSize || relevance?.extensions || relevance?.bigN);
  // Content-driven floor: grow to fit up to ~6 rows (no scrolling needed
  // for typical configs); beyond that, at least the stored height applies
  // and rows scroll internally. The user's explicit resize always wins when
  // larger than the content floor.
  const autoH = Math.min(
    PP_MAX_H,
    Math.max(PP_MIN_H, 58 + Math.min(maxRows, 6) * 24 + (hasFilters ? 30 : 0))
  );
  const panelH = Math.max(height, autoH);

  return (
    <section
      className="path-panels-wrap"
      aria-label="directories"
    >
      <div
        className="pp-resizer"
        role="separator"
        aria-orientation="horizontal"
        aria-label="resize paths panel"
        onPointerDown={onHandleDown}
        onPointerMove={onHandleMove}
        onPointerUp={onHandleUp}
        onDoubleClick={() => setHeight(PP_DEFAULT_H)}
        title="Drag to resize · double-click to reset"
      />
      <div className="path-panels" style={{ height: panelH }}>
      <PathPanel
        title="Included Paths"
        color="green"
        dirs={config.included}
        onAdd={(p) => onChange({ ...config, included: [...config.included, p] })}
        onRemove={(p) => {
          const included = config.included.filter((d) => d !== p);
          onChange({ ...config, included, reference: config.reference.filter((d) => d !== p) });
        }}
        onToggleRef={
          relevance?.refCheckbox
            ? (p, isRef) => {
                const reference = isRef
                  ? [...new Set([...config.reference, p])]
                  : config.reference.filter((d) => d !== p);
                onChange({ ...config, reference });
              }
            : undefined
        }
        refSet={refSet}
        disabled={disabled}
        relevance={relevance}
        config={config}
        onFilter={(patch) => onChange({ ...config, ...patch })}
      />
      <PathPanel
        title="Excluded Paths"
        color="red"
        dirs={config.excluded}
        onAdd={(p) => onChange({ ...config, excluded: [...config.excluded, p] })}
        onRemove={(p) => onChange({ ...config, excluded: config.excluded.filter((d) => d !== p) })}
        disabled={disabled}
      />
      </div>
      <button
        type="button"
        className="pp-collapse-btn"
        onClick={() =>
          setHeight((h) => (h >= PP_MAX_H ? PP_DEFAULT_H : Math.min(PP_MAX_H, h * 2)))
        }
        aria-label="toggle paths panel height"
        title="Toggle paths panel height (tall ↔ default)"
      >
        <Icon name={height >= PP_MAX_H ? "chevron-down" : "chevron-up"} size={12} />
        <span>Paths</span>
      </button>
    </section>
  );
}
