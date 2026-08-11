"""ID generation (leaf module; imported by both infra.jobs and app).

Kept separate so ``infra.jobs`` does not need to import the ``app`` composition
root (which would create a cycle) for the UUID generator used in planning.
"""

from __future__ import annotations

import uuid


def new_id() -> str:
    """A fresh UUIDv4 string (SPEC §3.1)."""
    return str(uuid.uuid4())
