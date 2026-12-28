import contextlib
import io
import unittest
from unittest.mock import Mock

from check_ci import COMMON_TESTS, WINDOWS_TESTS, check


RUN_TESTS = (
    "checks_inputs_before_events_ports_or_platform_error",
    "saving_during_execution_updates_the_next_run_only",
)
A3 = "audio::com::windows_tests::a3_hardware_switch_repeat_unplug_and_explicit_shutdown"
MARKERS = ("P2 window probe passed", "P2 EXE paths passed: Unicode, junction, long",
           "K2 and P2 passed", "P3 passed")


def summary(passed, *, failed=0, ignored=0, filtered=0):
    status = "FAILED" if failed else "ok"
    return (f"test result: {status}. {passed} passed; {failed} failed; {ignored} ignored; "
            f"0 measured; {filtered} filtered out; finished in 0.00s")


def windows_log(*, run_tests=RUN_TESTS, skip=A3, markers=MARKERS):
    passed = [name for name in COMMON_TESTS + WINDOWS_TESTS if name not in RUN_TESTS]
    return "\n".join([
        *(f"test {name} ... ok" for name in passed),
        f"test {skip} ... ignored, hardware",
        summary(len(passed), ignored=1),
        *(f"test {name} ... ok" for name in run_tests),
        summary(len(run_tests)) if run_tests else "",
        *markers,
    ])


class CheckCiTests(unittest.TestCase):
    def check_windows(self, log):
        with contextlib.redirect_stdout(io.StringIO()):
            check(log, windows=True, frames=None)

    def test_substitute_tests_do_not_hide_missing_required_target(self):
        log = windows_log(run_tests=())
        log += "\ntest unrelated_one ... ok\ntest unrelated_two ... ok\n" + summary(2)
        with self.assertRaisesRegex(ValueError, RUN_TESTS[0]):
            self.check_windows(log)

    def test_filtering_words_in_an_unrelated_diagnostic_are_allowed(self):
        log = windows_log() + "\nHelper reports: 2 filtered out candidates\n"
        self.check_windows(log)
        self.check_windows(log.replace("\n", "\r\n"))

    def test_each_libtest_summary_must_be_clean(self):
        for bad_summary in (
            summary(0, filtered=1),
            summary(0, failed=1),
            summary(0, ignored=1),
            "test result: ok. 0 passed; 0 failed; 0 ignored;",
        ):
            with self.subTest(bad_summary=bad_summary), self.assertRaises(ValueError):
                self.check_windows(windows_log() + "\n" + bad_summary)

    def test_missing_suite_summary_is_rejected(self):
        with self.assertRaises(ValueError):
            self.check_windows(windows_log().replace(summary(2), ""))

    def test_only_the_exact_hardware_test_can_be_ignored(self):
        with self.assertRaises(ValueError):
            self.check_windows(windows_log(skip="unrelated_a3_hardware_placeholder"))

    def test_windows_markers_are_required(self):
        for marker in MARKERS:
            with self.subTest(marker=marker), self.assertRaisesRegex(ValueError, marker):
                log = windows_log(markers=[item for item in MARKERS if item != marker])
                self.check_windows(log)

    def test_windows_cases_cannot_be_replaced_by_similarly_named_tests(self):
        for name in WINDOWS_TESTS:
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, name):
                self.check_windows(windows_log().replace(name, name + "_standin"))

    def test_linux_requires_v1_case_and_all_nonempty_frames(self):
        frames = Mock()
        frames.glob.return_value = [
            Mock(stat=Mock(return_value=Mock(st_size=1)))
            for _ in range(44)
        ]
        names = [
            f"{theme}-{size}-{state}.png"
            for theme in ("Dark", "Light")
            for size, states in (
                ("1120x740-1", "empty new steps waiting error editor close-app skip"),
                ("800x560-1", "empty new steps waiting error editor close-app"),
                ("800x560-1.5", "empty new steps waiting error editor close-app"),
            )
            for state in states.split()
        ]
        for frame, name in zip(frames.glob.return_value, names):
            frame.name = name
        passed = COMMON_TESTS + ("v1_studio_screens",)
        log = "\n".join([*(f"test {name} ... ok" for name in passed), summary(len(passed))])
        with contextlib.redirect_stdout(io.StringIO()):
            check(log, windows=False, frames=frames)
        with self.assertRaisesRegex(ValueError, "v1_studio_screens"):
            check(log.replace("v1_studio_screens", "another_case"), windows=False, frames=frames)
        frames.glob.return_value[0].stat.return_value.st_size = 0
        with self.assertRaisesRegex(ValueError, "Unexpected V1 frames"):
            check(log, windows=False, frames=frames)
