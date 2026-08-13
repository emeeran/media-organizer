# AI-Accelerated SDD Pipeline
#
# Stages run headless through the Claude Code CLI. CLAUDE_FLAGS auto-accepts
# file edits so each stage can write its artifact without prompting.
# Override it if you prefer, e.g.:   make spec CLAUDE_FLAGS="claude -p"
#
# Stage map: 1 domain · 2 reqs · 3 spec · 4 ADR(optional) · 5 review · 6 code · 7 tests

CLAUDE_FLAGS := claude -p --permission-mode acceptEdits

.PHONY: help setup domain reqs spec adr review code tests test run lint format clean all frontend-install frontend-build frontend-dev sidecar-build desktop

help: ## Show available targets
	@awk 'BEGIN {FS = ":.*##"; printf "SDD Pipeline — make targets:\n\n"} /^[a-zA-Z_-]+:.*##/ { printf "  \033[36m%-8s\033[0m %s\n", $$1, $$2 }' $(MAKEFILE_LIST)

setup: ## Install/sync backend dependencies (auto-detects stack)
	@if [ -f backend/pyproject.toml ]; then cd backend && uv sync; \
	elif [ -f backend/package.json ]; then cd backend && npm install --no-audit --no-fund; \
	elif [ -f backend/go.mod ]; then cd backend && go mod tidy; \
	else echo "No recognized backend in backend/" >&2; exit 1; fi

domain: ## Stage 1 - DOMAIN.md + CONTEXT_MAP.md from raw_idea.txt
	$(CLAUDE_FLAGS) "$$(cat prompts/p0_domain.txt)"

reqs: domain ## Stage 2 - REQUIREMENTS.md from the domain docs
	$(CLAUDE_FLAGS) "$$(cat prompts/p1_requirements.txt)"

spec: reqs ## Stage 3 - SPEC.md from requirements
	$(CLAUDE_FLAGS) "$$(cat prompts/p2_spec.txt)"

adr: spec ## Stage 4 - propose ADRs from SPEC.md (optional, not gated)
	@mkdir -p docs/04-design/adr
	$(CLAUDE_FLAGS) "$$(cat prompts/p4b_adr.txt)"

review: spec ## Stage 5 - PASS/FAIL gate on SPEC.md (blocks 'code' on FAIL)
	@mkdir -p docs/03-review
	$(CLAUDE_FLAGS) "$$(cat prompts/p3_review.txt)"
	@if head -n 1 docs/03-review/VERDICT.md 2>/dev/null | grep -qiE 'VERDICT:[[:space:]]*PASS'; then \
		touch docs/03-review/PASS; printf '\033[0;32m✓ Spec review PASSED.\033[0m\n'; \
	else \
		rm -f docs/03-review/PASS; \
		printf '\033[0;31m✗ Review did not PASS. Fix the blocking issues, re-run "make spec", then "make review".\033[0m\n' >&2; exit 1; \
	fi

code: review ## Stage 6 - implement SPEC.md (requires review PASS)
	$(CLAUDE_FLAGS) "$$(cat prompts/p4_code.txt)"

tests: code ## Stage 7 - generate a test suite from SPEC.md + the implementation
	$(CLAUDE_FLAGS) "$$(cat prompts/p5_tests.txt)"

test: ## Run the backend test suite (auto-detects stack)
	@if [ -f backend/pyproject.toml ]; then cd backend && uv run pytest -v; \
	elif [ -f backend/package.json ]; then cd backend && npx jest; \
	elif [ -f backend/go.mod ]; then cd backend && go test ./... -v; \
	else echo "No recognized backend in backend/" >&2; exit 1; fi

run: ## Start the dev server (auto-detects stack): py :8000 · node :3000 · go :8080
	@if [ -f backend/pyproject.toml ]; then cd backend && uv run uvicorn app:app --host 127.0.0.1 --reload --port 8000; \
	elif [ -f backend/package.json ]; then cd backend && npx ts-node src/app.ts; \
	elif [ -f backend/go.mod ]; then cd backend && go run ./cmd/api; \
	else echo "No recognized backend in backend/" >&2; exit 1; fi

frontend-install: ## Install the React frontend deps (backend/frontend)
	cd backend/frontend && npm install --no-audit --no-fund

frontend-build: ## Build the React frontend into backend/frontend/dist (served by FastAPI at /)
	cd backend/frontend && npm run build

frontend-dev: ## Vite dev server (:5173) — proxies API to the FastAPI loopback service on :8000
	cd backend/frontend && npm run dev

sidecar-build: ## Freeze the FastAPI backend into a PyInstaller onefile sidecar (for the desktop app)
	cd backend && uv run pyinstaller --onefile --name media-organizer-backend \
		--collect-all av --collect-all rawpy --collect-all pillow_heif \
		--collect-all PIL --collect-all numpy --collect-all sqlalchemy --collect-all pydantic_core --collect-all reverse_geocoder \
		--collect-submodules fastapi --collect-submodules uvicorn --collect-submodules starlette \
		--collect-submodules pydantic --collect-submodules python_multipart \
		--distpath ../src-tauri/binaries --workpath /tmp/pyinstaller-build --specpath /tmp/pyinstaller-build \
		--clean --noconfirm launcher.py
	@cp src-tauri/binaries/media-organizer-backend \
		"src-tauri/binaries/media-organizer-backend-$$(rustc -vV | sed -n 's/host: //p')"

desktop: sidecar-build ## Build the desktop .deb: rebuild frontend w/ sidecar URL, compile Tauri, bundle
	cd backend/frontend && VITE_API_BASE=http://127.0.0.1:8765 npm run build
	cd src-tauri && cargo tauri build

lint: ## Lint / typecheck (auto-detects stack)
	@if [ -f backend/pyproject.toml ]; then cd backend && uv run ruff check .; \
	elif [ -f backend/package.json ]; then cd backend && npx tsc --noEmit; \
	elif [ -f backend/go.mod ]; then cd backend && go vet ./...; \
	else echo "No recognized backend in backend/" >&2; exit 1; fi

format: ## Format code (Python: ruff --fix + black; others: no-op note)
	@if [ -f backend/pyproject.toml ]; then cd backend && uv run ruff check --fix . && uv run black .; \
	else echo "No auto-formatter configured for this stack."; fi

clean: ## Remove build/test caches only (never source or docs)
	@find backend \( -name .venv -o -name node_modules \) -prune -o \
		-type d \( -name '__pycache__' -o -name '.pytest_cache' -o -name '.mypy_cache' -o -name '.ruff_cache' \) \
		-exec rm -rf {} + 2>/dev/null || true
	@rm -rf backend/dist backend/htmlcov backend/.coverage 2>/dev/null || true
	@echo "Cleaned build/test caches."

all: setup tests ## Full pipeline: setup -> domain -> ... -> code -> tests
	@printf '\n\033[0;32m✅ SDD pipeline complete.\033[0m\n'
