from __future__ import annotations

from pathlib import Path

from domain.model import (
    DuplicateGroup,
    Operation,
    OperationKind,
    OrganizationMode,
    RunConfig,
    _Item,
)
from domain.organization import organize_destination
from domain.ports import FilesystemGateway, Geocoder
from domain.selection import elect_keeper


def _split_name(filename: str) -> tuple[str, str]:
    """Return (stem, ext_raw) where ext preserves original case (§8.4.3)."""
    if "." in filename:
        stem, ext = filename.rsplit(".", 1)
        return stem, ext
    return filename, ""


def _resolve_collision(
    base_stem: str,
    ext_raw: str,
    directory: Path,
    used: set[str],
    gateway: FilesystemGateway,
) -> str:
    """Return a unique filename, appending `` (<c>)`` before the extension (FR-26).

    ``c`` starts at 2 and increments until the name is unique both across the Run
    (``used``) and against the live filesystem.
    """
    ext = f".{ext_raw}" if ext_raw else ""
    candidate = f"{base_stem}{ext}"
    c = 2
    full = str(directory / candidate)
    while full in used or gateway.exists(full):
        candidate = f"{base_stem} ({c}){ext}"
        full = str(directory / candidate)
        c += 1
    used.add(full)
    return candidate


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

    def make_move(
        src_item: _Item,
        dest_dir: Path,
        stem_token: str,
        group_id: str | None,
        dupe_label: str | None,
        is_keeper: bool,
    ) -> Operation:
        src_path = Path(src_item.path)
        stem, ext_raw = _split_name(src_path.name)
        final_stem = f"{stem}{stem_token}"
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

    # 2. Retained files: organize (mode != InPlace) or keep in place (FR-21).
    for it in retained:
        if config.organization_mode is OrganizationMode.IN_PLACE:
            ops.append(
                Operation(
                    seq=0,
                    kind=OperationKind.KEEP,
                    source=it.path,
                    destination=None,
                    media_kind=it.media_kind,
                    group_id=None,
                    dupe_label=None,
                    is_keeper=it.path in keeper_paths,
                    inverse_kind=OperationKind.KEEP,
                    inverse_source=None,
                    inverse_destination=None,
                )
            )
            continue
        dest_dir = organize_destination(
            it, root, config.organization_mode, config.date_granularity, geocoder
        )
        src_parent = Path(it.path).parent
        if dest_dir == src_parent:
            # Already organized in place → keep (no MOVE).
            ops.append(
                Operation(
                    seq=0,
                    kind=OperationKind.KEEP,
                    source=it.path,
                    destination=None,
                    media_kind=it.media_kind,
                    group_id=None,
                    dupe_label=None,
                    is_keeper=it.path in keeper_paths,
                    inverse_kind=OperationKind.KEEP,
                    inverse_source=None,
                    inverse_destination=None,
                )
            )
            continue
        ops.append(
            make_move(
                it, dest_dir, "", group_id=None, dupe_label=None, is_keeper=it.path in keeper_paths
            )
        )

    # 3. Dupes: flatten-relocate to quarantine with dupe label + collision (FR-23/25/26).
    for group in groups:
        for member in group.members:
            if member.path not in dupe_member_paths:
                continue
            token = labeled[member.path]
            dupe_label = token.strip()  # "dupe-<n>"
            src_path = Path(member.path)
            ops.append(
                make_move(
                    member, quarantine_dir, token, group.group_id, dupe_label, is_keeper=False
                )
            )

            # 4. Sidecar relocation (FR-27, A13).
            if config.sidecar_relocation:
                companions = _find_sidecars(src_path, config.sidecar_formats, gateway)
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
