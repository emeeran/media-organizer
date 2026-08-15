// Czkawka-style tool sidebar: grouped tool selector + app views.
// UX concept replicated from czkawka/Krokiet; all code original (ADR-12 GPL boundary).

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
  | "history"
  | "settings";

interface Group {
  title: string;
  tools: { key: ToolKey; label: string; hint?: string }[];
}

const GROUPS: Group[] = [
  {
    title: "Duplicates",
    tools: [
      { key: "duplicates", label: "Find Duplicates", hint: "Combined run" },
      { key: "similar-images", label: "Similar Images" },
      { key: "similar-videos", label: "Similar Videos" },
      { key: "same-music", label: "Same Music" },
    ],
  },
  {
    title: "Organize",
    tools: [
      { key: "organize", label: "Organize Files" },
      { key: "exif-remover", label: "Exif Remover", hint: "Non-destructive" },
    ],
  },
  {
    title: "Clean",
    tools: [
      { key: "empty-folders", label: "Empty Folders" },
      { key: "empty-files", label: "Empty Files" },
      { key: "temporary-files", label: "Temporary Files" },
      { key: "invalid-symlinks", label: "Invalid Symlinks" },
      { key: "broken-files", label: "Broken Files" },
      { key: "bad-extensions", label: "Bad Extensions" },
      { key: "bad-names", label: "Bad Names" },
      { key: "big-files", label: "Big Files" },
    ],
  },
  {
    title: "App",
    tools: [
      { key: "history", label: "History & Undo" },
      { key: "settings", label: "Settings" },
    ],
  },
];

export default function ToolSidebar({
  active,
  onSelect,
}: {
  active: ToolKey;
  onSelect: (t: ToolKey) => void;
}) {
  return (
    <nav className="tool-sidebar" aria-label="Tools">
      <div className="sidebar-brand">
        <span className="brand-mark">MO</span>
        <span className="brand-name">Media Organizer</span>
      </div>
      {GROUPS.map((g) => (
        <div key={g.title} className="sidebar-group">
          <div className="sidebar-group-title">{g.title}</div>
          {g.tools.map((t) => (
            <button
              key={t.key}
              className={`sidebar-tool${active === t.key ? " active" : ""}`}
              onClick={() => onSelect(t.key)}
            >
              <span className="tool-label">{t.label}</span>
              {t.hint && <span className="tool-hint">{t.hint}</span>}
            </button>
          ))}
        </div>
      ))}
    </nav>
  );
}
