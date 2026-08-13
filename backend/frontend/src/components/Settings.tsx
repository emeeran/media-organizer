import About from "./About";

type Theme = "light" | "dark";

interface Props {
  theme: Theme;
  onTheme: (t: Theme) => void;
}

/** Settings tab: appearance (theme), and the About/dedication section (items 6/7).
 * App-level config lives here; run-specific options stay in the Duplicates and
 * Organize tabs. */
export default function Settings({ theme, onTheme }: Props) {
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
        <h3>About</h3>
        <About />
      </div>
    </section>
  );
}
