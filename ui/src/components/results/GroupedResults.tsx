// Grouped results view: czkawka-style alternating group colors, per-member
// checkboxes + thumbnails, keeper star, reference items locked.
import { useMemo } from "react";
import { Virtuoso } from "react-virtuoso";
import type { DuplicateGroupPreview } from "../../types";
import Thumbnail from "../Thumbnail";

export interface GroupRow {
  key: string;
  group: DuplicateGroupPreview | null; // null = header spacer row
}

export default function GroupedResults({
  groups,
  selection,
  onToggle,
  referencePaths,
}: {
  groups: DuplicateGroupPreview[];
  selection: Set<string>;
  onToggle: (path: string) => void;
  referencePaths: Set<string>;
}) {
  const rows: GroupRow[] = useMemo(
    () =>
      groups.flatMap((g) => [
        { key: `${g.group_id}-h`, group: null },
        ...g.members.map((m) => ({
          key: `${g.group_id}:${m.path}`,
          group: g,
        })),
      ]),
    [groups]
  );

  return (
    <div className="grouped-results">
      <Virtuoso
        style={{ height: "100%" }}
        totalCount={rows.length}
        itemContent={(i) => {
          const row = rows[i];
          if (!row.group) {
            const g = groups.find((x) => `${x.group_id}-h` === row.key)!;
            return (
              <div className="group-header">
                <span className="group-badge">{g.members.length} files</span>
                <span className="group-fingerprint" title={g.fingerprint}>
                  {g.fingerprint}
                </span>
                <span className="group-dupes">{g.dupes.length} dupes</span>
              </div>
            );
          }
          const g = row.group;
          const member = g.members.find((m) => `${g.group_id}:${m.path}` === row.key)!;
          const isRef = referencePaths.has(member.path);
          const isKeeper = g.keeper_path === member.path;
          const checked = selection.has(member.path);
          return (
            <div className={`group-member${isKeeper ? " keeper" : ""}`}>
              <input
                type="checkbox"
                checked={checked}
                disabled={isRef}
                onChange={() => onToggle(member.path)}
                aria-label={`select ${member.path}`}
              />
              <Thumbnail path={member.path} isVideo={member.media_kind === "video"} />
              <div className="member-info">
                <span className="member-path" title={member.path}>
                  {member.path}
                </span>
                <span className="member-meta">
                  {(member.size_bytes / 1024 / 1024).toFixed(1)} MB
                  {member.capture_date ? ` · ${member.capture_date.slice(0, 10)}` : ""}
                  {isRef ? " · reference" : ""}
                </span>
              </div>
              {isKeeper && <span className="keeper-star" title="keeper">★</span>}
            </div>
          );
        }}
      />
    </div>
  );
}
