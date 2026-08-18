// Shared icon set — 16×16 grid, stroke = currentColor (inherits theme).
// One component instead of ad-hoc emoji/text glyphs across the chrome.

export type IconName =
  | "chevron-down"
  | "chevron-up"
  | "chevron-right"
  | "close"
  | "plus"
  | "minus"
  | "star"
  | "star-filled"
  | "warning"
  | "sun"
  | "moon"
  | "coffee"
  | "drag"
  | "inbox"
  | "check"
  | "search"
  | "arrow-left"
  | "arrow-right-double";

const PATHS: Record<IconName, string> = {
  "chevron-down": "M4 6l4 4 4-4",
  "chevron-up": "M4 10l4-4 4 4",
  "chevron-right": "M6 4l4 4-4 4",
  close: "M4 4l8 8M12 4l-8 8",
  plus: "M8 4v8M4 8h8",
  minus: "M4 8h8",
  star: "M8 2.5l1.7 3.4 3.8.6-2.7 2.7.6 3.8L8 11.2l-3.4 1.8.6-3.8L2.5 6.5l3.8-.6z",
  "star-filled":
    "M8 2.5l1.7 3.4 3.8.6-2.7 2.7.6 3.8L8 11.2l-3.4 1.8.6-3.8L2.5 6.5l3.8-.6z",
  warning: "M8 2L14 13H2zM8 6v3M8 11.2v.1",
  sun: "M8 5.2A2.8 2.8 0 1 0 8 10.8 2.8 2.8 0 0 0 8 5.2zM8 1.5v1.6M8 12.9v1.6M1.5 8h1.6M12.9 8h1.6M3.4 3.4l1.1 1.1M11.5 11.5l1.1 1.1M12.6 3.4l-1.1 1.1M4.5 11.5l-1.1 1.1",
  moon: "M13 9.5A5.5 5.5 0 0 1 6.5 3 5.5 5.5 0 1 0 13 9.5z",
  coffee: "M3 5h8v5a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3zM11 6h1.5a1.5 1.5 0 1 1 0 3H11M3 15h9",
  drag: "M5 6h.01M5 10h.01M11 6h.01M11 10h.01M8 6h.01M8 10h.01",
  inbox: "M2 9l1.8-5h8.4L14 9M2 9v4h12V9M2 9h3l1 2h4l1-2h3",
  check: "M3.5 8.5l3 3 6-7",
  search: "M10.5 10.5L14 14M7 3.5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7z",
  "arrow-left": "M10 3L5 8l5 5",
  "arrow-right-double": "M4 3l5 5-5 5M9 3l5 5-5 5",
};

export default function Icon({
  name,
  size = 14,
  className,
}: {
  name: IconName;
  size?: number;
  className?: string;
}) {
  const filled = name === "star-filled";
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill={filled ? "currentColor" : "none"}
      stroke="currentColor"
      strokeWidth={filled ? 0 : 1.5}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={PATHS[name]} />
    </svg>
  );
}
