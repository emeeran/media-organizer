// Shared tool-page scaffold: consistent header (title, description,
// right-aligned actions) + body slot. Adopted by the utility views so they
// stop rolling bespoke page chrome.

import type { ReactNode } from "react";

export default function ToolPage({
  title,
  description,
  actions,
  children,
}: {
  title: string;
  description?: string;
  actions?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="tool-page">
      <header className="tool-page-head">
        <div className="tool-page-titles">
          <h1>{title}</h1>
          {description && <p>{description}</p>}
        </div>
        {actions && <div className="tool-page-actions">{actions}</div>}
      </header>
      <div className="tool-page-body">{children}</div>
    </div>
  );
}
