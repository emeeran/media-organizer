//! Disposition planning — port of `backend/domain/disposition.py`
//! (§8.4, §8.5, FR-21..28). Builds the validated, collision-free Operation
//! batch. Pure w.r.t. the gateway's *read* side — no mutation occurs here
//! (NFR-5). Determinism: members are path-sorted; operations are seq-sorted
//! by source path (NFR-4).

use crate::gateway::{FilesystemGateway, Geocoder};
use crate::item::{month_abbrev, parse_dt, DuplicateGroup, Item};
use crate::model::{Operation, OperationKind, RenameScheme, RunConfig};
use crate::naming::{resolve_collision, split_name};
use crate::organize::{organize_destination, sanitize_segment};
use crate::selection::elect_keeper;
use chrono::Datelike;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Per-file rename key (items 9.4/9.5/9.6), or None to keep the original name.
///
/// - Date: `"Oct 13 2026"` from capture date (mtime fallback).
/// - Location: `"<city> - <region>"` from the offline geocoder.
/// - Custom: the user-supplied name (sanitized).
/// - None / unresolvable → keep original name.
fn rename_key(
    item: &Item,
    scheme: RenameScheme,
    config: &RunConfig,
    geocoder: &dyn Geocoder,
) -> Option<String> {
    match scheme {
        RenameScheme::Date => {
            let dt = parse_dt(item.capture_date.as_deref())
                .or_else(|| parse_dt(item.mtime.as_deref()))?;
            Some(format!(
                "{} {:02} {}",
                month_abbrev(dt.month()),
                dt.day(),
                dt.year()
            ))
        }
        RenameScheme::Location => {
            let (lat, lon) = (item.latitude?, item.longitude?);
            let place = geocoder.reverse_place(lat, lon)?;
            let parts: Vec<String> = [place.city.as_deref(), place.region.as_deref()]
                .into_iter()
                .flatten()
                .filter(|p| !p.is_empty())
                .map(sanitize_segment)
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(" - "))
            }
        }
        RenameScheme::Custom => {
            let name = config.rename_custom_name.as_deref().unwrap_or("").trim();
            if name.is_empty() {
                None
            } else {
                Some(sanitize_segment(name))
            }
        }
        RenameScheme::None => None,
    }
}

fn keep_op(item: &Item, is_keeper: bool) -> Operation {
    Operation {
        seq: 0,
        kind: OperationKind::Keep,
        source: item.path.clone(),
        destination: None,
        media_kind: item.media_kind,
        group_id: None,
        dupe_label: None,
        is_keeper,
        inverse_kind: OperationKind::Keep,
        inverse_source: None,
        inverse_destination: None,
        dest_size_at_exec: None,
        dest_fingerprint_at_exec: None,
    }
}

struct MakeMove<'a> {
    used: &'a mut HashSet<String>,
    gateway: &'a dyn FilesystemGateway,
}

/// Group linkage attached to a planned move (kept as one arg to stay under the
/// clippy argument budget).
#[derive(Default, Clone, Copy)]
struct MoveTags<'g> {
    stem_override: Option<&'g str>,
    stem_token: &'g str,
    group_id: Option<&'g str>,
    dupe_label: Option<&'g str>,
    is_keeper: bool,
}

impl<'a> MakeMove<'a> {
    fn make(&mut self, src_item: &Item, dest_dir: &Path, tags: MoveTags<'_>) -> Operation {
        let src_path = Path::new(&src_item.path);
        let file_name = src_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let (stem, ext_raw) = split_name(&file_name);
        let final_stem = match tags.stem_override {
            Some(o) => o.to_string(),
            None => format!("{stem}{}", tags.stem_token),
        };
        let filename = resolve_collision(&final_stem, ext_raw, dest_dir, self.used, self.gateway);
        let destination = dest_dir.join(&filename).to_string_lossy().to_string();
        Operation {
            seq: 0, // assigned globally at the end
            kind: OperationKind::Move,
            source: src_item.path.clone(),
            destination: Some(destination.clone()),
            media_kind: src_item.media_kind,
            group_id: tags.group_id.map(String::from),
            dupe_label: tags.dupe_label.map(String::from),
            is_keeper: tags.is_keeper,
            inverse_kind: OperationKind::Move,
            inverse_source: Some(destination),
            inverse_destination: Some(src_item.path.clone()),
            dest_size_at_exec: None,
            dest_fingerprint_at_exec: None,
        }
    }
}

/// Build the validated, collision-free Operation batch (§8.4, §8.5, FR-28).
///
/// `forced_keepers` maps group_id → a member path the user manually chose as
/// keeper (UI #8); it overrides the retention strategy for those groups.
///
/// Renaming (items 9.4/9.5/9.6) applies to retained files only and composes
/// with the folder `organization_mode`; dupes keep their `dupe-<n>` label.
pub fn plan_operations(
    items: &[Item],
    groups: &[DuplicateGroup],
    config: &RunConfig,
    root: &Path,
    gateway: &dyn FilesystemGateway,
    geocoder: &dyn Geocoder,
    forced_keepers: Option<&HashMap<String, String>>,
) -> Vec<Operation> {
    let mut used: HashSet<String> = HashSet::new(); // global destinations this Run
    let mut ops: Vec<Operation> = Vec::new();

    let mut keeper_paths: HashSet<String> = HashSet::new();
    let mut dupe_member_paths: HashSet<String> = HashSet::new();
    let mut labeled: HashMap<String, String> = HashMap::new(); // path → " dupe-<n>"

    let quarantine_dir: PathBuf = root.join(&config.dupes_found_dir); // FR-25 (flatten)

    // 1. Number dupes per group (FR-23/24, A4) and elect keepers (FR-12).
    for group in groups {
        let forced = forced_keepers.and_then(|f| f.get(&group.group_id)).cloned();
        let keeper = elect_keeper(group, config.retention_strategy, forced.as_deref());
        keeper_paths.insert(keeper.path.clone());
        let mut dupes: Vec<&Item> = group
            .members
            .iter()
            .filter(|m| m.path != keeper.path)
            .collect();
        dupes.sort_by(|a, b| a.path.cmp(&b.path));
        for (n, dupe) in dupes.iter().enumerate() {
            let token = format!(" dupe-{}", n + 1);
            labeled.insert(dupe.path.clone(), token);
            dupe_member_paths.insert(dupe.path.clone());
        }
    }

    let retained: Vec<&Item> = items
        .iter()
        .filter(|it| !dupe_member_paths.contains(&it.path))
        .collect();

    // 1b. Rename assignments (items 9.4/9.5/9.6): bucket by key, 2-digit per group.
    let mut rename_stem: HashMap<String, String> = HashMap::new();
    if config.rename_scheme != RenameScheme::None {
        let mut buckets: HashMap<String, Vec<&Item>> = HashMap::new();
        for it in &retained {
            if let Some(key) = rename_key(it, config.rename_scheme, config, geocoder) {
                buckets.entry(key).or_default().push(it);
            }
        }
        for (key, mut members) in buckets {
            // Deterministic, intuitive order: earliest capture date, then path.
            members.sort_by(|a, b| {
                let ka = a
                    .capture_date
                    .clone()
                    .or_else(|| a.mtime.clone())
                    .unwrap_or_default();
                let kb = b
                    .capture_date
                    .clone()
                    .or_else(|| b.mtime.clone())
                    .unwrap_or_default();
                ka.cmp(&kb).then_with(|| a.path.cmp(&b.path))
            });
            for (n, it) in members.iter().enumerate() {
                rename_stem.insert(it.path.clone(), format!("{key} {:02}", n + 1));
            }
        }
    }

    // 2. Retained files: organize (mode, FR-21) + optional rename (items 9.3–9.6).
    let in_place = config.organization_mode == crate::model::OrganizationMode::InPlace;
    {
        let mut mm = MakeMove {
            used: &mut used,
            gateway,
        };
        for it in &retained {
            let dest_dir = if in_place {
                Path::new(&it.path)
                    .parent()
                    .unwrap_or(Path::new(""))
                    .to_path_buf()
            } else {
                organize_destination(
                    it,
                    root,
                    config.organization_mode,
                    config.date_granularity,
                    geocoder,
                    &config.raw_formats,
                )
            };
            let override_stem = rename_stem.get(&it.path).cloned();
            // No-op (KEEP) only when staying in the same dir AND not renamed.
            if dest_dir == Path::new(&it.path).parent().unwrap_or(Path::new(""))
                && override_stem.is_none()
            {
                ops.push(keep_op(it, keeper_paths.contains(&it.path)));
                continue;
            }
            let op = mm.make(
                it,
                &dest_dir,
                MoveTags {
                    stem_override: override_stem.as_deref(),
                    stem_token: "",
                    group_id: None,
                    dupe_label: None,
                    is_keeper: keeper_paths.contains(&it.path),
                },
            );
            ops.push(op);
        }

        // 3. Dupes: flatten-relocate to quarantine with dupe label + collision
        //    (FR-23/25/26).
        for group in groups {
            for member in &group.members {
                let Some(token) = labeled.get(&member.path) else {
                    continue;
                };
                let dupe_label = token.trim().to_string(); // "dupe-<n>"
                ops.push(mm.make(
                    member,
                    &quarantine_dir,
                    MoveTags {
                        stem_override: None,
                        stem_token: token,
                        group_id: Some(&group.group_id),
                        dupe_label: Some(&dupe_label),
                        is_keeper: false,
                    },
                ));

                // 4. Sidecar relocation (FR-27, A13).
                if config.sidecar_relocation {
                    let companions =
                        find_sidecars(Path::new(&member.path), &config.sidecar_formats, gateway);
                    for sidecar_src in companions {
                        let sc_name = Path::new(&sidecar_src)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        let (s_stem, s_ext) = split_name(&sc_name);
                        let base = format!("{s_stem}{token}");
                        let filename =
                            resolve_collision(&base, s_ext, &quarantine_dir, mm.used, gateway);
                        let destination =
                            quarantine_dir.join(&filename).to_string_lossy().to_string();
                        ops.push(Operation {
                            seq: 0,
                            kind: OperationKind::Move,
                            source: sidecar_src.clone(),
                            destination: Some(destination.clone()),
                            media_kind: member.media_kind,
                            group_id: Some(group.group_id.clone()),
                            dupe_label: Some(dupe_label.clone()),
                            is_keeper: false,
                            inverse_kind: OperationKind::Move,
                            inverse_source: Some(destination),
                            inverse_destination: Some(sidecar_src),
                            dest_size_at_exec: None,
                            dest_fingerprint_at_exec: None,
                        });
                    }
                }
            }
        }
    }

    // 5. Deterministic seq order by source path (NFR-4).
    ops.sort_by(|a, b| a.source.cmp(&b.source));
    for (i, op) in ops.iter_mut().enumerate() {
        op.seq = (i + 1) as u64;
    }
    ops
}

/// Companions in the same dir, same stem, sidecar extension (FR-27, A13).
pub fn find_sidecars(
    media_path: &Path,
    sidecar_formats: &[String],
    gateway: &dyn FilesystemGateway,
) -> Vec<String> {
    let name = media_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let (stem, _) = split_name(&name);
    let sidecar_exts: HashSet<String> = sidecar_formats.iter().map(|e| e.to_lowercase()).collect();
    let names = gateway.list_dir(
        &media_path
            .parent()
            .unwrap_or(Path::new(""))
            .to_string_lossy(),
    );
    let mut result: Vec<String> = Vec::new();
    for n in names {
        let (n_stem, n_ext) = split_name(&n);
        if n_stem == stem && sidecar_exts.contains(&n_ext.to_lowercase()) {
            result.push(
                media_path
                    .parent()
                    .unwrap_or(Path::new(""))
                    .join(&n)
                    .to_string_lossy()
                    .to_string(),
            );
        }
    }
    result.sort();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MediaKind, OrganizerError};
    use std::sync::Mutex;

    struct NullGeocoder;
    impl Geocoder for NullGeocoder {
        fn reverse(&self, _lat: f64, _lon: f64) -> Option<String> {
            Some("Testville, Texas".into())
        }
        fn reverse_place(&self, _lat: f64, _lon: f64) -> Option<crate::model::Place> {
            Some(crate::model::Place {
                city: Some("Testville".into()),
                region: Some("Texas".into()),
                country: Some("US".into()),
            })
        }
    }

    struct MemGateway {
        existing: Mutex<HashSet<String>>,
        dirs: HashMap<String, Vec<String>>,
    }
    impl MemGateway {
        fn new() -> Self {
            Self {
                existing: Mutex::new(HashSet::new()),
                dirs: HashMap::new(),
            }
        }
    }
    impl FilesystemGateway for MemGateway {
        fn mv(&self, s: &str, d: &str) -> Result<(), OrganizerError> {
            self.existing.lock().unwrap().remove(s);
            self.existing.lock().unwrap().insert(d.to_string());
            Ok(())
        }
        fn exists(&self, p: &str) -> bool {
            self.existing.lock().unwrap().contains(p)
        }
        fn size(&self, _p: &str) -> u64 {
            1
        }
        fn quick_fingerprint(&self, p: &str) -> String {
            format!("fp:{p}")
        }
        fn list_dir(&self, p: &str) -> Vec<String> {
            self.dirs.get(p).cloned().unwrap_or_default()
        }
        fn walk(&self, _r: &str) -> Vec<(String, Vec<String>)> {
            vec![]
        }
    }

    fn item(path: &str) -> Item {
        Item {
            path: path.into(),
            media_kind: MediaKind::Photo,
            size_bytes: 100,
            capture_date: Some("2026-08-01T00:00:00".into()),
            ..Item::default()
        }
    }

    fn group(id: &str, paths: &[&str]) -> DuplicateGroup {
        DuplicateGroup {
            group_id: id.into(),
            signature: format!("sig-{id}"),
            media_kind: MediaKind::Photo,
            members: paths.iter().map(|p| item(p)).collect(),
        }
    }

    #[test]
    fn dedupe_quarantines_dupes_with_labels() {
        let gw = MemGateway::new();
        let items = vec![item("/src/a.jpg"), item("/src/b.jpg"), item("/src/c.jpg")];
        let groups = vec![group("g1", &["/src/a.jpg", "/src/b.jpg"])];
        let config = RunConfig {
            source_trees: vec!["/src".into()],
            ..RunConfig::default()
        };
        let ops = plan_operations(
            &items,
            &groups,
            &config,
            Path::new("/src"),
            &gw,
            &NullGeocoder,
            None,
        );
        // keeper a.jpg stays (KEEP op), dupe b.jpg moves to dupes-found with label,
        // unique c.jpg stays.
        let move_ops: Vec<&Operation> = ops
            .iter()
            .filter(|o| o.kind == OperationKind::Move)
            .collect();
        assert_eq!(move_ops.len(), 1);
        assert_eq!(move_ops[0].source, "/src/b.jpg");
        assert_eq!(
            move_ops[0].destination.as_deref(),
            Some("/src/dupes-found/b dupe-1.jpg")
        );
        assert_eq!(move_ops[0].dupe_label.as_deref(), Some("dupe-1"));
        assert_eq!(move_ops[0].group_id.as_deref(), Some("g1"));
        assert!(!move_ops[0].is_keeper);
        // inverses derivable
        assert_eq!(
            move_ops[0].inverse_source.as_deref(),
            Some("/src/dupes-found/b dupe-1.jpg")
        );
        assert_eq!(
            move_ops[0].inverse_destination.as_deref(),
            Some("/src/b.jpg")
        );
        // seq deterministic by source
        assert_eq!(ops[0].seq, 1);
    }

    #[test]
    fn forced_keeper_overrides() {
        let gw = MemGateway::new();
        let items = vec![item("/src/a.jpg"), item("/src/b.jpg")];
        let groups = vec![group("g1", &["/src/a.jpg", "/src/b.jpg"])];
        let config = RunConfig::default();
        let mut forced = HashMap::new();
        forced.insert("g1".to_string(), "/src/b.jpg".to_string());
        let ops = plan_operations(
            &items,
            &groups,
            &config,
            Path::new("/src"),
            &gw,
            &NullGeocoder,
            Some(&forced),
        );
        let moves: Vec<&Operation> = ops
            .iter()
            .filter(|o| o.kind == OperationKind::Move)
            .collect();
        assert_eq!(moves[0].source, "/src/a.jpg"); // a.jpg is now the dupe
    }

    #[test]
    fn sidecars_follow_dupes() {
        let mut gw = MemGateway::new();
        gw.dirs.insert(
            "/src".into(),
            vec![
                "a.jpg".into(),
                "a.xmp".into(),
                "b.jpg".into(),
                "b.xmp".into(),
            ],
        );
        let items = vec![item("/src/a.jpg"), item("/src/b.jpg")];
        let groups = vec![group("g1", &["/src/a.jpg", "/src/b.jpg"])];
        let config = RunConfig::default();
        let ops = plan_operations(
            &items,
            &groups,
            &config,
            Path::new("/src"),
            &gw,
            &NullGeocoder,
            None,
        );
        let move_dests: Vec<String> = ops
            .iter()
            .filter(|o| o.kind == OperationKind::Move)
            .map(|o| o.destination.clone().unwrap())
            .collect();
        assert!(move_dests.contains(&"/src/dupes-found/b dupe-1.jpg".to_string()));
        assert!(move_dests.contains(&"/src/dupes-found/b dupe-1.xmp".to_string()));
        assert!(!move_dests.iter().any(|d| d.ends_with("a.xmp")));
    }

    #[test]
    fn quarantine_collision_gets_counter() {
        let gw = MemGateway::new();
        gw.existing
            .lock()
            .unwrap()
            .insert("/src/dupes-found/b dupe-1.jpg".to_string());
        let items = vec![item("/src/a.jpg"), item("/src/b.jpg")];
        let groups = vec![group("g1", &["/src/a.jpg", "/src/b.jpg"])];
        let config = RunConfig::default();
        let ops = plan_operations(
            &items,
            &groups,
            &config,
            Path::new("/src"),
            &gw,
            &NullGeocoder,
            None,
        );
        let moves: Vec<&Operation> = ops
            .iter()
            .filter(|o| o.kind == OperationKind::Move)
            .collect();
        assert_eq!(
            moves[0].destination.as_deref(),
            Some("/src/dupes-found/b dupe-1 (2).jpg")
        );
    }

    #[test]
    fn rename_by_date_buckets_two_digit() {
        let gw = MemGateway::new();
        let mut i1 = item("/src/x.jpg");
        i1.capture_date = Some("2026-08-01T00:00:00".into());
        let mut i2 = item("/src/y.jpg");
        i2.capture_date = Some("2026-08-01T05:00:00".into());
        let config = RunConfig {
            rename_scheme: RenameScheme::Date,
            organization_mode: crate::model::OrganizationMode::InPlace,
            ..RunConfig::default()
        };
        let ops = plan_operations(
            &[i1, i2],
            &[],
            &config,
            Path::new("/src"),
            &gw,
            &NullGeocoder,
            None,
        );
        let moves: Vec<&Operation> = ops
            .iter()
            .filter(|o| o.kind == OperationKind::Move)
            .collect();
        assert_eq!(moves.len(), 2);
        assert!(moves
            .iter()
            .any(|o| o.destination.as_deref() == Some("/src/Aug 01 2026 01.jpg")));
        assert!(moves
            .iter()
            .any(|o| o.destination.as_deref() == Some("/src/Aug 01 2026 02.jpg")));
    }
}
