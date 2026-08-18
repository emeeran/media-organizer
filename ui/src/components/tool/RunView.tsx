// Pipeline (duplicates/organize) content in the app shell. The scan
// preview renders as the unified 5-column table with keeper ★ (click to
// re-keep via override_keepers); the organize tab shows the move plan in the
// same row grammar.

import { useMemo } from "react";
import { overrideKeepers } from "../../api";
import type { RunPipeline } from "../../hooks/useRunPipeline";
import Table, { type KRow } from "../results/Table";
import MovePlan from "../MovePlan";
import HistoryView from "../HistoryView";

const splitPath = (p: string): { name: string; dir: string } => {
  const i = p.lastIndexOf("/");
  if (i <= 0) return { name: p, dir: "/" };
  return { name: p.slice(i + 1), dir: p.slice(0, i) };
};

export function useRunRows(run: RunPipeline, mode: "duplicates" | "organize"): KRow[] {
  return useMemo<KRow[]>(() => {
    if (!run.preview) return [];
    const out: KRow[] = [];
    const preview = run.preview;
    if (mode === "duplicates") {
      preview.groups.forEach((g, gi) => {
        out.push({
          key: `${g.group_id}-header`,
          kind: "group-header",
          selected: false,
          onToggle: () => {},
          groupInfo: `${g.members.length} files · ${g.dupes.length} to quarantine · ${g.fingerprint.slice(0, 24)}`,
          groupTint: gi % 2 === 1,
        });
        g.members.forEach((m) => {
          const { name, dir } = splitPath(m.path);
          out.push({
            key: m.path,
            kind: "entry",
            selected: false,
            keeper: m.path === g.keeper_path,
            onRekeeper:
              m.path === g.keeper_path
                ? undefined
                : () => {
                    void overrideKeepers(run.runId!, { [g.group_id]: m.path }).then(run.setPreview);
                  },
            sizeBytes: m.size_bytes,
            name,
            path: dir,
            modDate: m.capture_date,
            thumbPath: m.media_kind === "photo" ? m.path : undefined,
            onToggle: () => {},
          });
        });
      });
    } else {
      preview.operations.forEach((op) => {
        if (op.kind === "keep") return;
        const src = splitPath(op.source);
        const dst = op.destination ? splitPath(op.destination) : null;
        out.push({
          key: `${op.seq}`,
          kind: "entry",
          selected: false,
          sizeBytes: null,
          name: src.name,
          path: src.dir,
          modDate: null,
          groupInfo: dst ? `→ ${dst.dir}` : undefined,
          onToggle: () => {},
        });
      });
    }
    return out;
  }, [run.preview, run.runId, run.setPreview, mode]);
}

export function DuplicatesTable({ run }: { run: RunPipeline }) {
  const rows = useRunRows(run, "duplicates");
  return <Table rows={rows} showThumbs />;
}

export function OrganizeTable({ run }: { run: RunPipeline }) {
  const rows = useRunRows(run, "organize");
  // Table grammar keeps the 5-column  shape; MovePlan below gives the
  // per-group destination detail it had in the pre- Organize tab.
  return (
    <div className="organize-run">
      <div className="stat-strip">
        <span><b>{run.preview?.summary.moves_planned ?? 0}</b> moves</span>
        <span><b>{run.preview?.summary.dupes_to_quarantine ?? 0}</b> to quarantine</span>
        <span><b>{run.preview?.summary.keepers ?? 0}</b> keepers</span>
        <span className="muted"><b>{run.preview?.inventory_count ?? 0}</b> scanned</span>
      </div>
      <Table rows={rows} />
      {run.preview && (
        <div className="organize-moveplan">
          <h3>Move plan detail</h3>
          <MovePlan preview={run.preview} />
        </div>
      )}
      {run.lastBatch && (
        <div className="last-batch">
          Last batch <b>{run.lastBatch.state}</b> (seq {run.lastBatch.seq},{" "}
          {run.lastBatch.operations.length} ops).
        </div>
      )}
      <HistoryView />
    </div>
  );
}
