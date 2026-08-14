/** About tab: app identity, version, and the dedication (#11/#12). */
export default function About() {
  return (
    <section className="about">
      <div className="about-hero">
        <img src="/media_org_logo.png" alt="Media Organizer" />
        <div>
          <h1>Media Organizer</h1>
          <p className="version">Version 0.4.4</p>
          <p className="muted">
            A precision-first, fully local duplicate photo &amp; video organizer. Scan folders, find
            content-equivalent duplicates, keep the best, quarantine the rest — with a
            non-destructive preview → confirm → undo flow. Loopback-only; no cloud, no telemetry.
          </p>
        </div>
      </div>

      <dl className="about-facts">
        <div>
          <dt>Built with</dt>
          <dd>FastAPI · React · Tauri</dd>
        </div>
        <div>
          <dt>Safety</dt>
          <dd>Preview is side-effect-free; every batch is atomic and reversible.</dd>
        </div>
        <div>
          <dt>Scopes</dt>
          <dd>Your home, plus removable mounts (/media, /mnt).</dd>
        </div>
      </dl>

      <div className="dedication">
        <p className="dedication-line">Dedicated to Tariq Al Fayyad</p>
        <p className="production">A Dawnstar Production</p>
      </div>
    </section>
  );
}
