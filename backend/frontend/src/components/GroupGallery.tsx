import { useState } from "react";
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

/** Duplicates view: each group as a compact row of thumbnails with a corner
 * KEEPER badge and one condensed metadata line (size · date · kind).
 * Destinations are intentionally omitted here — they belong to the Organize
 * tab's MovePlan. Non-keepers are clickable to override the keeper choice. */
export default function GroupGallery({ groups, runId, onReplanned }: Props) {
  const [pendingGroup, setPendingGroup] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);

  if (groups.length === 0) {
    return <p className="muted empty-inline">No duplicate groups — every file is unique.</p>;
  }

  const pick = async (groupId: string, path: string) => {
    if (!runId || pendingGroup) return;
    setErr(null);
    setPendingGroup(groupId);
    try {
      onReplanned(await overrideKeepers(runId, { [groupId]: path }));
    } catch (e) {
      setErr((e as ApiError).message);
    } finally {
      setPendingGroup(null);
    }
  };

  return (
    <div className="groups">
      {err && <div className="error">⚠ {err}</div>}
      {groups.map((g, i) => {
        const updating = pendingGroup === g.group_id;
        return (
          <section key={g.group_id} className="group">
            <header>
              <span className="group-idx">#{i + 1}</span>
              <span className="group-summary">
                1 keeper · {g.dupes.length} to quarantine
              </span>
              {updating && <span className="muted">· updating…</span>}
            </header>
            <div className="members">
              {g.members.map((m) => {
                const isKeeper = m.path === g.keeper_path;
                const clickable = !!runId && !isKeeper && !pendingGroup;
                return (
                  <div
                    key={m.path}
                    className={
                      "member" + (isKeeper ? " keeper" : " dupe") + (clickable ? " clickable" : "")
                    }
                    onClick={clickable ? () => pick(g.group_id, m.path) : undefined}
                    onKeyDown={
                      clickable
                        ? (e) => {
                            if (e.key === "Enter" || e.key === " ") {
                              e.preventDefault();
                              pick(g.group_id, m.path);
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
      })}
    </div>
  );
}
