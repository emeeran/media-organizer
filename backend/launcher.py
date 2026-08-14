"""PyInstaller sidecar entry — runs the frozen FastAPI app on loopback.

Launched by the Tauri desktop shell at startup. Desktop defaults: `ALLOWED_ROOTS`
to the user's home plus removable mounts (/media, /mnt) — loopback-only remains
the security boundary — so any folder scans without server-side config. Port via
`MEDIA_ORG_PORT` (default 8765); if it's busy, the next free port in 8766–8780
is chosen and reported on stdout + /settings (#10). Passes the ASGI app object
to uvicorn (safer frozen than the ``"app:app"`` import string).
"""

from __future__ import annotations

import os
import socket

# Desktop: allow the user's home plus removable mounts (/media, /mnt) by default,
# so NAS shares under ~ and USB/external drives scan without server-side config.
os.environ.setdefault(
    "ALLOWED_ROOTS",
    "|".join([os.path.expanduser("~"), "/media", "/mnt"]),
)

import uvicorn  # noqa: E402

import app  # noqa: E402  -- builds the FastAPI app + eagerly initializes state


def pick_port(preferred: int, lo: int = 8766, hi: int = 8780) -> int:
    """Return ``preferred`` if bindable, else the first free port in [lo, hi].

    Probing closes each socket; uvicorn rebinds immediately after (small race,
    #10 is a best-effort fallback for dev/second instances, not a guarantee).
    """
    for candidate in [preferred, *range(lo, hi + 1)]:
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
            s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            try:
                s.bind(("127.0.0.1", candidate))
            except OSError:
                continue
            return candidate
    raise SystemExit(f"no free port in {preferred},{lo}-{hi}")


def main() -> None:
    port = pick_port(int(os.environ.get("MEDIA_ORG_PORT", "8765")))
    os.environ["MEDIA_ORG_ACTUAL_PORT"] = str(port)
    print(f"MEDIA_ORG_PORT={port}", flush=True)  # shell/CI can read stdout
    uvicorn.run(app.app, host="127.0.0.1", port=port, log_level="warning")


if __name__ == "__main__":
    main()
