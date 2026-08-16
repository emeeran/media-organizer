// Four-section health report (FR-45 composite).
export interface HealthData {
  scanned: number;
  zero_byte: string[];
  unreadable: string[];
  invalid_symlinks: string[];
  bad_extensions: { path: string; size_bytes: number }[];
}

function Section({
  title,
  items,
  emptyText,
}: {
  title: string;
  items: string[];
  emptyText: string;
}) {
  return (
    <section className="health-section">
      <h3>
        {title} <span className="health-count">{items.length}</span>
      </h3>
      {items.length === 0 ? (
        <p className="health-empty">{emptyText}</p>
      ) : (
        <ul className="health-list">
          {items.slice(0, 50).map((p) => (
            <li key={p} title={p}>
              {p}
            </li>
          ))}
          {items.length > 50 && <li>… {items.length - 50} more</li>}
        </ul>
      )}
    </section>
  );
}

export default function HealthDashboard({ data }: { data: HealthData }) {
  return (
    <div className="health-dashboard">
      <p className="health-summary">{data.scanned} issues found across 4 checks</p>
      <Section title="Zero-byte files" items={data.zero_byte} emptyText="No empty files." />
      <Section title="Unreadable / broken" items={data.unreadable} emptyText="All files readable." />
      <Section
        title="Invalid symlinks"
        items={data.invalid_symlinks}
        emptyText="All symlinks valid."
      />
      <Section
        title="Bad extensions"
        items={data.bad_extensions.map((b) => b.path)}
        emptyText="All extensions match content."
      />
    </div>
  );
}
