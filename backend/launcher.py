"""PyInstaller sidecar entry — runs the frozen FastAPI app on loopback.

Launched by the Tauri desktop shell at startup. Desktop defaults: `ALLOWED_ROOTS`
to the user's home plus removable mounts (/media, /mnt) — loopback-only remains
the security boundary — so any folder scans without server-side config. Port via
`MEDIA_ORG_PORT` (default 8765). Passes the ASGI app object to uvicorn (safer
frozen than the ``"app:app"`` import string).
"""

from __future__ import annotations

import os

# Desktop: allow the user's home plus removable mounts (/media, /mnt) by default,
# so NAS shares under ~ and USB/external drives scan without server-side config.
os.environ.setdefault(
    "ALLOWED_ROOTS",
    "|".join([os.path.expanduser("~"), "/media", "/mnt"]),
)

import uvicorn  # noqa: E402

import app  # noqa: E402  -- builds the FastAPI app + eagerly initializes state


def main() -> None:
    port = int(os.environ.get("MEDIA_ORG_PORT", "8765"))
    uvicorn.run(app.app, host="127.0.0.1", port=port, log_level="warning")


if __name__ == "__main__":
    main()
