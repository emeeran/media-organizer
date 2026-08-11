"""media-organizer2 — composition root (FastAPI app factory, SPEC §2.2).

Wires the loopback-only FastAPI app: includes the ``api/`` routers, registers
the domain-error handler, and eagerly initialises runtime singletons so the app
works under ``TestClient`` without running the lifespan. All domain / adapter /
infra logic lives in the package modules; this file only assembles them.
"""

from __future__ import annotations

from fastapi import FastAPI, Request
from fastapi.responses import JSONResponse

from api.health import router as health_router
from api.history import router as history_router
from api.runs import router as runs_router
from api.undo import router as undo_router
from domain.model import Error, OrganizerError
from infra.runtime import initialize_state, lifespan


def create_app() -> FastAPI:
    application = FastAPI(
        title="media-organizer2",
        version="0.1.0",
        description="Local media organizer (loopback-only). See docs/02-spec/SPEC.md.",
        lifespan=lifespan,
    )
    application.include_router(health_router)
    application.include_router(runs_router)
    application.include_router(undo_router)
    application.include_router(history_router)

    @application.exception_handler(OrganizerError)
    async def _organizer_error_handler(_request: Request, exc: OrganizerError) -> JSONResponse:
        return JSONResponse(
            status_code=exc.http_status,
            content=Error(
                code=exc.code, message=exc.message, details=exc.details or None
            ).model_dump(),
        )

    return application


app = create_app()
initialize_state()  # eager init so TestClient works without the lifespan


if __name__ == "__main__":
    import uvicorn

    # NFR-7 / §2.1: loopback-only binding is the access-control boundary.
    uvicorn.run("app:app", host="127.0.0.1", port=8000, reload=False)
