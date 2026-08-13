import { useState } from "react";
import { overrideKeepers } from "../api";
import type { ApiError, DuplicateGroupPreview, Operation, RunPreview } from "../types";
import Thumbnail from "./Thumbnail";

const basename = (p: string) => p.split("/").pop() || p;
const dirname = (p: string) => p.split("/").slice(0, -1).join("/") || "/";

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
  operations: Operation[];
  runId: string | null;
  /** Called with the recomputed preview after a keeper override (#8). */
  onReplanned: (preview: RunPreview) => void;
}

/** Renders each duplicate group as a row of thumbnails with per-file metadata
 * (name, location, size, EXIF date). Non-keepers are clickable to override the
 * keeper choice (#8). */
export default function GroupGallery({ groups, operations, runId, onReplanned }: Props) {
  const [pendingGroup, setPendingGroup] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);

  if (groups.length === 0) {
    return <p className="muted">No duplicate groups — every file is unique.</p>;
  }

  const destFor = (path: string) =>
    operations.find((o) => o.source === path && o.kind === "move")?.destination ?? null;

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
              Group {i + 1} · 1 keeper kept, {g.dupes.length} to quarantine
              {updating && <span className="muted"> · updating…</span>}
            </header>
            <div className="members">
              {g.members.map((m) => {
                const isKeeper = m.path === g.keeper_path;
                const dest = destFor(m.path);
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
                    <Thumbnail path={m.path} isVideo={m.media_kind === "video"} />
                    <div className="member-meta">
                      <span className="badge">{isKeeper ? "KEEPER" : "dupe"}</span>
                      <span className="path" title={m.path}>
                        {basename(m.path)}
                      </span>
                      <span className="loc" title={dirname(m.path)}>
                        {dirname(m.path)}
                      </span>
                      <span className="meta-row">
                        <span>{humanSize(m.size_bytes)}</span>
                        <span className="dot">·</span>
                        <span>{formatDate(m.capture_date)}</span>
                        <span className="dot">·</span>
                        <span>{m.media_kind}</span>
                      </span>
                      {dest && (
                        <span className="dest" title={dest}>
                          → {basename(dest)}
                        </span>
                      )}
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
