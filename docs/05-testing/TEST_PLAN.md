# TEST_PLAN.md — Media Organizer

> Stage 7 artifact (SDD testing). Derives the pytest suite in `backend/tests/`
> from the acceptance criteria in `docs/02-spec/SPEC.md`, exercised against the
> implementation in `backend/app.py`. Every test traces to ≥ 1 `FR-x` / `NFR-x`.

---

## 1. How to run

```bash
make test            # from the repo root: cd backend && uv run pytest -v
# or directly:
cd backend && uv run pytest -v
```

Lint/format the suite with the project tooling:

```bash
cd backend && uv run ruff check tests && uv run black tests
```

---

## 2. Strategy

### 2.1 Decoder independence

SPEC §8.1.5 makes the native media decoders (Pillow, pillow-heif, rawpy, PyAV)
**optional `uv` wheels**. They are not installed in this environment (confirmed
in `backend/uv.lock`: only `fastapi`, `httpx`, `pytest`). The suite is therefore
**decoder-independent** so it runs anywhere the declared dependencies do:

- **Pure domain tests** (`test_detection`, `test_keeper_election`,
  `test_organization`, `test_disposition`, `test_batch_validation`,
  `test_execute_undo`, `test_persistence`, `test_config`) build fingerprints,
  items, operations, and batches directly and call the domain functions — no
  media decode involved.
- **HTTP contract tests** (`test_api_contract`) cover validation/error/
  pagination contracts and seed history directly into the SQLite store.
- **End-to-end tests** (`test_run_lifecycle`) monkeypatch the fingerprinter
  classes the `JobManager` instantiates with **deterministic, content-keyed
  fakes** (identical file bytes ⇒ identical signature ⇒ duplicate). This drives
  the *real* scan → detect → plan → validate → persist → confirm → execute →
  history → undo pipeline over real temp files without Pillow/PyAV.

### 2.2 Isolation

`backend/tests/conftest.py`:

- Redirects `HISTORY_DB_PATH` to a session temp dir **before** `app` is imported,
  so the import-time `initialize_state()` never touches the user home.
- An autouse per-test fixture repoints `HISTORY_DB_PATH` at a fresh temp DB and
  re-runs `initialize_state()`, giving every test a clean `_STATE` (fresh
  `JobManager`, empty history).
- The real `OSFilesystemGateway` is exercised on `tmp_path` trees; no test
  mutates anything outside its temp directory.

### 2.3 Three test classes per requirement (where applicable)

Per the stage-7 rules, each substantive requirement is covered by **happy-path**,
**validation-error**, and **edge-case** tests (see the matrix in §4).

---

## 3. Test file index

| File | Scope | Traces to |
| ---- | ----- | --------- |
| `tests/unit/test_health.py` *(existing)* | Liveness probe | §5.1 |
| `tests/unit/test_smoke.py` *(existing)* | Collection smoke | — |
| `tests/unit/test_config.py` | Settings defaults + env overrides | FR-3, NFR-10, A12, NFR-13 |
| `tests/unit/test_detection.py` | Two-stage matcher + group formation | FR-8, FR-9, FR-10, FR-11, NFR-1, NFR-2, NFR-4 |
| `tests/unit/test_keeper_election.py` | Keeper election + tie-breaks | FR-12, FR-13, FR-14, FR-15, FR-16 |
| `tests/unit/test_organization.py` | ByDate / ByLocation / InPlace + geocoder + rooting | FR-5, FR-17–FR-21, NFR-6, NFR-7, NFR-11 |
| `tests/unit/test_disposition.py` | Dupe numbering, quarantine grammar/collision, sidecars, org-side collision | FR-21–FR-27, NFR-4 |
| `tests/unit/test_batch_validation.py` | Pre-side-effect batch validation | FR-28, NFR-15, §12 |
| `tests/unit/test_execute_undo.py` | Atomic execute + rollback + undo-safety refusals | FR-29, FR-31, FR-33, FR-34, FR-35, NFR-3 |
| `tests/unit/test_persistence.py` | Append-only trigger, LIFO seq, restart survival, audit | FR-32, FR-33, FR-34, FR-36, FR-37, NFR-12 |
| `tests/unit/test_api_contract.py` | HTTP validation/404/422/403, history, undo errors, OpenAPI, loopback | FR-1, FR-2, FR-3, FR-5, FR-30, FR-31, FR-32, FR-33, FR-34, FR-38, NFR-5, NFR-7, NFR-10, NFR-11, NFR-12, NFR-14 |
| `tests/unit/test_run_lifecycle.py` | End-to-end happy/edge paths through the real pipeline | FR-3, FR-4, FR-6, FR-8, FR-9, FR-11, FR-12, FR-13, FR-18, FR-19, FR-20, FR-21, FR-23–FR-25, FR-27, FR-28, FR-29, FR-30, FR-31, FR-32, FR-33, FR-35, FR-39, NFR-3, NFR-4, NFR-5, NFR-14 |

---

## 4. Requirements → Tests traceability matrix

| Req | Test(s) |
| --- | ------- |
| **FR-1** scan source tree | `test_api_contract::test_create_run_accepted_202_fr1_fr30_fr38`, `…test_create_run_relative_path_400_fr1`, `…test_create_run_nonexistent_400_fr1` |
| **FR-2** format admission | `test_run_lifecycle::test_format_admission_and_raw_opt_in_fr3_a12`, `…test_non_media_files_not_admitted_edge`, `…test_empty_source_tree_preview_edge` |
| **FR-3** formats + RAW opt-in | `test_config::test_defaults_match_spec_a12`, `…test_raw_is_opt_in_by_default`, `test_run_lifecycle::test_format_admission_and_raw_opt_in_fr3_a12` |
| **FR-4** exclude `dupes-found` | `test_run_lifecycle::test_dupes_found_dir_excluded_by_default_fr4`, `…test_dupes_found_dir_scanned_when_disabled_fr4` |
| **FR-5** paths rooted under source | `test_organization::test_is_within_descendant_and_outside_fr5`, `test_api_contract::test_get_run_unknown_404_fr30` |
| **FR-6** skip unreadable/unsupported | `test_run_lifecycle::test_skipped_items_reported_fr6_nfr14`, `test_api_contract` (report endpoint listed in OpenAPI) |
| **FR-7** capture metadata nullable | `test_organization::test_bydate_uses_mtime_when_capture_absent_fr18`, `…test_bydate_unknown_when_no_date_fr18` |
| **FR-8** photo two-stage matcher | `test_detection::test_photos_resave_is_duplicate_fr8_ac1`, `…test_photos_crop_rejected_on_dimensions_fr8_ac2`, `…test_photos_phash_above_threshold_rejected_fr8_ac2`, `…test_photos_ahash_gate_is_independent_fr8`, `…test_photos_stage1_pass_stage2_fail_not_equivalent_nfr1` |
| **FR-9** group formation | `test_detection::test_singleton_never_forms_group_fr9`, `…test_two_equivalent_form_one_group_fr9`, `test_run_lifecycle::test_preview_detects_duplicate_group_fr8_fr9_fr12_fr23` |
| **FR-10** video matcher / kind-aware | `test_detection::test_videos_resave_is_duplicate_fr10`, `…test_videos_duration_outside_tolerance_rejected_fr10`, `…test_videos_keyframe_match_ratio_rejected_fr10`, `…test_videos_color_histogram_gate_rejected_fr10`, `…test_cross_kind_never_grouped_fr10` |
| **FR-11** determinism | `test_detection::test_group_members_sorted_by_path_fr11`, `…test_grouping_is_order_independent_fr11_nfr4`, `test_run_lifecycle::test_preview_is_deterministic_across_runs_fr11_nfr4` |
| **FR-12** one keeper | `test_keeper_election::test_exactly_one_keeper_returned_fr12`, `test_run_lifecycle::test_preview_detects_duplicate_group_fr8_fr9_fr12_fr23` |
| **FR-13** Original | `test_keeper_election::test_original_keeps_earliest_capture_fr13`, `…test_original_mtime_fallback_fr13_ac2`, `test_run_lifecycle::test_keeper_elected_earliest_under_original_fr13` |
| **FR-14** MostRecent | `test_keeper_election::test_most_recent_keeps_latest_capture_fr14`, `…test_most_recent_mtime_fallback_fr14` |
| **FR-15** Largest | `test_keeper_election::test_largest_keeps_greatest_size_fr15`, `…test_largest_size_tie_breaks_to_earliest_capture_fr15` |
| **FR-16** tie-break = path | `test_keeper_election::test_path_is_final_tiebreak_original_fr16`, `…test_path_is_final_tiebreak_most_recent_fr16`, `…test_size_not_a_tiebreak_for_date_strategies_fr16` |
| **FR-17** modes | `test_config` (RunConfig defaults), `test_organization` (all modes) |
| **FR-18** ByDate | `test_organization::test_bydate_month_default_fr18`, `…test_bydate_year_granularity_fr18`, `…test_bydate_day_granularity_fr18`, `…test_bydate_uses_mtime_when_capture_absent_fr18`, `…test_bydate_unknown_when_no_date_fr18`, `test_run_lifecycle::test_bydate_organizes_into_year_month_fr18` |
| **FR-19** ByLocation | `test_organization::test_bylocation_known_city_fr19_ac1`, `…test_bylocation_no_gps_unknown_bucket_fr19_ac2`, `…test_bylocation_far_from_any_city_is_unknown_fr19`, `test_run_lifecycle::test_bylocation_unknown_bucket_without_gps_fr19` |
| **FR-20** InPlace | `test_organization::test_inplace_keeps_parent_directory_fr20`, `test_run_lifecycle::test_preview_inplace_keeps_retained_files_fr20_fr21` |
| **FR-21** organize retained; dupes always quarantined | `test_disposition::test_dupes_relocated_regardless_of_mode_fr21`, `test_run_lifecycle::test_preview_inplace_keeps_retained_files_fr20_fr21` |
| **FR-22** org-side collision | `test_disposition::test_organization_collision_counter_fr22` |
| **FR-23** dupe label grammar | `test_disposition::test_dupe_numbering_per_group_path_sorted_fr23_fr24`, `test_run_lifecycle::test_preview_detects_duplicate_group_fr8_fr9_fr12_fr23` |
| **FR-24** numbering A4 | `test_disposition::test_dupe_numbering_per_group_path_sorted_fr23_fr24` |
| **FR-25** flatten relocate | `test_disposition::test_dupe_numbering_per_group_path_sorted_fr23_fr24` (parent == `dupes-found`) |
| **FR-26** quarantine collision | `test_disposition::test_quarantine_collision_counter_fr26` |
| **FR-27** sidecar relocation | `test_disposition::test_sidecar_relocated_with_dupe_fr27`, `…test_sidecar_relocation_disabled_fr27_ac2`, `test_run_lifecycle::test_sidecar_relocated_with_dupe_fr27` |
| **FR-28** validation | `test_batch_validation::*` (8 cases), `test_run_lifecycle::test_confirm_revalidates_and_refuses_on_collision_fr28` |
| **FR-29** atomic execute | `test_execute_undo::test_execute_batch_applies_moves_and_records_snapshot_fr29_fr35`, `…test_execute_batch_rolls_back_on_failure_fr29_nfr3`, `test_run_lifecycle::test_confirm_executes_moves_and_records_history_fr29_fr31_fr32` |
| **FR-30** preview / discard | `test_run_lifecycle::test_preview_has_no_filesystem_side_effects_nfr5_fr30`, `…test_discard_previewed_run_204_fr30`, `…test_discard_executed_run_refused_fr30`, `test_api_contract::test_get_run_unknown_404_fr30`, `…test_delete_run_unknown_404_fr30` |
| **FR-31** confirm before move | `test_api_contract::test_confirm_unknown_run_404_fr31`, `…test_confirm_not_previewed_409_fr31`, `test_run_lifecycle::test_confirm_twice_is_already_executed_fr31` |
| **FR-32** record batch | `test_persistence::test_append_and_get_batch_records_inverse_nfr12`, `test_run_lifecycle::test_confirm_executes_moves_and_records_history_fr29_fr31_fr32`, `test_api_contract::test_history_empty_by_default_fr32` |
| **FR-33** undoLast | `test_execute_undo::test_undo_last_reverts_moves_fr33_nfr3`, `…test_undo_last_empty_history_fr33`, `test_run_lifecycle::test_undo_last_reverts_moves_e2e_fr33`, `test_api_contract::test_undo_last_empty_history_409_fr33` |
| **FR-34** undo-specific LIFO | `test_execute_undo::test_undo_specific_requires_latest_fr34`, `test_persistence::test_batch_seq_is_unique_fr33_fr34`, `test_api_contract::test_undo_unknown_batch_404_fr34` |
| **FR-35** undo-safety fingerprint | `test_execute_undo::test_undo_refuses_external_modification_fr35`, `…test_execute_batch_applies_moves_and_records_snapshot_fr29_fr35`, `test_run_lifecycle::test_undo_refuses_external_modification_e2e_fr35` |
| **FR-36** history persists | `test_persistence::test_history_survives_restart_fr36` |
| **FR-37** append-only | `test_persistence::test_operations_are_append_only_fr37`, `…test_mark_undone_excludes_from_latest_fr33_fr37` |
| **FR-38** run lifecycle | `test_api_contract::test_create_run_accepted_202_fr1_fr30_fr38`, `test_run_lifecycle` (full pipeline) |
| **FR-39** progress events | `test_run_lifecycle::test_sse_progress_stream_fr39`, `conftest::wait_for_state` (polling fallback) |
| **NFR-1** precision | `test_detection::test_photos_stage1_pass_stage2_fail_not_equivalent_nfr1`, `…test_stage2_confirm_prevents_false_group_nfr1`, `test_config::test_detection_threshold_defaults` |
| **NFR-2** recall (calibrated thresholds) | `test_config::test_detection_threshold_defaults` (§11 perf harness owns the corpus-level recall assertion) |
| **NFR-3** reversibility | `test_execute_undo::test_execute_batch_rolls_back_on_failure_fr29_nfr3`, `…test_undo_refuses_when_source_path_occupied_nfr3`, `test_run_lifecycle::test_undo_refuses_source_path_occupied_e2e_nfr3` |
| **NFR-4** deterministic plans | `test_detection::test_grouping_is_order_independent_fr11_nfr4`, `test_disposition::test_operations_have_deterministic_seq_order_nfr4`, `test_run_lifecycle::test_preview_is_deterministic_across_runs_fr11_nfr4` |
| **NFR-5** no side effects pre-confirm | `test_run_lifecycle::test_preview_has_no_filesystem_side_effects_nfr5_fr30`, `…test_confirm_revalidates_and_refuses_on_collision_fr28` |
| **NFR-6** offline geocoder | `test_organization::test_geocoder_is_offline_nfr6_nfr7` |
| **NFR-7** local-only / loopback | `test_api_contract::test_main_binds_loopback_only_nfr7`, `test_organization::test_geocoder_is_offline_nfr6_nfr7` |
| **NFR-8** perf ≤10 min / 10 k | *Deferred to the `make perf-nfr8` reference-corpus harness (SPEC §11); not a unit test.* |
| **NFR-9** bounded RSS streaming | *Deferred to the `make perf-nfr9` harness (SPEC §11); unit-level: keyframe sample count is config (`test_config::test_detection_threshold_defaults`).* |
| **NFR-10** minimal surface | `test_api_contract::test_openapi_published_with_documented_paths_nfr10`, `…test_create_run_unknown_field_422_nfr10`, `test_config::test_settings_module_is_settings_frozen` |
| **NFR-11** OS-agnostic paths / allowlist | `test_organization::test_sanitize_segment_strips_unsafe_chars_nfr11`, `test_batch_validation::test_destination_outside_allowed_roots_rejected_nfr11_sec12`, `test_api_contract::test_create_run_outside_allowlist_403_nfr11_sec12`, `…test_create_run_inside_allowlist_accepted_202_nfr11` |
| **NFR-12** audit records | `test_persistence::test_append_and_get_batch_records_inverse_nfr12`, `…test_list_and_total_with_state_filter_nfr12`, `test_api_contract::test_history_state_filter_nfr12`, `…test_history_detail_returns_operations_nfr12`, `…test_history_detail_unknown_404_nfr12` |
| **NFR-13** ports / ACLs | `test_config::test_app_imports_without_native_decoders` (no hard decoder import; decoders isolated behind ports), structural use of `Fingerprinter`/`MetadataReader`/`FilesystemGateway`/`Geocoder`/`Clock`/`HistoryStore` throughout the pure tests |
| **NFR-14** non-aborting | `test_run_lifecycle::test_skipped_items_reported_fr6_nfr14` (bad items skipped, run still previewed) |
| **NFR-15** order-independent batch | `test_batch_validation::test_duplicate_destination_rejected_fr28_nfr15`, `…test_destination_colliding_with_source_rejected_nfr15` |

---

## 5. Coverage notes & intentional gaps

- **NFR-8 / NFR-9 (performance & bounded RSS).** These are calibrated against a
  10 000-item reference corpus on a reference machine (SPEC §11) and are owned by
  the `make perf-nfr8` / `make perf-nfr9` / `make perf-precision` harnesses, not
  by the unit suite. The unit suite asserts the *calibrated knobs* exist and the
  streaming keyframe count is configurable.
- **Video end-to-end (FR-10).** The two-stage video matcher is covered by direct
  pure tests (`test_detection`). A full video pipeline e2e is not included because
  it would require the optional PyAV wheel; the matcher logic is fully exercised
  without it.
- **SSE cadence.** `test_sse_progress_stream_fr39` asserts the stream emits
  ProgressEvents and closes on a terminal state; the exact `PROGRESS_EMIT_EVERY`
  cadence is config-tested in `test_config`.
- **`GET /runs/{id}/events` is also covered indirectly** by the polling fallback
  (`wait_for_state`) used across the lifecycle tests — the spec explicitly allows
  polling when a client cannot consume SSE.

---

## 6. Existing tests preserved

`tests/unit/test_health.py` and `tests/unit/test_smoke.py` pre-date this stage
and are retained unchanged (no conflicts with the new suite).
