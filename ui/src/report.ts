// Client-side scan-report generation. The full RunPreview already lives in
// frontend state after a scan, so reports (CSV / Markdown / JSON) are built and
// downloaded here — no backend round-trip, and they reflect any keeper overrides.

import type { RunPreview } from "./types";

export type ReportFormat = "csv" | "md" | "json";

export const REPORT_FORMATS: { key: ReportFormat; label: string; ext: string }[] = [
  { key: "csv", label: "CSV", ext: "csv" },
  { key: "md", label: "Markdown", ext: "md" },
  { key: "json", label: "JSON", ext: "json" },
];

const basename = (p: string) => p.split("/").pop() || p;

const humanSize = (b: number): string => {
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
  if (b < 1024 * 1024 * 1024) return `${(b / (1024 * 1024)).toFixed(1)} MB`;
  return `${(b / (1024 * 1024 * 1024)).toFixed(2)} GB`;
};

/** EXIF DateTimeOriginal arrives as "YYYY:MM:DD HH:MM:SS"; show just the date. */
const formatDate = (d: string | null): string => (d ? d.slice(0, 10).replace(/:/g, "-") : "—");

const stamp = (): string => new Date().toISOString().slice(0, 10);
const runShort = (id: string): string => id.slice(0, 8);

/** Map each source path → its planned move destination (dupes only). */
function destMap(p: RunPreview): Map<string, string> {
  const m = new Map<string, string>();
  for (const o of p.operations) {
    if (o.kind === "move" && o.destination) m.set(o.source, o.destination);
  }
  return m;
}

function summaryLine(p: RunPreview): string {
  const s = p.summary;
  return `${s.duplicate_groups} groups · ${s.keepers} keepers · ${s.dupes_to_quarantine} to quarantine · ${s.moves_planned} moves · ${s.unique_files} unique · ${p.inventory_count} scanned`;
}

/** Quote a CSV field if it contains a comma, quote, or newline. */
function csvField(v: string): string {
  return /[",\n]/.test(v) ? `"${v.replace(/"/g, '""')}"` : v;
}

export function buildCsv(p: RunPreview): string {
  const dest = destMap(p);
  const out: string[] = [
    "# Media Organizer scan report",
    `# Generated: ${stamp()}`,
    `# Run: ${p.run_id}`,
    `# Sources: ${p.source_trees.join(", ")}`,
    `# Summary: ${summaryLine(p)}`,
    "group,role,filename,path,size_bytes,size,capture_date,kind,destination",
  ];
  p.groups.forEach((g, i) => {
    for (const m of g.members) {
      out.push(
        [
          String(i + 1),
          m.path === g.keeper_path ? "keeper" : "dupe",
          basename(m.path),
          m.path,
          String(m.size_bytes),
          humanSize(m.size_bytes),
          formatDate(m.capture_date),
          m.media_kind,
          dest.get(m.path) ?? "",
        ]
          .map(csvField)
          .join(","),
      );
    }
  });
  if (p.skipped.length) {
    out.push(`# Skipped (${p.skipped.length})`);
    for (const sk of p.skipped) out.push(["skip", sk.path, sk.reason].map(csvField).join(","));
  }
  return out.join("\n") + "\n";
}

export function buildMarkdown(p: RunPreview): string {
  const dest = destMap(p);
  const out: string[] = [
    "# Media Organizer — Scan Report",
    "",
    `- **Run:** \`${runShort(p.run_id)}\``,
    `- **Generated:** ${stamp()}`,
    "- **Sources:**",
    ...p.source_trees.map((s) => `  - \`${s}\``),
    `- **Summary:** ${summaryLine(p)}`,
    "",
    "## Duplicate groups",
    "",
  ];
  p.groups.forEach((g, i) => {
    const keeper = g.members.find((m) => m.path === g.keeper_path);
    const dupes = g.members.filter((m) => m.path !== g.keeper_path);
    out.push(`### Group ${i + 1} — 1 keeper, ${g.dupes.length} to quarantine`, "");
    if (keeper) {
      out.push(
        `**Keeper:** \`${basename(keeper.path)}\` — ${humanSize(keeper.size_bytes)} · ${formatDate(keeper.capture_date)} · ${keeper.media_kind}`,
        `\`${keeper.path}\``,
        "",
      );
    }
    if (dupes.length) {
      out.push("**Dupes:**");
      for (const m of dupes) {
        const d = dest.get(m.path);
        out.push(
          `- \`${basename(m.path)}\` — ${humanSize(m.size_bytes)} · ${formatDate(m.capture_date)} · ${m.media_kind}${d ? ` → \`${d}\`` : ""}`,
        );
      }
    }
    out.push("");
  });
  if (p.skipped.length) {
    out.push(`## Skipped (${p.skipped.length})`, "");
    for (const sk of p.skipped) out.push(`- \`${sk.path}\` — ${sk.reason}`);
    out.push("");
  }
  return out.join("\n");
}

export function buildJson(p: RunPreview): string {
  return JSON.stringify(p, null, 2);
}

const MIME: Record<ReportFormat, string> = {
  csv: "text/csv;charset=utf-8",
  md: "text/markdown;charset=utf-8",
  json: "application/json;charset=utf-8",
};

/** Build the report for `fmt` from `preview` and trigger a browser/webview download. */
export function exportReport(p: RunPreview, fmt: ReportFormat): void {
  const meta = REPORT_FORMATS.find((f) => f.key === fmt)!;
  const content =
    fmt === "csv" ? buildCsv(p) : fmt === "md" ? buildMarkdown(p) : buildJson(p);
  const filename = `media-organizer-scan-${runShort(p.run_id)}-${stamp()}.${meta.ext}`;
  const blob = new Blob([content], { type: MIME[fmt] });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  URL.revokeObjectURL(url);
}
