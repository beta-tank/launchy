import contextlib
import io
import unittest
from unittest.mock import Mock

from check_ci import LINUX_TESTS, WINDOWS_LIBTEST, WINDOWS_PROBES, check


A3 = "audio::com::windows_tests::a3_hardware_switch_repeat_unplug_and_explicit_shutdown"
MARKERS = tuple(marker for markers in WINDOWS_PROBES.values() for marker in markers)


def summary(passed, *, failed=0, ignored=0, filtered=0):
    status = "FAILED" if failed else "ok"
    return (f"test result: {status}. {passed} passed; {failed} failed; {ignored} ignored; "
            f"0 measured; {filtered} filtered out; finished in 0.00s")


def windows_log(*, markers=MARKERS):
    lines = []
    for passed, skipped, filtered in WINDOWS_LIBTEST.values():
        lines.extend(f"test {name} ... ok" for name in passed)
        lines.extend(f"test {name} ... ignored, hardware" for name in skipped)
        lines.append(summary(len(passed), ignored=len(skipped), filtered=filtered))
    return "\n".join([*lines, *markers])


class CheckCiTests(unittest.TestCase):
    def check_windows(self, log):
        with contextlib.redirect_stdout(io.StringIO()):
            check(log, windows=True, frames=None)

    def test_substitute_tests_do_not_hide_missing_required_target(self):
        first, second = WINDOWS_LIBTEST["run"][0]
        log = windows_log().replace(first, "unrelated_one").replace(second, "unrelated_two")
        with self.assertRaisesRegex(ValueError, first):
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
            summary(0).replace("0 measured", "1 measured"),
            "test result: ok. 0 passed; 0 failed; 0 ignored;",
        ):
            with self.subTest(bad_summary=bad_summary), self.assertRaises(ValueError):
                self.check_windows(windows_log() + "\n" + bad_summary)

    def test_missing_suite_summary_is_rejected(self):
        with self.assertRaises(ValueError):
            self.check_windows(windows_log().replace(summary(2), "", 1))

    def test_windows_filter_counts_must_be_exact(self):
        for old, new in ((18, 17), (4, 0)):
            with self.subTest(old=old, new=new), self.assertRaisesRegex(
                ValueError, "Unexpected Windows libtest summaries"
            ):
                self.check_windows(windows_log().replace(f"{old} filtered out", f"{new} filtered out"))

    def test_only_the_exact_hardware_test_can_be_ignored(self):
        with self.assertRaises(ValueError):
            self.check_windows(windows_log().replace(A3, "unrelated_a3_hardware_placeholder"))

    def test_windows_markers_are_required(self):
        for marker in MARKERS:
            with self.subTest(marker=marker), self.assertRaisesRegex(ValueError, marker):
                log = windows_log(markers=[item for item in MARKERS if item != marker])
                self.check_windows(log)

    def test_windows_cases_cannot_be_replaced_by_similarly_named_tests(self):
        names = (*WINDOWS_LIBTEST["launchy_windows"][0], *WINDOWS_LIBTEST["interaction"][0],
                 "s2_long_directory_and_locked_destination")
        for name in names:
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, name):
                self.check_windows(windows_log().replace(name, name + "_standin"))

    def test_linux_requires_v1_case_and_all_nonempty_frames(self):
        frames = Mock()
        frames.glob.return_value = [
            Mock(stat=Mock(return_value=Mock(st_size=1)))
            for _ in range(50)
        ]
        names = [
            f"{theme}-{size}-{state}.png"
            for theme in ("Dark", "Light")
            for size, states in (
                ("1120x740-1", "empty new steps waiting error editor close-app audio skip"),
                ("800x560-1", "empty new steps waiting error editor close-app audio"),
                ("800x560-1.5", "empty new steps waiting error editor close-app audio"),
            )
            for state in states.split()
        ]
        for frame, name in zip(frames.glob.return_value, names):
            frame.name = name
        passed = LINUX_TESTS
        log = "\n".join([*(f"test {name} ... ok" for name in passed), summary(len(passed))])
        with contextlib.redirect_stdout(io.StringIO()):
            check(log, windows=False, frames=frames)
        with self.assertRaisesRegex(ValueError, "Failed or filtered"):
            check(log.replace("0 filtered out", "1 filtered out"), windows=False, frames=frames)
        with self.assertRaisesRegex(ValueError, "v1_studio_screens"):
            check(log.replace("v1_studio_screens", "another_case"), windows=False, frames=frames)
        frames.glob.return_value[0].stat.return_value.st_size = 0
        with self.assertRaisesRegex(ValueError, "Unexpected V1 frames"):
            check(log, windows=False, frames=frames)
