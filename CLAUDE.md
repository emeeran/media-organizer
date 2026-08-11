# Project Context: Spec-Driven Development (SDD)

## Tech Stack
- **Backend:** Python (FastAPI) managed via `uv`
- **Tooling:** ruff (lint), black (format), pytest + httpx (tests)

## Pipeline
Run `make help` for targets. Order: domain → reqs → spec → review (PASS required) → code → tests.
Optional: `make adr` proposes Architecture Decision Records after the spec.

## Conventions
- Execute anything under `backend/` with `uv run` (e.g. `uv run pytest`).
- The venv is `backend/.venv`; interpreter `backend/.venv/bin/python`.
- Pydantic v2 for schemas; standard FastAPI router patterns.
- Entrypoint is `backend/app.py` (a FastAPI `app` with a `/health` route already in place).
- Follow `prompts/` strictly. Do not invent requirements untraceable to an FR/NFR ID.
