# Media Organizer

A fast, safety-first photo/video duplicate finder and organizer. Native Rust
core (czkawka-powered), Tauri 2 desktop app, React UI. Single process, no
server, fully offline.

Built with the Spec-Driven Development (SDD) pipeline. Requirements:
FR-1..40 (original spec) + FR-41..54 (Rust/czkawka addendum).

## What it does

**Duplicates** — exact (Blake3 + 4KB prehash + on-disk cache), perceptual
photos (gradient hash, sensitivity presets), similar videos (pure-Rust
audio/visual fingerprinting), same music (tag match).

**Organize** — ByDate / ByLocation (offline reverse geocoding) / ByExtension /
InPlace, with rename schemes (date / location / custom), sidecar relocation
(.xmp et al.), and atomic undoable moves.

**Clean** — empty folders/files, temporary files, invalid symlinks, broken
files, bad extensions, bad names, big files, EXIF strip (non-destructive).

**Safety model** (the point): every mutation is a validated, collision-free,
rollback-protected Operation batch, recorded append-only, undoable under LIFO
discipline with fingerprint refusal. Nothing is ever deleted in place —
"delete" means move to an undoable quarantine.

## Quickstart

```sh
make setup        # cargo fetch + npm install
make run          # cargo tauri dev
make test         # cargo test --workspace + tsc
make lint         # cargo clippy + tsc
make desktop      # .deb bundle (Depends: ffmpeg)
```

> The SDD pipeline stages (`make domain … make tests`) need the `claude`
> (Claude Code) CLI. Run `make help` for all targets.

## Architecture (v1.0)

```
crates/
  mo-domain/   pure logic — keeper election, planning, batches, undo (NFR-13)
  mo-tools/    czkawka_core wrappers, all 14 scan tools (MIT; ADR-12)
  mo-media/    EXIF (kamadak-exif), offline geocoder, thumbnails
  mo-store/    rusqlite — history/undo/presets + tool sessions (ADR-13)
  mo-runner/   run pipeline + filesystem gateway (Tauri-free)
src-tauri/     app: commands + events (ADR-11), allowlist (ADR-15)
ui/            React 19 + TS + Vite — czkawka-style shell
```

Legacy `~/.media-organizer/history.db` migrates forward automatically on
first launch (FR-53).

## Docs

- `docs/01-requirements/` — FR/NFR sets (incl. `REQUIREMENTS-TOOLS.md`)
- `docs/02-spec/SPEC.md` — algorithms and contracts
- `docs/04-design/adr/` — ADRs 01–16 (11–16 cover the Rust migration)
