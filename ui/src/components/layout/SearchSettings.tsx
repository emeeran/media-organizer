// Collapsible "Search settings" panel for pipeline views (duplicates /
// organize): hosts DetectForm / OrganizeForm / Convert / Tools. This app keeps
// scan options in popovers, not the left rail — this is that slot.

import type { ReactNode } from "react";
import Icon from "../common/Icon";

export default function SearchSettings({
  open,
  onToggle,
  title = "Search settings",
  children,
}: {
  open: boolean;
  onToggle: () => void;
  title?: string;
  children: ReactNode;
}) {
  return (
    <div className={"search-settings" + (open ? " open" : "")}>
      <button
        type="button"
        className="ss-toggle"
        onClick={onToggle}
        aria-expanded={open}
        title="Scan options"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <circle cx="12" cy="12" r="3" />
          <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
        </svg>
        {title}
        <span className="caret" aria-hidden="true"><Icon name={open ? "chevron-up" : "chevron-down"} size={10} /></span>
      </button>
      {open && <div className="ss-body">{children}</div>}
    </div>
  );
}
