from __future__ import annotations

import os
from datetime import datetime
from typing import Any

from adapters.fingerprint import _try_import
from domain.model import GeoLocation, MediaKind, MediaMetadata
from domain.ports import FilesystemGateway


class PillowMetadataReader:
    """Photo MetadataReader (BC-7 ACL). capture date from EXIF DateTimeOriginal (§3.2)."""

    def __init__(self, gateway: FilesystemGateway) -> None:
        self._gateway = gateway
        self._pil_ok = (
            _try_import("PIL.Image") is not None and _try_import("PIL.ExifTags") is not None
        )

    def read(self, path: str, media_kind: MediaKind) -> MediaMetadata:
        size = self._gateway.size(path)
        mtime_dt = datetime.fromtimestamp(_safe_mtime(path)).replace(microsecond=0)
        if not self._pil_ok:
            return MediaMetadata(size_bytes=size, mtime=mtime_dt.isoformat())
        Image = _try_import("PIL.Image")
        ExifTags = _try_import("PIL.ExifTags")
        capture: str | None = None
        lat: float | None = None
        lon: float | None = None
        width: int | None = None
        height: int | None = None
        try:
            with Image.open(path) as img:
                width, height = img.size
                exif = img.getexif() if hasattr(img, "getexif") else {}
                dto_tag = None
                for tag, name in ExifTags.TAGS.items():
                    if name == "DateTimeOriginal":
                        dto_tag = tag
                        break
                if dto_tag and dto_tag in exif:
                    capture = _parse_exif_dt(exif[dto_tag])
                ifd = exif.get_ifd(ExifTags.IFD.GPSInfo) if hasattr(ExifTags, "IFD") else {}
                lat, lon = _parse_gps(ifd)
        except Exception:  # pragma: no cover — corrupt/unsupported
            return MediaMetadata(size_bytes=size, mtime=mtime_dt.isoformat())
        return MediaMetadata(
            capture_date=capture,
            geo=GeoLocation(latitude=lat, longitude=lon),
            size_bytes=size,
            width=width,
            height=height,
            mtime=mtime_dt.isoformat(),
        )


def _safe_mtime(path: str) -> float:
    try:
        return os.path.getmtime(path)
    except OSError:
        return 0.0


def _parse_exif_dt(value: str) -> str | None:
    # EXIF "YYYY:MM:DD HH:MM:SS" → ISO "YYYY-MM-DDTHH:MM:SS"
    try:
        return datetime.strptime(value, "%Y:%m:%d %H:%M:%S").isoformat()
    except (ValueError, TypeError):
        return None


def _parse_gps(ifd: dict[int, Any]) -> tuple[float | None, float | None]:
    if not ifd:
        return None, None
    try:
        PIL = _try_import("PIL")
        return (
            float(ifd[PIL.ExifTags.Base.GPSLatitude]) if 2 in ifd else None,
            float(ifd[PIL.ExifTags.Base.GPSLongitude]) if 4 in ifd else None,
        )
    except Exception:
        return None, None
