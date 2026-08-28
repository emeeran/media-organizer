// Tool sidebar: pinned flagship tool + one animated accordion drawer per
// category, live search filter, full keyboard navigation (↑↓ move, →/Enter
// open+select, ←/Esc collapse), resizable + collapsible (both persisted),
// and an icon-rail mode with category dividers. Original code (ADR-12).

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import Icon from "../common/Icon";

export type ToolKey =
  | "duplicates"
  | "organize"
  | "similar-images"
  | "similar-videos"
  | "same-music"
  | "empty-folders"
  | "empty-files"
  | "temporary-files"
  | "invalid-symlinks"
  | "broken-files"
  | "bad-extensions"
  | "bad-names"
  | "exif-remover"
  | "big-files"
  | "converter"
  | "clean-tools"
  | "renamer"
  | "dedication"
  | "history"
  | "settings";

interface Item {
  key: ToolKey;
  label: string;
  hint?: string;
  /** One-sentence description shown in the hover tooltip. */
  desc?: string;
  icon: string; // inline SVG path
}

const I = {
  copies: "M7 9a3 3 0 1 1 0-6 3 3 0 0 1 0 6zM17 9a3 3 0 1 1 0-6 3 3 0 0 1 0 6zM7 21a3 3 0 1 1 0-6 3 3 0 0 1 0 6zM17 21a3 3 0 1 1 0-6 3 3 0 0 1 0 6z",
  folder: "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7z",
  chart: "M4 20V10M10 20V4M16 20v-6M22 20H2",
  file: "M14 3v5h5M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8l-5-5z",
  clock: "M12 7v5l3 3M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0z",
  img: "M3 5h18v14H3zM8.5 11a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3zM21 15l-5-5L5 21",
  video: "M23 7l-7 5 7 5V7zM14 5H3a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2V7a2 2 0 0 0-2-2z",
  music: "M9 18V5l12-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM21 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0z",
  link: "M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71",
  broken: "M8.5 2 6 5l4 2-3 4 4 2-2 4 5 3 2-5h4l-3-5 3-3-4-3 2-4z",
  ext: "M14 3v5h5M10 13l7-7M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8l-5-5zM10 13H7m3 4H7",
  name: "M4 7V4h16v3M9 20h6M12 4v16",
  eye: "M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8zM12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z",
  box: "M21 8 12 3 3 8v8l9 5 9-5V8zM3 8l9 5 9-5M12 13v8",
  swap: "M17 1l4 4-4 4M3 5h18M7 23l-4-4 4-4M21 19H3",
  broom: "M19.4 9.6 14 4.2 4.2 14l5.4 5.4 9.8-9.8zM14 4.2 18.6 8.8M3 21l3.5-3.5",
  undo: "M3 7v6h6M21 17a9 9 0 0 0-15-6.7L3 13",
  candle: "M12 2c2 3 3 4.5 3 6a3 3 0 1 1-6 0c0-1.5 1-3 3-6zM9 14v8M15 14v8M7 22h10M9 11c-1.5 1-2 2-2 3M15 11c1.5 1 2 2 2 3",
  gear: "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z",
};

// Core flows stay pinned above the drawers; everything else lives in a
// collapsed-by-default category drawer. The eight "Clean" tools are split
// by intent (free space vs. integrity) so no drawer lists more than four.
const PINNED: Item[] = [
  { key: "duplicates", label: "Duplicate Files", desc: "Find byte-identical and visually similar files, pick keepers, quarantine the rest (undoable)", icon: I.copies },
  { key: "organize", label: "Organize Files", desc: "Plan and apply a folder reorganization for your media (preview → confirm → undo)", icon: I.box },
];

const CATEGORIES: { title: string; icon: string; tools: Item[] }[] = [
  {
    title: "Find Similar",
    icon: I.img,
    tools: [
      { key: "similar-images", label: "Similar Images", desc: "Perceptually similar photos — catches re-saves, edits and rescales, not just exact copies", icon: I.img },
      { key: "similar-videos", label: "Similar Videos", desc: "Visually similar videos via audio/visual fingerprinting", icon: I.video },
      { key: "same-music", label: "Music Duplicates", hint: "Same Music", desc: "Duplicate music tracks matched by artist/title/album tags", icon: I.music },
    ],
  },
  {
    title: "Free Up Space",
    icon: I.chart,
    tools: [
      { key: "big-files", label: "Big Files", desc: "List the N largest files under the scanned folders", icon: I.chart },
      { key: "empty-folders", label: "Empty Folders", desc: "Find empty directories you can delete", icon: I.folder },
      { key: "empty-files", label: "Empty Files", desc: "Find zero-byte files", icon: I.file },
      { key: "temporary-files", label: "Temporary Files", desc: "Find temp/junk files (lock files, partials, caches)", icon: I.clock },
    ],
  },
  {
    title: "Check Health",
    icon: I.broken,
    tools: [
      { key: "broken-files", label: "Broken Files", desc: "Find files that fail to open/decode (corrupt media)", icon: I.broken },
      { key: "invalid-symlinks", label: "Invalid Symlinks", desc: "Find symlinks pointing at missing targets", icon: I.link },
      { key: "bad-extensions", label: "Bad Extensions", desc: "Find files whose content doesn't match their extension", icon: I.ext },
      { key: "bad-names", label: "Bad Names", desc: "Find files with problematic names, then fix them with the sanitizer styles", icon: I.name },
    ],
  },
  {
    title: "Convert & Fix",
    icon: I.swap,
    tools: [
      { key: "converter", label: "Converter", hint: "PNG · HEIC · JPG", desc: "Convert images between PNG, JPG and HEIC (batch, reversible via keep-originals)", icon: I.swap },
      { key: "exif-remover", label: "Exif Remover", desc: "Strip EXIF metadata by writing cleaned copies to a folder — originals untouched", icon: I.eye },
      { key: "renamer", label: "Renamer", hint: "patterns · tags", desc: "Rename files by pattern ({title} {author} {date} {location}) with MP3 tag editing", icon: I.name },
      { key: "clean-tools", label: "Clean Tools", hint: "dirs · health · names", desc: "Empty-dir cleanup, library health check, filename sanitizer", icon: I.broom },
    ],
  },
  {
    title: "App",
    icon: I.gear,
    tools: [
      { key: "history", label: "History & Undo", desc: "Browse past operation batches and undo them", icon: I.undo },
      { key: "dedication", label: "Dedication", desc: "In loving remembrance of Tariq Al Fayad (1997–2020)", icon: I.candle },
      { key: "settings", label: "Settings", desc: "App settings, themes, presets and maintenance", icon: I.gear },
    ],
  },
];

const WIDTH_KEY = "mo-sidebar-w";
const COLLAPSE_KEY = "mo-sidebar-collapsed";
const MIN_W = 190;
const MAX_W = 420;
const RAIL_W = 54;

function PathIcon({ d, className }: { d: string; className?: string }) {
  return (
    <svg
      className={className}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.7"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={d} />
    </svg>
  );
}

function ItemBtn({
  item,
  active,
  onSelect,
  compact,
  focused,
  onFocus,
}: {
  item: Item;
  active: boolean;
  onSelect: (t: ToolKey) => void;
  compact?: boolean;
  focused?: boolean;
  onFocus?: () => void;
}) {
  return (
    <button
      type="button"
      className={
        "sidebar-item" +
        (active ? " active" : "") +
        (compact ? " compact" : "") +
        (focused ? " focused" : "")
      }
      onClick={() => onSelect(item.key)}
      onFocus={onFocus}
      title={item.desc ? `${item.label}\n${item.desc}` : item.label}
      data-tool={item.key}
    >
      {compact && <PathIcon d={item.icon} />}
      {!compact && <span className="tool-label">{item.label}</span>}
      {compact && active && <span className="rail-dot" aria-hidden="true" />}
    </button>
  );
}

export default function ToolSidebar({
  active,
  onSelect,
}: {
  active: ToolKey;
  onSelect: (t: ToolKey) => void;
}) {
  const [width, setWidth] = useState<number>(() => {
    const saved = Number(localStorage.getItem(WIDTH_KEY));
    return saved >= MIN_W && saved <= MAX_W ? saved : 232;
  });
  const [collapsed, setCollapsed] = useState<boolean>(
    () => localStorage.getItem(COLLAPSE_KEY) === "1"
  );
  // Which category drawers are open (accordion; multiple may be open).
  // Everything starts COLLAPSED — the de-cluttered default is the two pinned
  // flows plus five quiet drawer headers. Key bumped to v2 so pre-revamp
  // persisted "everything open" state doesn't resurrect itself.
  const [openCats, setOpenCats] = useState<Set<string>>(() => {
    try {
      const saved = localStorage.getItem("mo-sidebar-cats-v2");
      if (saved) return new Set(JSON.parse(saved) as string[]);
    } catch { /* fall through */ }
    return new Set();
  });
  const [query, setQuery] = useState("");
  // Rail mode: which category's flyout drawer is open (hover/click).
  const [flyout, setFlyout] = useState<string | null>(null);
  const flyoutTimer = useRef<number | null>(null);
  const dragRef = useRef<{ startX: number; startW: number } | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  // Persist width + collapse + open categories.
  useEffect(() => {
    localStorage.setItem(WIDTH_KEY, String(width));
  }, [width]);
  useEffect(() => {
    localStorage.setItem(COLLAPSE_KEY, collapsed ? "1" : "0");
  }, [collapsed]);
  useEffect(() => {
    localStorage.setItem("mo-sidebar-cats-v2", JSON.stringify([...openCats]));
  }, [openCats]);

  // Keyboard shortcut: Ctrl/Cmd+K focuses the tool filter.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setCollapsed(false);
        searchRef.current?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const onPointerDown = useCallback((e: React.PointerEvent) => {
    e.preventDefault();
    dragRef.current = { startX: e.clientX, startW: width };
    (e.target as HTMLElement).setPointerCapture(e.pointerId);
  }, [width]);

  const onPointerMove = useCallback((e: React.PointerEvent) => {
    if (!dragRef.current) return;
    const next = dragRef.current.startW + (e.clientX - dragRef.current.startX);
    setWidth(Math.min(MAX_W, Math.max(MIN_W, next)));
  }, []);

  const onPointerUp = useCallback(() => {
    dragRef.current = null;
  }, []);

  const activeCategory = CATEGORIES.find((c) => c.tools.some((t) => t.key === active));
  const isCatOpen = (title: string) =>
    !!query || openCats.has(title) || activeCategory?.title === title;
  const toggleCat = (title: string) =>
    setOpenCats((cur) => {
      const next = new Set(cur);
      if (next.has(title)) next.delete(title);
      else next.add(title);
      return next;
    });

  // Search: filter tools across categories (label + hint); categories with
  // no matches hide entirely.
  const q = query.trim().toLowerCase();
  const filtered = useMemo(
    () =>
      CATEGORIES.map((c) => ({
        ...c,
        tools: q
          ? c.tools.filter(
              (t) =>
                t.label.toLowerCase().includes(q) ||
                (t.hint ?? "").toLowerCase().includes(q)
            )
          : c.tools,
      })).filter((c) => c.tools.length > 0),
    [q]
  );
  const matchCount = filtered.reduce((s, c) => s + c.tools.length, 0);
  const pinnedVisible = !q || PINNED.some((t) => t.label.toLowerCase().includes(q));

  // Keyboard navigation across the flattened visible tool list.
  const flatKeys = useMemo(() => {
    const ks: ToolKey[] = [];
    if (pinnedVisible) for (const t of PINNED) ks.push(t.key);
    for (const c of filtered) for (const t of c.tools) ks.push(t.key);
    return ks;
  }, [filtered, pinnedVisible]);
  const [focusIdx, setFocusIdx] = useState(-1);
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (flatKeys.length === 0) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      setFocusIdx((i) => {
        const next = e.key === "ArrowDown" ? i + 1 : i - 1;
        return (next + flatKeys.length) % flatKeys.length;
      });
    } else if ((e.key === "Enter" || e.key === " ") && focusIdx >= 0) {
      e.preventDefault();
      onSelect(flatKeys[focusIdx]);
    } else if (e.key === "Escape") {
      setQuery("");
      setFocusIdx(-1);
    }
  };

  const w = collapsed ? RAIL_W : width;

  return (
    <nav
      className={"tool-sidebar" + (collapsed ? " collapsed" : "")}
      aria-label="Tools"
      style={{ width: w, minWidth: w, maxWidth: w }}
      onKeyDown={onKeyDown}
    >
      <div className="sidebar-brand">
        <img
          src="media_org_logo.png"
          alt="Media Organizer"
          className="brand-mark brand-logo"
          draggable={false}
        />
        {!collapsed && <span className="brand-name">Media Organizer</span>}
        {!collapsed && (
          <button
            type="button"
            className="sidebar-collapse-btn"
            onClick={() => setCollapsed(true)}
            aria-label="Collapse sidebar to icon rail"
            title="Collapse sidebar (icon rail)"
          >
            <Icon name="arrow-left" size={12} />
          </button>
        )}
      </div>
      {collapsed && (
        <button
          type="button"
          className="sidebar-collapse-btn expand"
          onClick={() => setCollapsed(false)}
          aria-label="Expand sidebar"
          title="Expand sidebar"
        >
          <Icon name="arrow-right-double" size={12} />
        </button>
      )}

      {!collapsed && (
        <div className="sidebar-search" role="search">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" aria-hidden="true">
            <circle cx="11" cy="11" r="7" />
            <path d="m21 21-4.3-4.3" />
          </svg>
          <input
            ref={searchRef}
            value={query}
            placeholder="Filter tools…"
            onChange={(e) => {
              setQuery(e.target.value);
              setFocusIdx(-1);
            }}
            aria-label="Filter tools"
          />
          <kbd title="Keyboard shortcut">⌘K</kbd>
          {query && (
            <button
              type="button"
              className="search-clear"
              onClick={() => setQuery("")}
              aria-label="Clear filter"
            >
              ×
            </button>
          )}
        </div>
      )}

      <div className="sidebar-scroll" role="tree">
        {pinnedVisible &&
          PINNED.map((t) => (
            <ItemBtn
              key={t.key}
              item={t}
              active={active === t.key}
              onSelect={onSelect}
              compact={collapsed}
              focused={focusIdx === flatKeys.indexOf(t.key)}
            />
          ))}

        {filtered.map((cat) => {
          const open = isCatOpen(cat.title);
          const containsActive = cat.tools.some((t) => t.key === active);

          // Rail mode: one icon per category; hover/click opens a flyout
          // drawer with the labelled tools. Nothing is laid out flat.
          if (collapsed) {
            return (
              <div
                key={cat.title}
                className={"rail-cat" + (flyout === cat.title ? " open" : "")}
                onMouseEnter={() => {
                  if (flyoutTimer.current) window.clearTimeout(flyoutTimer.current);
                  setFlyout(cat.title);
                }}
                onMouseLeave={() => {
                  flyoutTimer.current = window.setTimeout(
                    () => setFlyout((f) => (f === cat.title ? null : f)),
                    180
                  );
                }}
              >
                <button
                  type="button"
                  className={
                    "rail-cat-btn" +
                    (containsActive ? " has-active" : "") +
                    (flyout === cat.title ? " open" : "")
                  }
                  onClick={() => setFlyout((f) => (f === cat.title ? null : cat.title))}
                  aria-label={`${cat.title} tools`}
                  aria-expanded={flyout === cat.title}
                >
                  <PathIcon d={cat.icon} />
                </button>
                {flyout === cat.title && (
                  <div className="rail-flyout" role="menu" aria-label={cat.title}>
                    <p className="rail-flyout-title">{cat.title}</p>
                    {cat.tools.map((t) => (
                      <button
                        key={t.key}
                        type="button"
                        role="menuitem"
                        className={"flyout-item" + (active === t.key ? " active" : "")}
                        title={t.desc ? `${t.label}\n${t.desc}` : t.label}
                        onClick={() => {
                          setFlyout(null);
                          onSelect(t.key);
                        }}
                      >
                        <PathIcon d={t.icon} />
                        <span className="tool-label">{t.label}</span>
                      </button>
                    ))}
                  </div>
                )}
              </div>
            );
          }

          return (
            <div key={cat.title} className={"sidebar-drawer" + (open ? " open" : "")}>
              <button
                type="button"
                className={"sidebar-drawer-toggle" + (containsActive ? " has-active" : "")}
                onClick={() => toggleCat(cat.title)}
                aria-expanded={open}
              >
                <PathIcon d={cat.icon} className="drawer-icon" />
                <span className="tool-label">{cat.title}</span>
                <span className="drawer-count">{cat.tools.length}</span>
                <span className="drawer-caret" aria-hidden="true">
                  <Icon name="chevron-down" size={10} />
                </span>
              </button>
              <div className={"sidebar-drawer-body" + (open ? "" : " hidden")}>
                {open && cat.tools.map((t) => (
                  <ItemBtn
                    key={t.key}
                    item={t}
                    active={active === t.key}
                    onSelect={onSelect}
                    focused={focusIdx === flatKeys.indexOf(t.key)}
                  />
                ))}
              </div>
            </div>
          );
        })}

        {!collapsed && q && matchCount === 0 && !pinnedVisible && (
          <p className="search-empty">No tools match “{query}”.</p>
        )}
      </div>

      {!collapsed && (
        <div
          className="sidebar-resizer"
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize sidebar"
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
        />
      )}
    </nav>
  );
}
