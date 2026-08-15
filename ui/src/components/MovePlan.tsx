import { memo } from "react";
import type { RunPreview } from "../types";

const basename = (p: string) => p.split("/").pop() || p;

const humanSize = (b: number): string => {
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
  if (b < 1024 * 1024 * 1024) return `${(b / (1024 * 1024)).toFixed(1)} MB`;
  return `${(b / (1024 * 1024 * 1024)).toFixed(2)} GB`;
};

/** EXIF DateTimeOriginal arrives as "YYYY:MM:DD HH:MM:SS"; show just the date. */
const formatDate = (d: string | null): string => (d ? d.slice(0, 10).replace(/:/g, "-") : "—");

interface Props {
  preview: RunPreview;
}

/** Organization view of a previewed run: where each file goes. Per group, the
 * keeper (stays, or its organized destination) and each dupe's move target. */
function MovePlan({ preview }: Props) {
  if (preview.groups.length === 0) {
    return <p className="muted empty-inline">No moves planned — every file is unique.</p>;
  }

  const destFor = (path: string) =>
    preview.operations.find((o) => o.source === path && o.kind === "move")?.destination ?? null;

  return (
    <div className="groups">
      {preview.groups.map((g, i) => {
        const keeper = g.members.find((m) => m.path === g.keeper_path);
        const dupes = g.members.filter((m) => m.path !== g.keeper_path);
        const keeperDest = keeper ? destFor(keeper.path) : null;
        return (
          <section key={g.group_id} className="group">
            <header>
              <span className="group-idx">#{i + 1}</span>
              <span className="group-summary">
                1 keeper · {g.dupes.length} to move
              </span>
            </header>
            <ul className="moveplan">
              {keeper && (
                <li className="mp-row keeper">
                  <span className="mp-badge" title="Keeper">★</span>
                  <span className="mp-name" title={keeper.path}>
                    {basename(keeper.path)}
                  </span>
                  <span className="mp-meta">
                    {humanSize(keeper.size_bytes)} · {formatDate(keeper.capture_date)}
                  </span>
                  <span className={"mp-dest" + (keeperDest ? "" : " stays")} title={keeperDest ?? keeper.path}>
                    {keeperDest ? `→ ${keeperDest}` : "stays in place"}
                  </span>
                </li>
              )}
              {dupes.map((m) => {
                const d = destFor(m.path);
                return (
                  <li key={m.path} className="mp-row dupe">
                    <span className="mp-badge" aria-hidden="true">
                      ·
                    </span>
                    <span className="mp-name" title={m.path}>
                      {basename(m.path)}
                    </span>
                    <span className="mp-meta">
                      {humanSize(m.size_bytes)} · {formatDate(m.capture_date)}
                    </span>
                    <span className="mp-dest" title={d ?? ""}>
                      {d ? `→ ${d}` : "—"}
                    </span>
                  </li>
                );
              })}
            </ul>
          </section>
        );
      })}
    </div>
  );
}

export default memo(MovePlan);
