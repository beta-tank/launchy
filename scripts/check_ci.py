"""Check the required CI test cases and V1 captures."""
from pathlib import Path
import re
import sys


COMMON_TESTS = (
    # launchy-cli
    "tests::parser_rejects_incomplete_and_unexpected_options",
    "tests::run_maps_failures_skips_invalid_ids_and_busy",
    "help_describes_the_cli_on_stdout",
    "version_reports_the_package_version_on_stdout",
    "unknown_option_is_a_syntax_error",
    "documented_example_identifies_targets_without_disclosing_paths_or_endpoint_ids",
    "commands_report_results_and_reject_invalid_input",
    # launchy-core
    "duplicate_suppressions_are_not_silently_collapsed",
    "c1_unchanged_close_stays_linked_and_invalid_links_cannot_be_erased",
    "windows_executables_are_validated_without_host_path_semantics",
    "c1_changes_follow_source_ids_and_preserve_manual_edits_and_order",
    "malformed_profiles_are_rejected_after_decoding",
    "invalid_commands_are_atomic_and_timing_bounds_apply_in_both_directions",
    "c2_seeded_commands_preserve_invariants_and_copies_are_independent",
    "skip_running_still_waits_and_deadline_is_inclusive",
    "c3_stop_continue_waits_and_invalid_input",
    "c4_independent_directions_and_profiles",
    # launchy-store
    "tests::failed_rename_removes_only_the_staged_file",
    "tests::failure_before_replacement_leaves_original_and_removes_temporary_file",
    "lock_holder",
    "os_releases_lock_after_process_exit",
    "checks_inputs_before_events_ports_or_platform_error",
    "saving_during_execution_updates_the_next_run_only",
    "damaged_future_and_invalid_documents_are_preserved",
    "same_revision_writers_cannot_both_commit",
    "invalid_drafts_and_stale_revisions_cannot_replace_current_config",
    "missing_file_is_empty_and_version_one_round_trips",
    "unlocked_readers_never_see_a_partial_replacement",
    "racing_readers_see_an_entire_committed_revision",
    # launchy-windows portable tests
    "audio::switch::algorithm_tests::a1_propagates_listing_and_read_failures_before_writes",
    "audio::switch::algorithm_tests::a1_rejects_saved_id_in_other_flow_or_removed_from_active_list",
    "audio::switch::algorithm_tests::a1_reports_partial_when_second_role_fails",
    "audio::switch::algorithm_tests::a1_reports_partial_if_verification_read_fails_or_never_converges",
    "audio::switch::algorithm_tests::a1_reports_unavailable_policy_and_denied_first_write",
    "audio::switch::algorithm_tests::a1_selects_exact_id_among_duplicate_names_and_polls_both_roles",
    "audio::switch::algorithm_tests::a1_switching_uses_ids_even_if_reading_friendly_names_would_fail",
    "audio::switch::algorithm_tests::a1_writes_only_mismatching_role_and_does_not_activate_when_satisfied",
    "process::tests::close_only_targets_the_same_path_sid_and_session",
    "process::tests::expired_enumeration_never_posts_close",
    "process::tests::partial_delivery_waits_for_the_process",
    "process::tests::known_access_denial_does_not_prevent_closing_other_instances",
    "process::tests::path_normalization_preserves_name_and_rejects_unsupported_inputs",
    "process::tests::recheck_at_delivery_avoids_a_reassigned_handle",
    "process::tests::rechecks_liveness_and_window_owner_before_posting",
    "process::tests::skip_waits_for_any_match_and_start_another_tracks_only_the_new_process",
    "process::tests::refusal_times_out_after_closing_other_instances_and_stop_applies_to_the_next_step",
    # launchy-ui interaction and workflow
    "empty_state_keyboard_escape_and_theme_persist",
    "tabs_do_not_run_and_shutdown_is_independent",
    "skip_is_consumed_once_and_removed_step_cannot_leave_stale_skip",
    "u3_editor_app_sources_waits_and_separate_device_lists",
    "e1_live_stream_created_in_ui_matches_cli_and_engine_after_reopen",
    "u2_discarded_copy_source_does_not_fall_back_to_another_profile",
    "u1_u2_focus_crud_and_leave",
    "u2_conflict_keeps_draft_until_reload_is_confirmed",
    "u4_busy_preserves_skip_and_close_waits_for_worker",
    "u4_stop_and_continue_show_distinct_step_outcomes",
    "u2_links_move_restore_and_delete",
)
LINUX_TESTS = ("v1_studio_screens",)
WINDOWS_TESTS = (
    "audio::com::windows_tests::a2_enumerates_both_flows_and_activates_policy_without_writing",
    "s2_long_directory_and_locked_destination",
    "process::win32::tests::short_executable_drops_prefix_only_for_application_name",
    "process::win32::tests::executable_prefix_removal_counts_utf16_including_prefix_and_nul",
    "process::win32::tests::non_equivalent_dos_path_keeps_verbatim_prefix",
)
HARDWARE_TEST = "audio::com::windows_tests::a3_hardware_switch_repeat_unplug_and_explicit_shutdown"

CASE = re.compile(r"test (\S+) \.\.\. (ok|FAILED|ignored)(?:, .*)?")
SUMMARY = re.compile(
    r"test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; "
    r"\d+ measured; (\d+) filtered out(?:; finished in .+)?"
)


def read_results(lines):
    passed = []
    ignored = []
    summaries = [line for line in lines if line.startswith("test result:")]
    if not summaries:
        raise ValueError("Missing libtest summaries")
    total_passed = total_ignored = 0
    for line in summaries:
        match = SUMMARY.fullmatch(line)
        if not match:
            raise ValueError(f"Unrecognized libtest summary: {line}")
        status, num_passed, num_failed, num_ignored, num_filtered = match.groups()
        if status != "ok" or int(num_failed) or int(num_filtered):
            raise ValueError(f"Failed or filtered libtest results: {line}")
        total_passed += int(num_passed)
        total_ignored += int(num_ignored)

    for line in lines:
        match = CASE.fullmatch(line)
        if match:
            name, status = match.groups()
            if status == "FAILED":
                raise ValueError(f"Failed test: {name}")
            (passed if status == "ok" else ignored).append(name)
    if (len(passed), len(ignored)) != (total_passed, total_ignored):
        raise ValueError("Libtest summaries disagree with passed or ignored cases")
    return passed, ignored


def check(log, windows, frames):
    lines = log.splitlines()
    passed, ignored = read_results(lines)
    passed_ids = set(passed)
    expected_tests = COMMON_TESTS + (WINDOWS_TESTS if windows else LINUX_TESTS)
    if len(passed_ids) < len(expected_tests):
        raise ValueError(f"Only {len(passed_ids)} distinct tests passed")
    required = ["e1_", "u1_", "u2_", "u3_", "u4_", "a1_", "c1_", "c2_", "c3_", "c4_"]
    if windows:
        required.extend(["a2_", "s2_long_directory_and_locked_destination"])
        # These harness-free targets report their results via exact stdout lines.
        for marker in ("P2 window probe passed", "P2 EXE paths passed: Unicode, junction, long",
                       "K2 and P2 passed", "P3 passed"):
            if marker not in lines:
                raise ValueError(f"Missing Windows result: {marker}")
        if ignored != [HARDWARE_TEST]:
            raise ValueError(f"Expected only A3 to be skipped: {ignored}")
    else:
        required.append("v1_studio_screens")
        if ignored:
            raise ValueError(f"Skipped tests: {ignored}")
        states = ["empty", "new", "steps", "waiting", "error", "editor", "close-app"]
        expected = {
            f"{theme}-{size}-{state}.png"
            for theme in ("Dark", "Light")
            for size in ("1120x740-1", "800x560-1", "800x560-1.5")
            for state in states + (["skip"] if size.startswith("1120") else [])
        }
        actual = {p.name for p in frames.glob("*.png") if p.stat().st_size > 0}
        if actual != expected:
            raise ValueError(f"Unexpected V1 frames: {expected ^ actual}")
    for prefix in required:
        if not any(name.split("::")[-1].startswith(prefix) for name in passed_ids):
            raise ValueError(f"Missing successful test: {prefix}")
    missing = set(expected_tests) - passed_ids
    if missing:
        raise ValueError(f"Missing required test cases: {', '.join(sorted(missing))}")
    print(f"{len(passed)} tests passed; ignored: {ignored}")


if __name__ == "__main__":
    check(Path("tests.log").read_text(encoding="utf-8"), sys.argv[1] == "windows",
          Path("target/frames"))
