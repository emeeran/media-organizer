# AI-Accelerated SDD Pipeline
#
# Stages run headless through the Claude Code CLI. CLAUDE_FLAGS auto-accepts
# file edits so each stage can write its artifact without prompting.
# Override it if you prefer, e.g.:   make spec CLAUDE_FLAGS="claude -p"
#
# Stage map: 1 domain · 2 reqs · 3 spec · 4 ADR(optional) · 5 review · 6 code · 7 tests
#
# Rust migration (ADRs 11-16): backend = Rust workspace, frontend = ui/.
# The Python backend/ tree is frozen as the behavioral oracle until cutover
# (M8), then deleted. Legacy targets: `make legacy-test`, `make legacy-sidecar`.

CLAUDE_FLAGS := claude -p --permission-mode acceptEdits

.PHONY: help setup domain reqs spec adr review code tests test run lint format clean all frontend-install frontend-build desktop legacy-test legacy-sidecar

help: ## Show available targets
	@awk 'BEGIN {FS = ":.*##"; printf "SDD Pipeline — make targets:\n\n"} /^[a-zA-Z_-]+:.*##/ { printf "  \033[36m%-8s\033[0m %s\n", $$1, $$2 }' $(MAKEFILE_LIST)

setup: ## Install/sync all dependencies (Rust workspace + frontend)
	cargo fetch
	cd ui && npm ci --no-audit --no-fund || npm install --no-audit --no-fund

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

test: ## Run the full test suite (Rust workspace + frontend typecheck)
	cargo test --workspace
	cd ui && npx tsc --noEmit

run: ## Run the desktop app in dev mode (Vite :5173 + in-process Rust backend)
	cargo tauri dev

lint: ## Lint / typecheck everything
	cargo clippy --workspace --all-targets -- -D warnings
	cd ui && npx tsc --noEmit

format: ## Format code
	cargo fmt --all
	cd ui && npx prettier --write src || true

frontend-install: ## Install the React frontend deps (ui/)
	cd ui && npm install --no-audit --no-fund

frontend-build: ## Build the React frontend into ui/dist
	cd ui && npm run build

desktop: frontend-build ## Build the desktop .deb (native Rust backend, no sidecar)
	cd src-tauri && cargo tauri build

legacy-test: ## Run the FROZEN Python oracle suite (deleted at cutover M8)
	cd backend && uv run pytest -v

legacy-sidecar: ## Freeze the legacy Python sidecar (frozen stack — cutover deletes this)
	cd backend && uv run pyinstaller --onefile --name media-organizer-backend \
		--collect-all av --collect-all rawpy --collect-all pillow_heif \
		--collect-all PIL --collect-all numpy --collect-all sqlalchemy --collect-all pydantic_core --collect-all reverse_geocoder \
		--collect-submodules fastapi --collect-submodules uvicorn --collect-submodules starlette \
		--collect-submodules pydantic --collect-submodules python_multipart \
		--distpath ../src-tauri/binaries --workpath /tmp/pyinstaller-build --specpath /tmp/pyinstaller-build \
		--clean --noconfirm launcher.py
	@cp src-tauri/binaries/media-organizer-backend \
		"src-tauri/binaries/media-organizer-backend-$$(rustc -vV | sed -n 's/host: //p')"

clean: ## Remove build/test caches only (never source or docs)
	@find . -path ./target -prune -o -path ./node_modules -prune -o \
		-type d \( -name '__pycache__' -o -name '.pytest_cache' -o -name '.mypy_cache' \) \
		-exec rm -rf {} + 2>/dev/null || true
	@echo "Cleaned build/test caches."

all: setup tests ## Full pipeline: setup -> domain -> ... -> code -> tests
	@printf '\n\033[0;32m✅ SDD pipeline complete.\033[0m\n'
