// Minimal dropdown primitive (-style): button + popup menu with
// click-outside dismissal. No external deps.

import { useEffect, useRef, useState } from "react";
import Icon from "./Icon";
import type { ReactNode } from "react";

export interface DropdownItem {
  key: string;
  label: string;
  hint?: string;
  /** Render as a non-interactive section divider. */
  divider?: boolean;
  disabled?: boolean;
  title?: string;
}

export default function Dropdown({
  label,
  items,
  onPick,
  align = "left",
  disabled,
  title,
}: {
  label: ReactNode;
  items: DropdownItem[];
  onPick: (key: string) => void;
  align?: "left" | "right";
  disabled?: boolean;
  title?: string;
}) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDoc = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", onDoc);
    return () => document.removeEventListener("mousedown", onDoc);
  }, [open]);

  return (
    <div className={"dropdown" + (open ? " open" : "")} ref={rootRef}>
      <button
        type="button"
        className="action-btn dropdown-toggle"
        disabled={disabled}
        title={title}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
      >
        {label}
        <span className="caret" aria-hidden="true"><Icon name="chevron-down" size={10} /></span>
      </button>
      {open && (
        <div className={"dropdown-menu" + (align === "right" ? " align-right" : "")} role="menu">
          {items.map((it) =>
            it.divider ? (
              <div key={it.key} className="dropdown-divider" role="separator" />
            ) : (
              <button
                key={it.key}
                type="button"
                role="menuitem"
                className="dropdown-item"
                disabled={it.disabled}
                title={it.title}
                onClick={() => {
                  if (it.disabled) return;
                  setOpen(false);
                  onPick(it.key);
                }}
              >
                <span>{it.label}</span>
                {it.hint && <small>{it.hint}</small>}
              </button>
            )
          )}
        </div>
      )}
    </div>
  );
}
