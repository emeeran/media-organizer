// Active tool-session state: ticket, params, paged results, selection.
import { createContext, useCallback, useContext, useMemo, useState } from "react";
import type { ReactNode } from "react";
import type { DuplicateGroupPreview } from "../types";

export interface FlatResult {
  path: string;
  size_bytes: number;
  modified_date: number;
}

export interface ToolSessionState {
  ticket: string | null;
  running: boolean;
  groups: DuplicateGroupPreview[];
  flats: FlatResult[];
  totalGroups: number;
  totalFlats: number;
  selection: Set<string>;
}

export type ToolId =
  | "duplicates"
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
  | "big-files";

interface SessionCtx extends ToolSessionState {
  setSession: (s: Partial<ToolSessionState>) => void;
  toggle: (path: string) => void;
  setSelection: (sel: Set<string>) => void;
  reset: () => void;
}

const EMPTY: ToolSessionState = {
  ticket: null,
  running: false,
  groups: [],
  flats: [],
  totalGroups: 0,
  totalFlats: 0,
  selection: new Set(),
};

const Ctx = createContext<SessionCtx | null>(null);

export function SessionProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<ToolSessionState>(EMPTY);
  const setSession = useCallback(
    (patch: Partial<ToolSessionState>) => setState((s) => ({ ...s, ...patch })),
    []
  );
  const toggle = useCallback(
    (path: string) =>
      setState((s) => {
        const next = new Set(s.selection);
        if (!next.delete(path)) next.add(path);
        return { ...s, selection: next };
      }),
    []
  );
  const setSelection = useCallback((sel: Set<string>) => {
    setState((s) => ({ ...s, selection: sel }));
  }, []);
  const reset = useCallback(() => setState(EMPTY), []);
  const value = useMemo(
    () => ({ ...state, setSession, toggle, setSelection, reset }),
    [state, setSession, toggle, setSelection, reset]
  );
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useSession(): SessionCtx {
  const ctx = useContext(Ctx);
  if (!ctx) throw new Error("useSession outside SessionProvider");
  return ctx;
}
