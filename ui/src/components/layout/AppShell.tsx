// App shell: flat tool sidebar on the left, main column laid
// out as table / status / actions / paths. Every view renders inside this
// one layout (UX concept replicated from ; all code original).
// The bottom dock (scan bar + path panels) is vertically resizable from its
// top edge — drag to grow/shrink, double-click the handle to reset.

import { useCallback, useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import Icon from "../common/Icon";

const DOCK_KEY = "mo-dock-h";
const DOCK_FOLD_KEY = "mo-dock-folded";
const DOCK_MIN = 72;
const DOCK_DEFAULT = 280;

export default function AppShell({
  sidebar,
  statusBar,
  actionBar,
  pathPanels,
  children,
}: {
  sidebar: ReactNode;
  statusBar?: ReactNode;
  actionBar?: ReactNode;
  pathPanels?: ReactNode;
  children: ReactNode;
}) {
  // Height of the bottom dock; only meaningful when the path panels render.
  const [dockH, setDockH] = useState<number>(() => {
    const saved = Number(localStorage.getItem(DOCK_KEY));
    const max = Math.max(DOCK_MIN, Math.floor(window.innerHeight * 0.6));
    return saved >= DOCK_MIN && saved <= max ? saved : DOCK_DEFAULT;
  });
  const drag = useRef<{ startY: number; startH: number } | null>(null);
  // Folded = path panels hidden, scan bar alone (like the sidebar's icon
  // rail). Persisted.
  const [folded, setFolded] = useState(
    () => localStorage.getItem(DOCK_FOLD_KEY) === "1"
  );

  useEffect(() => {
    if (pathPanels && dockH != null) localStorage.setItem(DOCK_KEY, String(dockH));
  }, [dockH, pathPanels]);
  useEffect(() => {
    localStorage.setItem(DOCK_FOLD_KEY, folded ? "1" : "0");
  }, [folded]);

  const onDockDown = useCallback((e: React.PointerEvent) => {
    e.preventDefault();
    (e.target as HTMLElement).setPointerCapture(e.pointerId);
    const dock = (e.currentTarget as HTMLElement).parentElement;
    drag.current = {
      startY: e.clientY,
      startH: dock?.getBoundingClientRect().height ?? DOCK_DEFAULT,
    };
  }, []);
  const onDockMove = useCallback((e: React.PointerEvent) => {
    if (!drag.current) return;
    // Dragging up grows the dock; the results table shrinks with it.
    const max = Math.max(DOCK_MIN, Math.floor(window.innerHeight * 0.6));
    const next = drag.current.startH - (e.clientY - drag.current.startY);
    setDockH(Math.min(max, Math.max(DOCK_MIN, next)));
  }, []);
  const onDockUp = useCallback(() => {
    drag.current = null;
  }, []);

  return (
    <div className="app-shell">
      {sidebar}
      <div className="shell-main">
        <div className="table-region">{children}</div>
        {statusBar && <div className="status-slot">{statusBar}</div>}
        {(actionBar || pathPanels) && (
          <div
            className={"bottom-dock" + (folded ? " folded" : "")}
            style={pathPanels && !folded ? { height: dockH } : undefined}
          >
            {pathPanels && !folded && (
              <div
                className="dock-resizer"
                role="separator"
                aria-orientation="horizontal"
                aria-label="Resize bottom panel"
                title="Drag to resize · double-click to reset"
                onPointerDown={onDockDown}
                onPointerMove={onDockMove}
                onPointerUp={onDockUp}
                onDoubleClick={() => setDockH(DOCK_DEFAULT)}
              />
            )}
            {actionBar && <div className="action-slot">{actionBar}</div>}
            {pathPanels && !folded && <div className="paths-slot">{pathPanels}</div>}
            {pathPanels && (
              <button
                type="button"
                className="dock-fold-btn"
                onClick={() => setFolded((f) => !f)}
                aria-expanded={!folded}
                title={folded ? "Show path panels" : "Hide path panels"}
              >
                <Icon name={folded ? "chevron-up" : "chevron-down"} size={12} />
                <span>Paths</span>
              </button>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
