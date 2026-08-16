// Shared display formatting — one copy, imported everywhere.

export const basename = (p: string) => p.split("/").pop() || p;

export const humanSize = (b: number): string => {
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
  if (b < 1024 * 1024 * 1024) return `${(b / (1024 * 1024)).toFixed(1)} MB`;
  return `${(b / (1024 * 1024 * 1024)).toFixed(2)} GB`;
};

export const formatDate = (d: string | null): string =>
  d ? d.slice(0, 10).replace(/:/g, "-") : "—";
