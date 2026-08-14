from __future__ import annotations

from pathlib import Path

from domain.model import (
    DuplicateGroup,
    Operation,
    OperationKind,
    OrganizationMode,
    RenameScheme,
    RunConfig,
    _Item,
    _parse_dt,
)
from domain.organization import organize_destination, sanitize_segment
from domain.ports import FilesystemGateway, Geocoder
from domain.selection import elect_keeper


def _split_name(filename: str) -> tuple[str, str]:
    """Return (stem, ext_raw) where ext preserves original case (§8.4.3)."""
    if "." in filename:
        stem, ext = filename.rsplit(".", 1)
        return stem, ext
    return filename, ""


def _norm_key(path: str) -> str:
    """Case-folded comparison key for destination uniqueness.

    SMB/CIFS destinations are case-insensitive: names differing only by case
    look distinct to a case-sensitive check but collide on disk. Folding the
    case for *collision bookkeeping only* (final names keep their original
    case) is safe on case-sensitive filesystems too — worst case an extra
    " (<c>)" suffix is appended.
    """
    return path.casefold()


def _resolve_collision(
    base_stem: str,
    ext_raw: str,
    directory: Path,
    used: set[str],
    gateway: FilesystemGateway,
) -> str:
    """Return a unique filename, appending `` (<c>)`` before the extension (FR-26).

    ``c`` starts at 2 and increments until the name is unique both across the Run
    (``used``, compared case-insensitively for SMB destinations) and against the
    live filesystem.
    """
    ext = f".{ext_raw}" if ext_raw else ""
    candidate = f"{base_stem}{ext}"
    c = 2
    full = str(directory / candidate)
    while _norm_key(full) in used or gateway.exists(full):
        candidate = f"{base_stem} ({c}){ext}"
        full = str(directory / candidate)
        c += 1
    used.add(_norm_key(full))
    return candidate


def _rename_key(
    item: _Item, scheme: RenameScheme, config: RunConfig, geocoder: Geocoder
) -> str | None:
    """Per-file rename key (items 9.4/9.5/9.6), or None to keep the original name.

    - DATE: ``"Oct 13 2026"`` from capture date (mtime fallback).
    - LOCATION: ``"<city> - <region>"`` from the offline geocoder.
    - CUSTOM: the user-supplied name (sanitized).
    - NONE / unresolvable → None.
    """
    if scheme is RenameScheme.DATE:
        dt = _parse_dt(item.capture_date) or _parse_dt(item.mtime)
        return dt.strftime("%b %d %Y") if dt else None
    if scheme is RenameScheme.LOCATION:
        if item.latitude is None or item.longitude is None:
            return None
        place = geocoder.reverse_place(item.latitude, item.longitude)
        if place is None:
            return None
        parts = [sanitize_segment(p) for p in (place.city, place.region) if p]
        return " - ".join(parts) if parts else None
    if scheme is RenameScheme.CUSTOM:
        name = (config.rename_custom_name or "").strip()
        return sanitize_segment(name) if name else None
    return None


def _keep_op(item: _Item, is_keeper: bool) -> Operation:
    return Operation(
        seq=0,
        kind=OperationKind.KEEP,
        source=item.path,
        destination=None,
        media_kind=item.media_kind,
        group_id=None,
        dupe_label=None,
        is_keeper=is_keeper,
        inverse_kind=OperationKind.KEEP,
        inverse_source=None,
        inverse_destination=None,
    )


def plan_operations(
    items: list[_Item],
    groups: list[DuplicateGroup],
    config: RunConfig,
    root: Path,
    gateway: FilesystemGateway,
    geocoder: Geocoder,
    forced_keepers: dict[str, str] | None = None,
) -> list[Operation]:
    """Build the validated, collision-free Operation batch (§8.4, §8.5, FR-28).

    Pure w.r.t. the gateway's *read* side (exists/list_dir) — no mutation occurs
    here (NFR-5). Determinism: members are path-sorted; operations are seq-sorted
    by source path (NFR-4).

    ``forced_keepers`` maps group_id → a member path the user manually chose as
    keeper (UI #8); it overrides the retention strategy for those groups.

    Renaming (items 9.4/9.5/9.6) applies to retained files only and composes with
    the folder ``organization_mode``; dupes keep their ``dupe-<n>`` label.
    """
    used: set[str] = set()  # global set of destination paths within this Run
    ops: list[Operation] = []

    keeper_paths: set[str] = set()
    dupe_member_paths: set[str] = set()
    labeled: dict[str, str] = {}  # member path -> " dupe-<n>" token

    quarantine_dir = root / config.dupes_found_dir  # FR-25 (flatten)

    # 1. Number dupes per group (FR-23/24, A4) and elect keepers (FR-12).
    for group in groups:
        forced = (forced_keepers or {}).get(group.group_id)
        keeper = elect_keeper(group, config.retention_strategy, forced_keeper_path=forced)
        keeper_paths.add(keeper.path)
        dupes = sorted((m for m in group.members if m.path != keeper.path), key=lambda m: m.path)
        for n, dupe in enumerate(dupes, start=1):
            token = f" dupe-{n}"
            labeled[dupe.path] = token
            dupe_member_paths.add(dupe.path)

    retained = [it for it in items if it.path not in dupe_member_paths]

    # 1b. Rename assignments (items 9.4/9.5/9.6): bucket by key, 2-digit per group.
    rename_stem: dict[str, str] = {}
    if config.rename_scheme is not RenameScheme.NONE:
        buckets: dict[str, list[_Item]] = {}
        for it in retained:
            key = _rename_key(it, config.rename_scheme, config, geocoder)
            if key is not None:
                buckets.setdefault(key, []).append(it)
        for key, members in buckets.items():
            # Deterministic, intuitive order: earliest capture date, then path.
            members.sort(key=lambda i: ((i.capture_date or i.mtime or ""), i.path))
            for n, it in enumerate(members, start=1):
                rename_stem[it.path] = f"{key} {n:02d}"

    def make_move(
        src_item: _Item,
        dest_dir: Path,
        *,
        stem_override: str | None = None,
        stem_token: str = "",
        group_id: str | None,
        dupe_label: str | None,
        is_keeper: bool,
    ) -> Operation:
        src_path = Path(src_item.path)
        stem, ext_raw = _split_name(src_path.name)
        final_stem = stem_override if stem_override is not None else f"{stem}{stem_token}"
        filename = _resolve_collision(final_stem, ext_raw, dest_dir, used, gateway)
        destination = str(dest_dir / filename)
        return Operation(
            seq=0,  # assigned globally below
            kind=OperationKind.MOVE,
            source=src_item.path,
            destination=destination,
            media_kind=src_item.media_kind,
            group_id=group_id,
            dupe_label=dupe_label,
            is_keeper=is_keeper,
            inverse_kind=OperationKind.MOVE,
            inverse_source=destination,
            inverse_destination=src_item.path,
        )

    # 2. Retained files: organize (mode, FR-21) + optional rename (items 9.3–9.6).
    in_place = config.organization_mode is OrganizationMode.IN_PLACE
    for it in retained:
        dest_dir = (
            Path(it.path).parent
            if in_place
            else organize_destination(
                it,
                root,
                config.organization_mode,
                config.date_granularity,
                geocoder,
                config.raw_formats,
            )
        )
        override = rename_stem.get(it.path)
        # No-op (KEEP) only when staying in the same dir AND not renamed.
        if dest_dir == Path(it.path).parent and override is None:
            ops.append(_keep_op(it, it.path in keeper_paths))
            continue
        ops.append(
            make_move(
                it,
                dest_dir,
                stem_override=override,
                group_id=None,
                dupe_label=None,
                is_keeper=it.path in keeper_paths,
            )
        )

    # 3. Dupes: flatten-relocate to quarantine with dupe label + collision (FR-23/25/26).
    for group in groups:
        for member in group.members:
            if member.path not in dupe_member_paths:
                continue
            token = labeled[member.path]
            dupe_label = token.strip()  # "dupe-<n>"
            ops.append(
                make_move(
                    member,
                    quarantine_dir,
                    stem_token=token,
                    group_id=group.group_id,
                    dupe_label=dupe_label,
                    is_keeper=False,
                )
            )

            # 4. Sidecar relocation (FR-27, A13).
            if config.sidecar_relocation:
                companions = _find_sidecars(Path(member.path), config.sidecar_formats, gateway)
                for sidecar_src in companions:
                    s_stem, s_ext = _split_name(Path(sidecar_src).name)
                    filename = _resolve_collision(
                        f"{s_stem}{token}", s_ext, quarantine_dir, used, gateway
                    )
                    destination = str(quarantine_dir / filename)
                    ops.append(
                        Operation(
                            seq=0,
                            kind=OperationKind.MOVE,
                            source=sidecar_src,
                            destination=destination,
                            media_kind=member.media_kind,
                            group_id=group.group_id,
                            dupe_label=dupe_label,
                            is_keeper=False,
                            inverse_kind=OperationKind.MOVE,
                            inverse_source=destination,
                            inverse_destination=sidecar_src,
                        )
                    )

    # 5. Deterministic seq order by source path (NFR-4).
    ops.sort(key=lambda o: o.source)
    for i, op in enumerate(ops):
        op.seq = i + 1
    return ops


def _find_sidecars(
    media_path: Path, sidecar_formats: list[str], gateway: FilesystemGateway
) -> list[str]:
    """Companions in the same dir, same stem, sidecar extension (FR-27, A13)."""
    stem, _ = _split_name(media_path.name)
    sidecar_exts = {e.lower() for e in sidecar_formats}
    try:
        names = gateway.list_dir(str(media_path.parent))
    except OSError:
        return []
    result: list[str] = []
    for name in names:
        n_stem, n_ext = _split_name(name)
        if n_stem == stem and n_ext.lower() in sidecar_exts:
            result.append(str(media_path.parent / name))
    return sorted(result)
