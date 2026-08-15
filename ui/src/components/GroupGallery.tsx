import { memo, useCallback, useRef, useState } from "react";
import { Virtuoso } from "react-virtuoso";
import { overrideKeepers } from "../api";
import type { ApiError, DuplicateGroupPreview, RunPreview } from "../types";
import Thumbnail from "./Thumbnail";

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
  groups: DuplicateGroupPreview[];
  runId: string | null;
  /** Called with the recomputed preview after a keeper override (#8). */
  onReplanned: (preview: RunPreview) => void;
}

interface RowProps {
  group: DuplicateGroupPreview;
  index: number;
  runId: string | null;
  anyPending: boolean;
  isPending: boolean;
  onPick: (groupId: string, path: string) => void;
}

/** One duplicate group. Memoized with a value comparator so a keeper override
 * (which rebuilds every group object) only re-renders the group whose keeper
 * changed — not the visible window (#9b). */
const GroupRow = memo(
  function GroupRow({ group, index, runId, anyPending, isPending, onPick }: RowProps) {
    return (
      <section className="group">
        <header>
          <span className="group-idx">#{index + 1}</span>
          <span className="group-summary">
            1 keeper · {group.dupes.length} to quarantine
          </span>
          {isPending && <span className="muted">· updating…</span>}
        </header>
        <div className="members">
          {group.members.map((m) => {
            const isKeeper = m.path === group.keeper_path;
            const clickable = !!runId && !isKeeper && !anyPending;
            return (
              <div
                key={m.path}
                className={
                  "member" + (isKeeper ? " keeper" : " dupe") + (clickable ? " clickable" : "")
                }
                onClick={clickable ? () => onPick(group.group_id, m.path) : undefined}
                onKeyDown={
                  clickable
                    ? (e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          onPick(group.group_id, m.path);
                        }
                      }
                    : undefined
                }
                role={clickable ? "button" : undefined}
                tabIndex={clickable ? 0 : undefined}
                aria-label={clickable ? `Keep ${basename(m.path)} instead` : undefined}
                title={clickable ? "Click to keep this file instead" : undefined}
              >
                <div className="thumb-wrap">
                  <Thumbnail path={m.path} isVideo={m.media_kind === "video"} />
                  {isKeeper && (
                    <span className="thumb-badge" title="Keeper">
                      ★
                    </span>
                  )}
                  {clickable && <span className="keep-overlay">Keep</span>}
                </div>
                <div className="member-meta">
                  <span className="name" title={m.path}>
                    {basename(m.path)}
                  </span>
                  <span className="meta">
                    {humanSize(m.size_bytes)} · {formatDate(m.capture_date)} · {m.media_kind}
                  </span>
                </div>
              </div>
            );
          })}
        </div>
      </section>
    );
  },
  (prev, next) =>
    prev.index === next.index &&
    prev.runId === next.runId &&
    prev.anyPending === next.anyPending &&
    prev.isPending === next.isPending &&
    prev.group.keeper_path === next.group.keeper_path &&
    prev.group.dupes.length === next.group.dupes.length &&
    prev.group.member_paths.join("\n") === next.group.member_paths.join("\n"),
);

/** Duplicates view: compact thumbnail rows windowed via react-virtuoso so
 * hundreds of groups stay smooth (only visible rows are in the DOM, #8).
 * Destinations live in the Organize tab's MovePlan. Non-keepers are clickable
 * to override the keeper choice (#8). */
function GroupGallery({ groups, runId, onReplanned }: Props) {
  const [pendingGroup, setPendingGroup] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  // Ref guard so the stable `pick` callback can reject concurrent overrides
  // without depending on `pendingGroup` (which would destabilize it).
  const pendingRef = useRef<string | null>(null);

  const pick = useCallback(
    async (groupId: string, path: string) => {
      if (!runId || pendingRef.current) return;
      pendingRef.current = groupId;
      setErr(null);
      setPendingGroup(groupId);
      try {
        onReplanned(await overrideKeepers(runId, { [groupId]: path }));
      } catch (e) {
        setErr((e as ApiError).message);
      } finally {
        pendingRef.current = null;
        setPendingGroup(null);
      }
    },
    [runId, onReplanned],
  );

  if (groups.length === 0) {
    return <p className="muted empty-inline">No duplicate groups — every file is unique.</p>;
  }

  return (
    <div className="gallery-wrap">
      {err && <div className="error">⚠ {err}</div>}
      <Virtuoso
        className="groups-virtuoso"
        data={groups}
        itemContent={(i, g) => (
          <GroupRow
            group={g}
            index={i}
            runId={runId}
            anyPending={!!pendingGroup}
            isPending={pendingGroup === g.group_id}
            onPick={pick}
          />
        )}
      />
    </div>
  );
}

export default memo(GroupGallery);
