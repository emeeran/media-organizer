// Theme selection + persistence (light / dark / sepia), lifted from App.tsx.
import { useEffect, useState } from "react";

export type Theme = "light" | "dark" | "sepia";

const THEME_KEY = "mo-theme";

function preferredTheme(): Theme {
  if (typeof window !== "undefined" && window.matchMedia) {
    return window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
  }
  return "dark";
}

export function useTheme() {
  const [theme, setTheme] = useState<Theme>(() => {
    const saved = localStorage.getItem(THEME_KEY);
    return saved === "light" || saved === "dark" || saved === "sepia"
      ? saved
      : preferredTheme();
  });

  // Apply + persist the theme (replaces the old ThemeToggle component).
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem(THEME_KEY, theme);
  }, [theme]);

  return { theme, setTheme };
}
