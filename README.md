# media-organizer2

Built with the Spec-Driven Development (SDD) pipeline.
Configured for: **python**

## Quickstart
1. `make setup` — install/sync backend dependencies
2. Edit `raw_idea.txt` with your product idea
3. `make all` — run the pipeline: domain → requirements → spec → review → code → tests
4. `make test` — run the test suite
5. `make run` — start the dev server (it already serves `GET /health`)

> The pipeline stages (domain … code, tests) need the `claude` (Claude Code) CLI.
> Run `make help` to list all targets.
