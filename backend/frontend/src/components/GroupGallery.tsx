import type { DuplicateGroupPreview, Operation } from "../types";
import Thumbnail from "./Thumbnail";

const basename = (p: string) => p.split("/").pop() || p;

interface Props {
  groups: DuplicateGroupPreview[];
  operations: Operation[];
}

/** Renders each duplicate group as a row of thumbnails: keeper highlighted,
 * dupes badged with their planned quarantine destination. */
export default function GroupGallery({ groups, operations }: Props) {
  if (groups.length === 0) {
    return <p className="muted">No duplicate groups — every file is unique.</p>;
  }
  const destFor = (path: string) =>
    operations.find((o) => o.source === path && o.kind === "move")?.destination ?? null;
  const kindFor = (path: string) => operations.find((o) => o.source === path)?.media_kind;

  return (
    <div className="groups">
      {groups.map((g, i) => (
        <section key={g.group_id} className="group">
          <header>
            Group {i + 1} · 1 keeper kept, {g.dupes.length} to quarantine
          </header>
          <div className="members">
            {g.member_paths.map((p) => {
              const isKeeper = p === g.keeper_path;
              const dest = destFor(p);
              return (
                <div key={p} className={"member" + (isKeeper ? " keeper" : " dupe")}>
                  <Thumbnail path={p} isVideo={kindFor(p) === "video"} />
                  <div className="member-meta">
                    <span className="badge">{isKeeper ? "KEEPER" : "dupe"}</span>
                    <span className="path" title={p}>
                      {basename(p)}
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
      ))}
    </div>
  );
}
