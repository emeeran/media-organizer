import { useEffect, useState } from "react";
import { getSettings, type AppSettings } from "../api";
import About from "./About";

type Theme = "light" | "dark";

interface Props {
  theme: Theme;
  onTheme: (t: Theme) => void;
}

/** Settings tab: appearance (theme), app config (live allowed-roots), and the
 * About/dedication section (items 6/7). App-level config lives here; run-specific
 * options stay in the Duplicates and Organize tabs. */
export default function Settings({ theme, onTheme }: Props) {
  const [settings, setSettings] = useState<AppSettings | null>(null);
  useEffect(() => {
    let alive = true;
    getSettings()
      .then((s) => {
        if (alive) setSettings(s);
      })
      .catch(() => {
        /* backend not ready yet — leave blank */
      });
    return () => {
      alive = false;
    };
  }, []);

  return (
    <section className="settings">
      <div className="settings-block">
        <h3>Appearance</h3>
        <div className="seg" role="group" aria-label="Theme">
          <button
            type="button"
            className={"seg-btn" + (theme === "light" ? " active" : "")}
            onClick={() => onTheme("light")}
            aria-pressed={theme === "light"}
          >
            Light
          </button>
          <button
            type="button"
            className={"seg-btn" + (theme === "dark" ? " active" : "")}
            onClick={() => onTheme("dark")}
            aria-pressed={theme === "dark"}
          >
            Dark
          </button>
        </div>
      </div>

      <div className="settings-block">
        <h3>App</h3>
        <div className="settings-facts">
          <div>
            <span className="fact-label">Scannable roots (live)</span>
            <div className="roots">
              {settings === null ? (
                <span className="muted">Loading…</span>
              ) : settings.allowed_roots.length === 0 ? (
                <span className="muted">None — allowlist empty (sources refused)</span>
              ) : (
                settings.allowed_roots.map((r) => (
                  <code key={r} className="root-chip">
                    {r}
                  </code>
                ))
              )}
            </div>
          </div>
        </div>
      </div>

      <div className="settings-block">
        <h3>About</h3>
        <About />
      </div>
    </section>
  );
}
