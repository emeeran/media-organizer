// Czkawka-style path configuration: included / excluded / reference directory
// lists with add/remove + drag-drop, extension filter, min size.
import { useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";

export interface PathConfig {
  included: string[];
  excluded: string[];
  reference: string[];
  minimalFileSize: number;
  extensions: string;
}

export const EMPTY_PATH_CONFIG: PathConfig = {
  included: [],
  excluded: [],
  reference: [],
  minimalFileSize: 1,
  extensions: "",
};

function DirList({
  title,
  dirs,
  color,
  onAdd,
  onRemove,
  placeholder,
}: {
  title: string;
  dirs: string[];
  color: "green" | "red" | "blue";
  onAdd: (path: string) => void;
  onRemove: (path: string) => void;
  placeholder: string;
}) {
  const [value, setValue] = useState("");
  const add = () => {
    const v = value.trim();
    if (v && !dirs.includes(v)) onAdd(v);
    setValue("");
  };
  return (
    <div className={`dir-list ${color}`} data-testid={`dir-${title.toLowerCase()}`}>
      <div className="dir-title">{title}</div>
      <div className="dir-add">
        <input
          value={value}
          placeholder={placeholder}
          onChange={(e) => setValue(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && add()}
        />
        <button onClick={add} aria-label={`add to ${title}`}>
          +
        </button>
      </div>
      <ul className="dir-entries">
        {dirs.map((d) => (
          <li key={d}>
            <span className="dir-path" title={d}>
              {d}
            </span>
            <button
              className="dir-remove"
              onClick={() => onRemove(d)}
              aria-label={`remove ${d}`}
            >
              ×
            </button>
          </li>
        ))}
        {dirs.length === 0 && <li className="dir-empty">—</li>}
      </ul>
    </div>
  );
}

export default function PathConfigPanel({
  config,
  onChange,
}: {
  config: PathConfig;
  onChange: (c: PathConfig) => void;
}) {
  const [dropTarget, setDropTarget] = useState<"included" | "excluded" | "reference" | null>(
    null
  );

  // Tauri drag-drop lands as absolute paths on the window (dragDropEnabled).
  useState(() => {
    const unlisten = getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type === "drop") {
          const paths = event.payload.paths;
          onChange({
            ...config,
            included: [
              ...config.included,
              ...paths.filter((p: string) => !config.included.includes(p)),
            ],
          });
        }
      })
      .catch(() => {});
    return unlisten;
  });
  void dropTarget;
  void setDropTarget;

  return (
    <section className="path-config" aria-label="directories">
      <div className="path-row">
        <DirList
          title="Included"
          color="green"
          dirs={config.included}
          onAdd={(p) => onChange({ ...config, included: [...config.included, p] })}
          onRemove={(p) =>
            onChange({ ...config, included: config.included.filter((d) => d !== p) })
          }
          placeholder="/path/to/photos"
        />
        <DirList
          title="Excluded"
          color="red"
          dirs={config.excluded}
          onAdd={(p) => onChange({ ...config, excluded: [...config.excluded, p] })}
          onRemove={(p) =>
            onChange({ ...config, excluded: config.excluded.filter((d) => d !== p) })
          }
          placeholder="/skip/this"
        />
        <DirList
          title="Reference"
          color="blue"
          dirs={config.reference}
          onAdd={(p) => onChange({ ...config, reference: [...config.reference, p] })}
          onRemove={(p) =>
            onChange({ ...config, reference: config.reference.filter((d) => d !== p) })
          }
          placeholder="/protected/originals"
        />
      </div>
      <div className="path-filters">
        <label className="filter-field">
          Min size (bytes)
          <input
            type="number"
            min={0}
            value={config.minimalFileSize}
            onChange={(e) =>
              onChange({ ...config, minimalFileSize: Number(e.target.value) || 0 })
            }
          />
        </label>
        <label className="filter-field">
          Extensions
          <input
            value={config.extensions}
            placeholder="jpg,png,mp4 — empty = all"
            onChange={(e) => onChange({ ...config, extensions: e.target.value })}
          />
        </label>
      </div>
      <p className="path-hint">
        Tip: drag folders onto the window to add them to Included. Reference
        folders are compared against but never selected for deletion.
      </p>
    </section>
  );
}
