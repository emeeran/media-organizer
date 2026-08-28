//! Tool sessions (FR-47/48): standalone czkawka-tool scans with paginated
//! results, rule-based selection, and undoable actions (ADR-16 golden rule —
//! every mutation is an Operation batch through the same pipeline).

use crate::commands::{api_err, ensure_allowed, run_blocking, AppStateInner};
use mo_domain::gateway::{Clock, MetadataReader};
use mo_domain::item::{DuplicateGroup, Item};
use mo_domain::model::*;
use mo_domain::selection::elect_keeper;
use mo_tools::ToolParams;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionState {
    Running,
    Done,
    Stopped,
    Failed,
}

/// One live tool session. Results are written once by the scan thread;
/// selection mutates through its own lock.
pub struct ToolSession {
    pub ticket: String,
    pub tool: ToolId,
    pub groups: Mutex<Vec<DuplicateGroup>>,
    pub flats: Mutex<Vec<mo_tools::FlatEntry>>,
    pub selection: Mutex<HashSet<String>>,
    pub stop: Arc<AtomicBool>,
    pub pause: Arc<AtomicBool>,
    pub state: Mutex<SessionState>,
    /// When the scan reached a terminal state (None while running) — the key
    /// for lazy eviction of sessions nobody is reading anymore.
    pub finished_at: Mutex<Option<std::time::Instant>>,
}

pub struct ToolRegistry {
    sessions: Mutex<HashMap<String, Arc<ToolSession>>>,
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
        }
    }
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    /// A panic in one scan thread must not take down control of the others:
    /// this map is how stop/pause reach live sessions, so losing it to poisoning
    /// would leave every scan uncontrollable for the rest of the session.
    fn sessions(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<ToolSession>>> {
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
    pub fn get(&self, ticket: &str) -> Option<Arc<ToolSession>> {
        self.sessions().get(ticket).cloned()
    }
    pub fn insert(&self, session: Arc<ToolSession>) {
        let mut map = self.sessions();
        // Lazy eviction: every retained session pins its whole result set in
        // RAM, and sessions were never removed — the shutdown drain also
        // waited its full grace period because live_count() never hit 0.
        // A same-tool session's results are stale the moment a new scan
        // starts; everything else terminal goes after a TTL long enough to
        // cover reading results after Done/Stop.
        const TTL: std::time::Duration = std::time::Duration::from_secs(5 * 60);
        let stale: Vec<String> = map
            .values()
            .filter(|s| {
                let Some(at) = *s.finished_at.lock().unwrap_or_else(|p| p.into_inner()) else {
                    return false; // still running — never evicted here
                };
                at.elapsed() > TTL || s.tool == session.tool
            })
            .map(|s| s.ticket.clone())
            .collect();
        for t in stale {
            map.remove(&t);
        }
        map.insert(session.ticket.clone(), session);
    }
    pub fn remove(&self, ticket: &str) {
        self.sessions().remove(ticket);
    }
    /// Signal every live scan to stop (app shutdown). Returns how many.
    pub fn cancel_all(&self) -> usize {
        let sessions: Vec<Arc<ToolSession>> = self.sessions().values().cloned().collect();
        for s in &sessions {
            s.pause.store(false, std::sync::atomic::Ordering::Relaxed);
            s.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        sessions.len()
    }
    /// Sessions that could still be doing work — finished ones are only kept
    /// for their results, and must not keep the shutdown drain waiting.
    pub fn live_count(&self) -> usize {
        self.sessions()
            .values()
            .filter(|s| *s.state.lock().unwrap_or_else(|p| p.into_inner()) == SessionState::Running)
            .count()
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum ToolId {
    Duplicates,
    SimilarImages,
    SimilarVideos,
    SameMusic,
    EmptyFolders,
    EmptyFiles,
    TemporaryFiles,
    InvalidSymlinks,
    BrokenFiles,
    BadExtensions,
    BadNames,
    BigFiles,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SessionParams {
    pub included_directories: Vec<String>,
    #[serde(default)]
    pub excluded_directories: Vec<String>,
    #[serde(default)]
    pub reference_directories: Vec<String>,
    #[serde(default)]
    pub minimal_file_size: u64,
    #[serde(default)]
    pub big_files_n: Option<u64>,
    #[serde(default)]
    pub sensitivity: Option<Sensitivity>,
    /// Optional extension allowlist ("jpg,png"); honored by the duplicate
    /// and similar-image finders.
    #[serde(default)]
    pub allowed_extensions: Vec<String>,
}

fn to_tool_params(p: &SessionParams) -> ToolParams {
    ToolParams {
        included_directories: p.included_directories.clone(),
        excluded_directories: p.excluded_directories.clone(),
        reference_directories: p.reference_directories.clone(),
        allowed_extensions: p
            .allowed_extensions
            .iter()
            .map(|e| e.trim().trim_start_matches('.').to_lowercase())
            .filter(|e| !e.is_empty())
            .collect(),
        minimal_file_size: p.minimal_file_size,
        big_files_n: p.big_files_n,
        sensitivity: p.sensitivity,
    }
}

#[tauri::command]
pub fn tool_scan(
    app: AppHandle,
    state: State<'_, Arc<AppStateInner>>,
    tool: ToolId,
    params: SessionParams,
) -> Result<serde_json::Value, serde_json::Value> {
    if params.included_directories.is_empty() {
        return Err(api_err(&OrganizerError::InvalidSourceTree {
            message: "at least one included directory is required".into(),
        }));
    }
    let mut scope = params.included_directories.clone();
    scope.extend(params.excluded_directories.iter().cloned());
    scope.extend(params.reference_directories.iter().cloned());
    ensure_allowed(&scope, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let ticket = uuid::Uuid::new_v4().to_string();
    let stop = Arc::new(AtomicBool::new(false));
    let session = Arc::new(ToolSession {
        ticket: ticket.clone(),
        tool,
        groups: Mutex::new(vec![]),
        flats: Mutex::new(vec![]),
        selection: Mutex::new(HashSet::new()),
        stop: stop.clone(),
        pause: Arc::new(AtomicBool::new(false)),
        state: Mutex::new(SessionState::Running),
        finished_at: Mutex::new(None),
    });
    state.tools.insert(session.clone());
    let _ = app.emit(
        "tool://state",
        serde_json::json!({"ticket": ticket, "state": "running"}),
    );

    // Scans run on a blocking thread (czkawka blocks on rayon, ADR-11). The
    // progress bridge converts czkawka's channel updates into rate-limited
    // tool://progress events until the sender drops at scan end.
    let inner: Arc<AppStateInner> = state.inner().clone();
    let tool_params = to_tool_params(&params);
    let ticket_task = ticket.clone();
    let progress_tx = crate::progress_bridge::spawn_bridge(&app, &ticket, "scan");
    std::thread::spawn(move || {
        let pause = session.pause.clone();
        let result = run_tool(
            &inner,
            tool,
            &tool_params,
            &stop,
            &pause,
            Some(&progress_tx),
        );
        let mut s = session.state.lock().unwrap();
        match result {
            Ok((groups, flats)) => {
                *session.groups.lock().unwrap() = groups;
                *session.flats.lock().unwrap() = flats;
                *s = SessionState::Done;
                *session.finished_at.lock().unwrap() = Some(std::time::Instant::now());
                let _ = app.emit(
                    "tool://state",
                    serde_json::json!({
                        "ticket": ticket_task,
                        "state": "done",
                        "groups": session.groups.lock().unwrap().len(),
                        "flats": session.flats.lock().unwrap().len(),
                    }),
                );
            }
            Err(e) => {
                if e.is_cancelled() {
                    *s = SessionState::Stopped;
                    let _ = app.emit(
                        "tool://state",
                        serde_json::json!({"ticket": ticket_task, "state": "stopped"}),
                    );
                } else {
                    *s = SessionState::Failed;
                    let _ = app.emit(
                        "tool://state",
                        serde_json::json!({
                            "ticket": ticket_task,
                            "state": "failed",
                            "error": e.to_string(),
                        }),
                    );
                }
                *session.finished_at.lock().unwrap() = Some(std::time::Instant::now());
            }
        }
    });
    Ok(serde_json::json!({ "ticket": ticket }))
}

type ProgressSender = crossbeam_channel::Sender<czkawka_core::common::progress_data::ProgressData>;

fn run_tool(
    inner: &Arc<AppStateInner>,
    tool: ToolId,
    params: &ToolParams,
    stop: &Arc<AtomicBool>,
    pause_flag: &Arc<AtomicBool>,
    progress: Option<&ProgressSender>,
) -> Result<(Vec<DuplicateGroup>, Vec<mo_tools::FlatEntry>), OrganizerError> {
    use ToolId::*;
    let (mut groups, flats) = match tool {
        Duplicates => {
            let exact = mo_tools::duplicates::scan_exact_duplicates(params, stop, progress)?;
            let similar = mo_tools::duplicates::scan_similar_images(
                params,
                params.sensitivity.unwrap_or(Sensitivity::Balanced),
                stop,
                progress,
            )?;
            // Exact groups win: perceptual groups whose members are already
            // claimed are dropped / trimmed (one file, one group, one move).
            let claimed = mo_tools::duplicates::exact_group_paths(&exact);
            let mut g = exact.groups;
            for grp in similar.groups {
                let fresh: Vec<_> = grp
                    .members
                    .into_iter()
                    .filter(|m| !claimed.contains(&m.path))
                    .collect();
                if fresh.len() >= 2 {
                    g.push(DuplicateGroup {
                        members: fresh,
                        ..grp
                    });
                }
            }
            (g, vec![])
        }
        SimilarImages => (
            mo_tools::duplicates::scan_similar_images(
                params,
                params.sensitivity.unwrap_or(Sensitivity::Balanced),
                stop,
                progress,
            )?
            .groups,
            vec![],
        ),
        SimilarVideos => (
            mo_tools::files_scans::scan_similar_videos(params, stop, progress)?.groups,
            vec![],
        ),
        SameMusic => (
            mo_tools::files_scans::scan_same_music(params, stop, progress)?.groups,
            vec![],
        ),
        EmptyFolders => (
            vec![],
            mo_tools::scan_empty_folders(params, stop, progress)?,
        ),
        EmptyFiles => (vec![], mo_tools::scan_empty_files(params, stop, progress)?),
        TemporaryFiles => (
            vec![],
            mo_tools::scan_temporary_files(params, stop, progress)?,
        ),
        InvalidSymlinks => (
            vec![],
            mo_tools::scan_invalid_symlinks(params, stop, progress)?,
        ),
        BrokenFiles => (vec![], mo_tools::scan_broken_files(params, stop, progress)?),
        BadExtensions => (
            vec![],
            mo_tools::scan_bad_extensions(params, stop, progress)?,
        ),
        BadNames => (vec![], mo_tools::scan_bad_names(params, stop, progress)?),
        BigFiles => (vec![], mo_tools::scan_big_files(params, stop, progress)?),
    };
    // EXIF-enrich grouped members (keeper election uses capture dates).
    for g in &mut groups {
        for m in &mut g.members {
            // Pause gate between stages/items (tool_pause command).
            while pause_flag.load(std::sync::atomic::Ordering::Relaxed)
                && !stop.load(std::sync::atomic::Ordering::Relaxed)
            {
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
            let meta = inner.metadata.read(&m.path, m.media_kind);
            m.capture_date = meta.capture_date;
        }
    }
    Ok((groups, flats))
}

#[tauri::command(async)]
pub fn tool_stop(state: State<'_, Arc<AppStateInner>>, ticket: String) -> bool {
    match state.tools.get(&ticket) {
        Some(s) => {
            s.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            true
        }
        None => false,
    }
}

/// Pause or resume a running tool scan. The scan loops block between items
/// while paused (same semantics as op_pause for utility operations).
#[tauri::command(async)]
pub fn tool_pause(
    state: State<'_, Arc<AppStateInner>>,
    ticket: String,
    paused: bool,
) -> Option<bool> {
    state.tools.get(&ticket).map(|s| {
        s.pause.store(paused, std::sync::atomic::Ordering::Relaxed);
        paused
    })
}

#[derive(Serialize)]
pub struct ToolResultsPage {
    pub total_groups: usize,
    pub total_flats: usize,
    pub groups: Vec<DuplicateGroupPreview>,
    pub flats: Vec<mo_tools::FlatEntry>,
    /// The server-side selection, restricted to this page's paths.
    pub selected: Vec<String>,
}

#[tauri::command]
pub async fn tool_results(
    state: State<'_, Arc<AppStateInner>>,
    ticket: String,
    offset: usize,
    limit: usize,
) -> Result<ToolResultsPage, serde_json::Value> {
    // Group previewing + session locks belong off the main thread for
    // tens-of-thousands-of-groups libraries.
    let state = state.inner().clone();
    run_blocking(move || tool_results_inner(state, ticket, offset, limit)).await
}

fn tool_results_inner(
    state: Arc<AppStateInner>,
    ticket: String,
    offset: usize,
    limit: usize,
) -> Result<ToolResultsPage, serde_json::Value> {
    let s = state.tools.get(&ticket).ok_or_else(|| {
        api_err(&OrganizerError::NotFound {
            message: format!("unknown session {ticket}"),
        })
    })?;
    // Paginate BEFORE previewing: every page request used to build previews
    // for every group in the session (O(total) work per pagination click).
    let (total_groups, groups): (usize, Vec<DuplicateGroupPreview>) = {
        let guard = s.groups.lock().unwrap();
        let n = guard.len();
        let previews = guard
            .iter()
            .skip(offset)
            .take(limit)
            .map(|g| mo_runner::pipeline::group_preview(g, RetentionStrategy::Original, None))
            .collect();
        (n, previews)
    };
    let (total_flats, flats): (usize, Vec<mo_tools::FlatEntry>) = {
        let guard = s.flats.lock().unwrap();
        let n = guard.len();
        let page: Vec<mo_tools::FlatEntry> =
            guard.iter().skip(offset).take(limit).cloned().collect();
        (n, page)
    };
    // The authoritative selection lives server-side; return the slice of it on
    // this page so the UI can mirror it instead of guessing (C3: after a rule
    // like "all but newest" the UI otherwise shows nothing selected while
    // quarantine would move a set the user never saw).
    let mut page_paths: HashSet<String> = groups
        .iter()
        .flat_map(|g| g.members.iter().map(|m| m.path.clone()))
        .collect();
    page_paths.extend(flats.iter().map(|f| f.path.clone()));
    let selected: Vec<String> = {
        let sel = s.selection.lock().unwrap();
        sel.intersection(&page_paths).cloned().collect()
    };
    Ok(ToolResultsPage {
        total_groups,
        total_flats,
        groups,
        flats,
        selected,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SelectionRule {
    All,
    None,
    AllButNewest,
    AllButOldest,
    AllButLargest,
    AllButSmallest,
    OnePerGroup,
}

#[tauri::command(async)]
pub fn tool_selection_apply(
    state: State<'_, Arc<AppStateInner>>,
    ticket: String,
    rule: SelectionRule,
) -> Result<usize, serde_json::Value> {
    let s = state.tools.get(&ticket).ok_or_else(|| {
        api_err(&OrganizerError::NotFound {
            message: format!("unknown session {ticket}"),
        })
    })?;
    let groups = s.groups.lock().unwrap().clone();
    let flats = s.flats.lock().unwrap().clone();
    let mut sel: HashSet<String> = HashSet::new();
    let by_date = |m: &Item| {
        m.capture_date
            .clone()
            .or_else(|| m.mtime.clone())
            .unwrap_or_default()
    };
    match rule {
        SelectionRule::All => {
            sel.extend(
                groups
                    .iter()
                    .flat_map(|g| g.members.iter().map(|m| m.path.clone())),
            );
            sel.extend(flats.iter().map(|f| f.path.clone()));
        }
        SelectionRule::None => {}
        SelectionRule::AllButNewest | SelectionRule::AllButOldest => {
            for g in &groups {
                let mut sorted: Vec<_> = g.members.clone();
                sorted.sort_by_key(by_date);
                let keep = if matches!(rule, SelectionRule::AllButNewest) {
                    sorted.last()
                } else {
                    sorted.first()
                };
                for m in &g.members {
                    if Some(&m.path) != keep.map(|k| &k.path) {
                        sel.insert(m.path.clone());
                    }
                }
            }
            sel.extend(flats.iter().map(|f| f.path.clone()));
        }
        SelectionRule::AllButLargest | SelectionRule::AllButSmallest => {
            for g in &groups {
                let mut sorted: Vec<_> = g.members.clone();
                sorted.sort_by_key(|m| m.size_bytes);
                let keep = if matches!(rule, SelectionRule::AllButLargest) {
                    sorted.last()
                } else {
                    sorted.first()
                };
                for m in &g.members {
                    if Some(&m.path) != keep.map(|k| &k.path) {
                        sel.insert(m.path.clone());
                    }
                }
            }
            sel.extend(flats.iter().map(|f| f.path.clone()));
        }
        SelectionRule::OnePerGroup => {
            for g in &groups {
                let keeper = elect_keeper(g, RetentionStrategy::Original, None);
                sel.insert(keeper.path.clone());
            }
            if let Some(first) = flats.first() {
                sel.insert(first.path.clone());
            }
        }
    }
    let n = sel.len();
    *s.selection.lock().unwrap() = sel;
    Ok(n)
}

#[tauri::command(async)]
pub fn tool_toggle_select(
    state: State<'_, Arc<AppStateInner>>,
    ticket: String,
    path: String,
) -> Result<usize, serde_json::Value> {
    let s = state.tools.get(&ticket).ok_or_else(|| {
        api_err(&OrganizerError::NotFound {
            message: format!("unknown session {ticket}"),
        })
    })?;
    let mut sel = s.selection.lock().unwrap();
    if !sel.insert(path.clone()) {
        sel.remove(&path);
    }
    Ok(sel.len())
}

/// Quarantine the current selection into the first included dir's
/// dupes-found folder — an undoable Operation batch (ADR-16).
#[tauri::command]
pub async fn tool_act_quarantine(
    app: AppHandle,
    state: State<'_, Arc<AppStateInner>>,
    ticket: String,
) -> Result<BatchRecord, serde_json::Value> {
    let state = state.inner().clone();
    run_blocking(move || tool_act_quarantine_inner(app, state, ticket)).await
}

fn tool_act_quarantine_inner(
    app: AppHandle,
    state: Arc<AppStateInner>,
    ticket: String,
) -> Result<BatchRecord, serde_json::Value> {
    let s = state.tools.get(&ticket).ok_or_else(|| {
        api_err(&OrganizerError::NotFound {
            message: format!("unknown session {ticket}"),
        })
    })?;
    let sel = s.selection.lock().unwrap().clone();
    if sel.is_empty() {
        return Err(api_err(&OrganizerError::ValidationFailed {
            message: "nothing selected".into(),
            details: serde_json::Value::Null,
        }));
    }
    let groups = s.groups.lock().unwrap().clone();
    let flats = s.flats.lock().unwrap().clone();
    // Build pseudo-items for planning (the domain needs Item structs).
    let mut items: Vec<Item> = Vec::new();
    for g in &groups {
        for m in &g.members {
            items.push(m.clone());
        }
    }
    for f in &flats {
        items.push(Item {
            path: f.path.clone(),
            size_bytes: f.size_bytes,
            mtime: None,
            ..Item::default()
        });
    }
    // Only selected paths become dupes; everything else is a keeper.
    let selected_group = DuplicateGroup {
        group_id: format!("{ticket}-selection"),
        signature: "tool-selection".into(),
        media_kind: MediaKind::Photo,
        members: items
            .iter()
            .filter(|i| sel.contains(&i.path))
            .cloned()
            .collect(),
    };
    // Quarantine lands under the parent dir of the first selected file.
    let root = selected_group
        .members
        .first()
        .and_then(|m| std::path::Path::new(&m.path).parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_default();
    let config = RunConfig {
        source_trees: vec![root.to_string_lossy().to_string()],
        dupes_found_dir: "dupes-found".into(),
        sidecar_relocation: false,
        ..RunConfig::default()
    };
    // No store lock here: plan/validate never touch the store, and both
    // with_store below and pipeline_like_execute take it themselves — locking
    // here would re-enter the same Mutex and deadlock (std Mutex isn't
    // reentrant).
    let operations = mo_domain::disposition::plan_operations(
        &items,
        std::slice::from_ref(&selected_group),
        &config,
        &root,
        &state.gateway,
        &state.geocoder,
        None,
    );
    mo_domain::batch::validate_batch(
        &operations,
        &root,
        &state.settings.allowed_roots,
        &state.gateway,
    )
    .map_err(|e| api_err(&e))?;
    let run_id = format!("tool-{ticket}");
    let config_json = serde_json::to_string(&config).unwrap();
    state
        .with_store(|st| {
            st.create_run(
                &run_id,
                config
                    .source_trees
                    .first()
                    .map(String::as_str)
                    .unwrap_or(""),
                &config_json,
                &state.clock.now_utc_iso(),
            )
        })
        .map_err(|e| api_err(&e))?;
    pipeline_like_execute(&state, &run_id, &operations, &config, &app)
}

/// Execute + append history via the same confirm path the run pipeline uses.
fn pipeline_like_execute(
    state: &Arc<AppStateInner>,
    run_id: &str,
    operations: &[Operation],
    config: &RunConfig,
    _app: &AppHandle,
) -> Result<BatchRecord, serde_json::Value> {
    let sink = NullSink;
    let result = mo_runner::pipeline::confirm_execute(
        run_id,
        operations.to_vec(),
        config,
        &state.deps(),
        &sink,
        None,
    );
    match result {
        Ok(batch) => {
            state
                .with_store(|s| s.set_run_state(run_id, RunState::Executed, None, None, None))
                .ok();
            Ok(batch)
        }
        Err(e) => Err(api_err(&e)),
    }
}

struct NullSink;
impl mo_runner::pipeline::EventSink for NullSink {
    fn progress(&self, _event: ProgressEvent) {}
}

#[tauri::command(async)]
pub fn tool_discard(
    state: State<'_, Arc<AppStateInner>>,
    ticket: String,
) -> Result<(), serde_json::Value> {
    state.tools.remove(&ticket);
    Ok(())
}
