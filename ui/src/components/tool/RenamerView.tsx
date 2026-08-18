// Renamer: pattern-based file renaming + MP3 tag editing.
// Patterns: "Title Edition/Vol Author.ext" presets or custom {tokens};
// {date} / {location} resolve from EXIF for media files, {title}/{author}
// from ID3 for MP3s or from the per-file table overrides.

import { useMemo, useState } from "react";
import {
  awaitOpDone,
  mp3List,
  mp3SetTags,
  renamePreview,
  renameRun,
  type Mp3Tags,
  type RenameOp,
  type RenameTags,
} from "../../api";
import type { ApiError } from "../../types";
import ToolPage from "./ToolPage";

const PRESETS: { label: string; pattern: string }[] = [
  { label: "Title Edition/Vol Author", pattern: "{title} {edition} - {author}" },
  { label: "Author - Title", pattern: "{author} - {title}" },
  { label: "Date Location", pattern: "{date} {location}" },
  { label: "Date Title", pattern: "{date} {title}" },
];

const TOKENS = ["{title}", "{edition}", "{author}", "{date}", "{location}", "{name}"];

type Tab = "pattern" | "mp3";

export default function RenamerView({
  included,
  disabled,
}: {
  included: string[];
  disabled?: boolean;
}) {
  const [tab, setTab] = useState<Tab>("pattern");
  const [err, setErr] = useState<string | null>(null);

  // ---- Pattern renaming ---- //
  const [pattern, setPattern] = useState("{title} {edition} - {author}");
  const [extensions, setExtensions] = useState("");
  const [tags, setTags] = useState<Record<string, RenameTags>>({});
  const [renames, setRenames] = useState<RenameOp[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [done, setDone] = useState<string | null>(null);

  // ---- MP3 tags ---- //
  const [mp3s, setMp3s] = useState<Mp3Tags[] | null>(null);
  const [edits, setEdits] = useState<Record<string, Mp3Tags>>({});
  const [tagBusy, setTagBusy] = useState(false);
  const [confirmTags, setConfirmTags] = useState(false);

  const roots = included;
  const lock = busy || disabled || roots.length === 0;

  const run = async <T,>(fn: () => Promise<T>): Promise<T | null> => {
    setBusy(true);
    setErr(null);
    try {
      return await fn();
    } catch (e) {
      setErr((e as ApiError).message);
      return null;
    } finally {
      setBusy(false);
    }
  };

  const preview = () =>
    void run(async () => {
      const exts = extensions
        ? extensions.split(",").map((s) => s.trim()).filter(Boolean)
        : undefined;
      const r = await renamePreview(roots, pattern, exts, tags);
      setRenames(r.renames);
      setDone(null);
    });

  const apply = async () => {
    if (!renames) return;
    setConfirming(false);
    setBusy(true);
    try {
      const started = await renameRun(renames);
      const s = (await awaitOpDone(started.op_id)) as {
        renamed?: number;
        failed?: number;
        error?: string;
      };
      if (s.error) setErr(s.error);
      else setDone(`✓ ${s.renamed ?? 0} renamed${s.failed ? `, ${s.failed} failed` : ""}.`);
      setRenames(null);
    } catch (e) {
      setErr((e as ApiError).message);
    } finally {
      setBusy(false);
    }
  };

  const loadMp3s = () =>
    void run(async () => {
      const r = await mp3List(roots);
      setMp3s(r.files);
      setEdits({});
    });

  const saveTags = async () => {
    if (!mp3s) return;
    const changed = mp3s
      .map((m) => ({ base: m, edit: edits[m.path] }))
      .filter(({ base, edit }) => edit && (
        edit.title !== base.title || edit.artist !== base.artist || edit.album !== base.album
      ))
      .map(({ base, edit }) => ({
        path: base.path,
        title: edit!.title ?? base.title,
        artist: edit!.artist ?? base.artist,
        album: edit!.album ?? base.album,
      }));
    setConfirmTags(false);
    setTagBusy(true);
    setErr(null);
    try {
      if (changed.length > 0) {
        const started = await mp3SetTags(changed);
        const s = (await awaitOpDone(started.op_id)) as { updated?: number; error?: string };
        if (s.error) setErr(s.error);
        else setDone(`✓ ${s.updated ?? changed.length} files tagged.`);
      }
      setMp3s(null);
      setEdits({});
    } catch (e) {
      setErr((e as ApiError).message);
    } finally {
      setTagBusy(false);
    }
  };

  const dirtyCount = useMemo(
    () =>
      (mp3s ?? []).filter((m) => {
        const e = edits[m.path];
        return e && (e.title !== m.title || e.artist !== m.artist || e.album !== m.album);
      }).length,
    [mp3s, edits]
  );

  return (
    <ToolPage
      title="Renamer"
      description="Pattern-based renaming with EXIF date/location and MP3 tag support. Sources: Included Paths."
    >
      <div className="mode-seg" role="radiogroup" aria-label="renamer mode">
        <button className={"mode-btn" + (tab === "pattern" ? " active" : "")} onClick={() => setTab("pattern")} aria-pressed={tab === "pattern"}>Pattern Rename</button>
        <button className={"mode-btn" + (tab === "mp3" ? " active" : "")} onClick={() => setTab("mp3")} aria-pressed={tab === "mp3"}>MP3 Tags</button>
      </div>

      {roots.length === 0 && (
        <p className="path-hint">Add folders in <b>Included Paths</b> below first.</p>
      )}
      {err && <div className="error">⚠ {err}</div>}
      {done && <div className="status">{done}</div>}

      {tab === "pattern" && (
        <>
          <div className="renamer-controls">
            <label className="filter-field">
              Pattern
              <input
                value={pattern}
                onChange={(e) => setPattern(e.target.value)}
                disabled={busy || disabled}
                placeholder="{title} {edition} - {author}"
              />
            </label>
            <label className="filter-field">
              Extensions (blank = all)
              <input
                value={extensions}
                onChange={(e) => setExtensions(e.target.value)}
                disabled={busy || disabled}
                placeholder="jpg,mp3,pdf"
              />
            </label>
            <button className="primary" disabled={lock} onClick={preview}>
              {busy ? "Scanning…" : "Preview"}
            </button>
            {renames && renames.length > 0 && (
              <button className="danger" disabled={lock} onClick={() => setConfirming(true)}>
                Rename {renames.length} file{renames.length === 1 ? "" : "s"}
              </button>
            )}
          </div>

          <div className="renamer-helpers">
            {PRESETS.map((p) => (
              <button key={p.label} className="rule-btn" disabled={busy} onClick={() => setPattern(p.pattern)} title={p.pattern}>
                {p.label}
              </button>
            ))}
            <span className="muted">Tokens:</span>
            {TOKENS.map((t) => (
              <code key={t} className="token-chip">{t}</code>
            ))}
          </div>

          {renames && renames.length > 0 && (
            <div className="rename-table">
              <div className="rename-head rename-row">
                <span>File</span><span>Title</span><span>Edition/Vol</span><span>Author</span><span>→ New name</span>
              </div>
              {renames.slice(0, 200).map((r) => {
                const nameIdx = r.path.lastIndexOf("/");
                const fname = r.path.slice(nameIdx + 1);
                const t = tags[r.path] ?? {};
                const setTag = (k: keyof RenameTags, v: string) =>
                  setTags((cur) => ({ ...cur, [r.path]: { ...t, [k]: v || undefined } }));
                return (
                  <div className="rename-row" key={r.path}>
                    <span className="rn-file" title={r.path}>{fname}</span>
                    <input value={t.title ?? ""} placeholder="title" onChange={(e) => setTag("title", e.target.value)} />
                    <input value={t.edition ?? ""} placeholder="vol/ed" onChange={(e) => setTag("edition", e.target.value)} />
                    <input value={t.author ?? ""} placeholder="author" onChange={(e) => setTag("author", e.target.value)} />
                    <span className="rn-new" title={r.note ?? ""}>{r.new_name}</span>
                  </div>
                );
              })}
              {renames.length > 200 && <div className="muted rename-more">… and {renames.length - 200} more</div>}
              <p className="path-hint">Edit the tag cells then press Preview again to re-render names.</p>
            </div>
          )}
          {renames && renames.length === 0 && <div className="status">Nothing to rename (names already match).</div>}
        </>
      )}

      {tab === "mp3" && (
        <>
          <div className="renamer-controls">
            <button className="ghost" disabled={lock} onClick={loadMp3s}>
              {busy ? "Scanning…" : "List MP3s"}
            </button>
            {mp3s && mp3s.length > 0 && dirtyCount > 0 && (
              <button className="primary" disabled={tagBusy} onClick={() => setConfirmTags(true)}>
                Save tags ({dirtyCount})
              </button>
            )}
            {mp3s && mp3s.length > 0 && (
              <button
                className="ghost"
                disabled={tagBusy}
                title="Rename MP3s from their tags using the pattern"
                onClick={async () => {
                  setTab("pattern");
                  setExtensions("mp3");
                  setPattern("{author} - {title}");
                }}
              >
                Rename from tags →
              </button>
            )}
          </div>
          {mp3s && mp3s.length > 0 && (
            <div className="rename-table">
              <div className="rename-head rename-row">
                <span>File</span><span>Title</span><span>Artist</span><span>Album</span><span>→ Tag preview</span>
              </div>
              {mp3s.slice(0, 200).map((m) => {
                const e = edits[m.path];
                const title = e?.title ?? m.title ?? "";
                const artist = e?.artist ?? m.artist ?? "";
                const album = e?.album ?? m.album ?? "";
                const nameIdx = m.path.lastIndexOf("/");
                const set = (k: "title" | "artist" | "album", v: string) =>
                  setEdits((cur) => ({
                    ...cur,
                    [m.path]: {
                      path: m.path,
                      title: e?.title ?? m.title,
                      artist: e?.artist ?? m.artist,
                      album: e?.album ?? m.album,
                      [k]: v,
                    },
                  }));
                return (
                  <div className="rename-row" key={m.path}>
                    <span className="rn-file" title={m.path}>{m.path.slice(nameIdx + 1)}</span>
                    <input value={title} onChange={(ev) => set("title", ev.target.value)} />
                    <input value={artist} onChange={(ev) => set("artist", ev.target.value)} />
                    <input value={album} onChange={(ev) => set("album", ev.target.value)} />
                    <span className="rn-new">{[artist, title].filter(Boolean).join(" - ") || "—"}</span>
                  </div>
                );
              })}
            </div>
          )}
          {mp3s && mp3s.length === 0 && <div className="status">No MP3s found.</div>}
        </>
      )}

      {confirming && renames && (
        <div className="modal-backdrop" role="dialog" aria-modal="true" onClick={() => setConfirming(false)}>
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <h3>Rename {renames.length} files?</h3>
            <p className="muted">In-place, same-directory renames; collisions are skipped.</p>
            <div className="modal-actions">
              <button className="ghost" onClick={() => setConfirming(false)}>Cancel</button>
              <button className="danger" onClick={() => void apply()}>Rename</button>
            </div>
          </div>
        </div>
      )}

      {confirmTags && (
        <div className="modal-backdrop" role="dialog" aria-modal="true" onClick={() => setConfirmTags(false)}>
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <h3>Write ID3 tags to {dirtyCount} files?</h3>
            <p className="muted">Audio streams untouched; only the tag frame is rewritten.</p>
            <div className="modal-actions">
              <button className="ghost" onClick={() => setConfirmTags(false)}>Cancel</button>
              <button className="primary" onClick={() => void saveTags()}>Save tags</button>
            </div>
          </div>
        </div>
      )}
    </ToolPage>
  );
}
