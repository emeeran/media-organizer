# Phase 3 Style Plan (dry run) — 2026-08-16

Convention detection first (what the oldest hand-written files already do):
- Rust: rustfmt (no config file → defaults), `//!` module docs, `log::` crate
  (no println/eprintln outside tests — 2 test-only exceptions confirmed),
  thiserror enums with `code()`. **Wins: keep all.**
- TS/React: no prettier config → existing 2-space/printWidth-100 style;
  default exports for components; `⚠ ` prefix on error chips is the
  *established* pattern (6 components) — matches, don't strip.
- Arrows (`→`) in UI strings: pre-existing tone, keep.

| # | inconsistency | file(s) | winner & why |
|---|---|---|---|
| 1 | Two error-display idioms: `⚠ {err}` in 6 places vs bare `{error}` in HistoryView.tsx:24 | ui/src/components/HistoryView.tsx | `⚠ ` — majority + established |
| 2 | `src-tauri/src/lib.rs` uses `//` where every other crate uses `//!` for the module doc | src-tauri/src/lib.rs:1 | `//!` — crate-wide convention |
| 3 | Emit-result handling: `let _ = app.emit(...)` everywhere in tool_sessions.rs vs `.unwrap_or_else` nowhere — consistent already, but commands.rs mixes `let _ =` and direct `let _ =;` | commands.rs, tool_sessions.rs | `let _ =` (Tauri emit on a dead window can't be recovered; ignore uniformly) — already consistent, verify only |
| 4 | `Println/eprintln` in non-test migrate.rs path? — verified: only in `#[cfg(test)]` fns | — | no change (false alarm) |
| 5 | Rust test fakes: `MemGateway` duplicated across 3 domain test modules | batch.rs, disposition.rs, undo.rs tests | extract `pub(crate) mod test_support` in mo-domain — one fake, three importers |
| 6 | Import grouping: some files mix crate/std/external in one block (App.tsx grew organically) | ui/src/App.tsx | group: external → local (matches every other component) |
| 7 | `format.ts` created in Phase 2 lacks the header comment style of its neighbors | ui/src/format.ts | has it already (`// Shared display formatting…`) — no change |
| 8 | Comment `// Czkawka-style…` header tone in layout components vs `/** … */` JSDoc in results components | layout/*, results/* | keep as-is: single-line file headers in layout, JSDoc on exported symbols — this split is consistent within each dir |

**Rejected:** renaming `ToolRegistry`/`RunManager` (Manager suffix) — both are
genuinely registries/managers over mutable session maps; a rename is churn
without clarity. Stripping `⚠`/`→` glyphs — pre-existing tone (match, don't
sanitize). Collapsing crates/ — the 5-crate split is ADR-backed (NFR-13 purity
gate enforces mo-domain's), not enterprise scaffolding.

Apply scope: items 1, 2, 5, 6 only.
