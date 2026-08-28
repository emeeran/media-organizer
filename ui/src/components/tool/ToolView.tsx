// Surface for a standalone tool session (Big Files, Empty Folders,
// Similar Images, …). Builds unified KRow[] from groups/flats, derives the
// status-bar text, and exposes ActionBar props to the shell.

import { useMemo } from "react";
import type { ToolId } from "../../api";
import type { ToolSessionController } from "../../hooks/useToolSessionController";
import Table, { formatBytes, type KRow } from "../results/Table";

const TOOL_LABELS: Record<ToolId, { one: string; many: string }> = {
  "duplicates": { one: "duplicate", many: "duplicates" },
  "similar-images": { one: "similar image", many: "similar images" },
  "similar-videos": { one: "similar video", many: "similar videos" },
  "same-music": { one: "music duplicate", many: "music duplicates" },
  "empty-folders": { one: "empty folder", many: "empty folders" },
  "empty-files": { one: "empty file", many: "empty files" },
  "temporary-files": { one: "temporary file", many: "temporary files" },
  "invalid-symlinks": { one: "invalid symlink", many: "invalid symlinks" },
  "broken-files": { one: "broken file", many: "broken files" },
  "bad-extensions": { one: "bad extension", many: "bad extensions" },
  "bad-names": { one: "bad name", many: "bad names" },
  "big-files": { one: "big file", many: "big files" },
};

const THUMB_TOOLS: ReadonlySet<string> = new Set(["similar-images", "similar-videos", "duplicates"]);

const splitPath = (p: string): { name: string; dir: string } => {
  const i = p.lastIndexOf("/");
  if (i <= 0) return { name: p, dir: "/" };
  return { name: p.slice(i + 1), dir: p.slice(0, i) };
};

export interface ToolViewData {
  rows: KRow[];
  hasResults: boolean;
  statusText: string | null;
}

/** Row model + status text for a tool session (called by the shell). */
export function useToolViewData(tool: ToolId, ctrl: ToolSessionController): ToolViewData {
  const { session } = ctrl;

  const rows = useMemo<KRow[]>(() => {
    const out: KRow[] = [];
    session.groups.forEach((g, gi) => {
      out.push({
        key: `${g.group_id}-header`,
        kind: "group-header",
        selected: false,
        onToggle: () => {},
        groupInfo: `${g.members.length} files · ${g.dupes.length} dupe${g.dupes.length === 1 ? "" : "s"} · ${g.fingerprint.slice(0, 24)}`,
        groupTint: gi % 2 === 1,
      });
      g.members.forEach((m) => {
        const { name, dir } = splitPath(m.path);
        const isRef = false;
        out.push({
          key: m.path,
          kind: "entry",
          selected: session.selection.has(m.path),
          disabled: isRef,
          sizeBytes: m.size_bytes,
          name,
          path: dir,
          modDate: m.capture_date,
          thumbPath: THUMB_TOOLS.has(tool) && m.media_kind === "photo" ? m.path : undefined,
          onToggle: () => void ctrl.toggle(m.path),
        });
      });
    });
    session.flats.forEach((f) => {
      const { name, dir } = splitPath(f.path);
      out.push({
        key: f.path,
        kind: "entry",
        selected: session.selection.has(f.path),
        sizeBytes: f.size_bytes,
        name,
        path: dir,
        modDate: f.modified_date,
        onToggle: () => void ctrl.toggle(f.path),
      });
    });
    return out;
  }, [session.groups, session.flats, session.selection, tool, ctrl]);

  const hasResults = session.totalGroups > 0 || session.totalFlats > 0;

  // -style status line: "Found 50 big files with size 9.47 GiB in 85ms"
  const statusText = useMemo(() => {
    if (ctrl.error) return null;
    if (session.running) return null;
    if (!hasResults) return session.ticket ? "No results." : null;
    // The shell calls this hook for every view (`view as ToolId`); a leftover
    // session from a scan must not crash Organize/Settings with
    // `TOOL_LABELS["organize"].one`.
    const label = TOOL_LABELS[tool];
    if (!label) return null;
    const count = session.totalFlats > 0
      ? session.totalFlats
      : session.groups.reduce((s, g) => s + g.members.length, 0);
    const bytes =
      (ctrl.doneStats?.bytes ??
        session.groups.reduce((s, g) => s + g.members.reduce((x, m) => x + m.size_bytes, 0), 0) +
          session.flats.reduce((s, f) => s + f.size_bytes, 0));
    const elapsed = ctrl.elapsedMs != null ? ` in ${ctrl.elapsedMs}ms` : "";
    return `Found ${count} ${count === 1 ? label.one : label.many} with size ${formatBytes(bytes)}${elapsed}`;
  }, [ctrl.error, ctrl.doneStats, ctrl.elapsedMs, session, hasResults, tool]);

  return {
    rows,
    hasResults,
    statusText,
  };
}

/** Rendered by the shell's table region. */
export function ToolTable({ tool, ctrl }: { tool: ToolId; ctrl: ToolSessionController }) {
  const { rows, hasResults } = useToolViewData(tool, ctrl);
  const { session } = ctrl;
  return hasResults ? (
    <Table rows={rows} showThumbs={THUMB_TOOLS.has(tool)} />
  ) : (
    <div className="table-overlay">
      <img src="/media_org_logo.png" alt="" />
      <p className="empty-title">
        {session.running ? "Scanning…" : session.ticket ? "No results." : labelFor(tool)}
      </p>
      <p>
        Add folders in <b>Included Paths</b> below (or drag them onto the window), then press{" "}
        <b>Scan</b>.
      </p>
    </div>
  );
}

function labelFor(tool: ToolId): string {
  return TOOL_LABELS[tool].many;
}
