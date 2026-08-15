# Project Context: Spec-Driven Development (SDD)

## Tech Stack (Rust migration in progress — see ADRs 11–16)
- **Backend:** Rust workspace (`crates/mo-*` + `src-tauri` app crate), Tauri 2 in-process
  commands + events (no HTTP server, no sidecar after cutover)
- **Frontend:** React 19 + TypeScript + Vite in `ui/`
- **Scan engine:** `czkawka_core = "=12.0.1"` (exact pin; only `mo-tools` may see czkawka
  types). MSRV 1.94.1 enforced via `rust-toolchain.toml`
- **Persistence:** rusqlite (bundled) in `mo-store`; schema reused verbatim from the
  Python era + `tool_sessions`/`tool_results`
- **Legacy:** `backend/` (Python FastAPI) is frozen as the behavioral oracle and is
  deleted at cutover (M8). Run it with `uv run` until then.

## Pipeline
Run `make help` for targets. Order: domain → reqs → spec → review (PASS required) → code → tests.
Optional: `make adr` proposes Architecture Decision Records after the spec.

## Conventions
- Rust: `cargo test --workspace`, `cargo clippy --workspace --all-targets`; edition 2021.
- Frontend: `cd ui && npm run build` / `npx tsc --noEmit`.
- Dev run: `cargo tauri dev` (Vite dev server on :5173 + Rust backend in-process).
- Serde wire strings are a compatibility contract (`"Original"`, `"ByDate"`,
  `"Dedupe+Organize"`, …) — never rename them; presets and the SQLite `config_json`
  blobs depend on them.
- All filesystem mutations go through Operation batches (ADR-16 golden rule);
  never call czkawka's delete helpers.
- `mo-domain` stays pure (NFR-13): serde/serde_json/thiserror/chrono/uuid only.
- Follow `prompts/` strictly. Do not invent requirements untraceable to an FR/NFR ID
  (new work traces to FR-41+ in `docs/01-requirements/REQUIREMENTS-TOOLS.md`).
