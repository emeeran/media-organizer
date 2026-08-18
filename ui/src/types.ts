// Mirror of the backend Pydantic models (domain/model.py) used by the UI.

export type MediaKind = "photo" | "video";
export type RetentionStrategy = "Original" | "MostRecent" | "Largest";
export type OrganizationMode = "ByDate" | "ByLocation" | "ByExtension" | "InPlace";
export type RenameScheme = "None" | "Location" | "Custom" | "Date";
export type DateGranularity = "year" | "month" | "day";
export type RunMode = "Dedupe" | "Organize" | "Dedupe+Organize";
export type Sensitivity = "Balanced-Strict" | "Balanced" | "Balanced-Loose";
export type RunState =
  | "created" | "scanning" | "detecting" | "planning"
  | "previewed" | "confirming" | "executing" | "executed"
  | "failed" | "discarded";

export interface RunConfig {
  source_trees: string[];
  destination_root?: string;
  retention_strategy?: RetentionStrategy;
  organization_mode?: OrganizationMode;
  date_granularity?: DateGranularity;
  include_raw?: boolean;
  rename_scheme?: RenameScheme;
  rename_custom_name?: string;
  run_mode?: RunMode;
  sensitivity?: Sensitivity;
  // Mirrors the full Rust RunConfig (mo-domain/model.rs) — required fields
  // on the wire; the UI always sends the calibrated defaults unless a form
  // patches them.
  photo_formats?: string[];
  video_formats?: string[];
  raw_formats?: string[];
  sidecar_formats?: string[];
  exclude_dupes_found?: boolean;
  sidecar_relocation?: boolean;
  dupes_found_dir?: string;
  photo_phash_threshold?: number;
  photo_ahash_threshold?: number;
  photo_histogram_correlation?: number;
  video_duration_tolerance?: number;
  video_keyframe_match_ratio?: number;
  video_keyframe_sample_count?: number;
  video_color_histogram_correlation?: number;
}

export interface Operation {
  seq: number;
  kind: "keep" | "move";
  source: string;
  destination: string | null;
  media_kind: MediaKind;
  group_id: string | null;
  dupe_label: string | null;
  is_keeper: boolean;
}

export interface GroupMember {
  path: string;
  media_kind: MediaKind;
  size_bytes: number;
  capture_date: string | null; // EXIF DateTimeOriginal, if present
}

export interface DuplicateGroupPreview {
  group_id: string;
  fingerprint: string;
  member_paths: string[];
  keeper_path: string;
  dupes: string[];
  members: GroupMember[]; // per-file metadata for the UI (#7)
}

export interface RunSummary {
  duplicate_groups: number;
  dupes_to_quarantine: number;
  keepers: number;
  unique_files: number;
  moves_planned: number;
  sidecars_planned: number;
}

export interface SkippedItem {
  path: string;
  reason: string;
}

export interface RunPreview {
  run_id: string;
  state: RunState;
  source_tree: string;
  source_trees: string[];
  inventory_count: number;
  skipped: SkippedItem[];
  groups: DuplicateGroupPreview[];
  operations: Operation[];
  summary: RunSummary;
  error?: { code: string; message: string };
}

export interface ProgressPayload {
  run_id: string;
  state: RunState;
  phase: string;
  current: number;
  total: number | null;
  message: string | null;
  error?: { code: string; message: string };
}

export interface RunCreated {
  run_id: string;
  state: RunState;
  source_tree: string;
  source_trees: string[];
}

export interface BatchRecord {
  batch_id: string;
  run_id: string;
  seq: number;
  state: "executed" | "undone" | "superseded";
  created_at: string;
  executed_at: string | null;
  undone_at: string | null;
  operations: Operation[];
}

export interface ApiError {
  code: string;
  message: string;
  details?: unknown;
}
