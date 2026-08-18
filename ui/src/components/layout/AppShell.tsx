// App shell: flat tool sidebar on the left, main column laid
// out as table / status / actions / paths. Every view renders inside this
// one layout (UX concept replicated from ; all code original).

import type { ReactNode } from "react";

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
  return (
    <div className="app-shell">
      {sidebar}
      <div className="shell-main">
        <div className="table-region">{children}</div>
        {statusBar && <div className="status-slot">{statusBar}</div>}
        {actionBar && <div className="action-slot">{actionBar}</div>}
        {pathPanels && <div className="paths-slot">{pathPanels}</div>}
      </div>
    </div>
  );
}
