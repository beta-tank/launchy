import contextlib
import io
import json
from pathlib import Path
import subprocess
import unittest
from unittest.mock import MagicMock, patch

from check_ci import E1, HARDWARE_TEST, WINDOWS_LIBTEST, WINDOWS_PROBES, WIN32_TESTS
from windows_tests import E1_ICONS, build, collect_artifacts, run, verify_e1_assets


def artifact(name, kind, *, test=False, executable=None):
    return json.dumps({
        "reason": "compiler-artifact",
        "target": {"kind": [kind], "name": name},
        "profile": {"test": test},
        "executable": executable,
    })


class WindowsTests(unittest.TestCase):
    def test_collects_selected_artifacts_not_cli_unit_tests_or_portable_suites(self):
        lines = [
            artifact("launchy", "bin", test=True, executable="deps/launchy-unit.exe"),
            artifact("launchy", "bin", executable="debug/launchy.exe"),
            artifact("launchy_store", "lib"),
            artifact("launchy_store", "lib", test=True, executable="deps/store-unit.exe"),
            artifact("windows_e2e", "test", executable="deps/windows_e2e-hash.exe"),
            artifact("workflow", "test", test=True, executable="deps/workflow-hash.exe"),
            artifact("launchy-desktop", "bin", executable="debug/launchy-desktop.exe"),
            json.dumps({"reason": "build-finished", "success": True}),
        ]
        self.assertEqual(collect_artifacts(lines), {
            "launchy": Path("debug/launchy.exe"),
            "launchy_store": Path("deps/store-unit.exe"),
            "windows_e2e": Path("deps/windows_e2e-hash.exe"),
        })

    def test_rejects_duplicate_and_non_windows_executables(self):
        cli = artifact("launchy", "bin", executable="debug/launchy.exe")
        with self.assertRaisesRegex(ValueError, "Duplicate Cargo executable"):
            collect_artifacts([cli, cli])
        with self.assertRaisesRegex(ValueError, "Expected a Windows executable"):
            collect_artifacts([artifact("launchy", "bin", executable="debug/launchy")])

    @patch("windows_tests.subprocess.run")
    def test_build_rejects_missing_artifacts_before_creating_bundle(self, cargo):
        cargo.return_value = subprocess.CompletedProcess(
            [], 0, stdout=artifact("launchy", "bin", executable="debug/launchy.exe"),
        )
        bundle = MagicMock()
        with self.assertRaisesRegex(ValueError, "Missing Cargo executables: .*windows_e2e"):
            build(bundle)
        bundle.mkdir.assert_not_called()
        command = cargo.call_args.args[0]
        self.assertEqual(command[:6], [
            "cargo", "test", "--locked", "--target", "x86_64-pc-windows-msvc", "--no-run",
        ])
        self.assertIn("--message-format=json-render-diagnostics", command)

    def test_verifies_svg_payload_not_just_the_icon_name(self):
        exe = Path("interaction.exe")
        header = b"MZ" + bytes(58) + (64).to_bytes(4, "little") + b"PE\0\0"
        icons = {name: f"<svg>{name}</svg>".encode() for name in E1_ICONS}
        image = header + b"".join(icons.values())
        with patch.object(Path, "read_bytes", autospec=True,
                          side_effect=lambda path: image if path == exe else icons[path.name]):
            verify_e1_assets(exe, Path("icons"))
            image = image.replace(icons["plus.svg"], b"icons/plus.svg")
            with self.assertRaisesRegex(ValueError, "Missing embedded SVG.*plus.svg"):
                verify_e1_assets(exe, Path("icons"))
            image = image.replace(b"MZ", b"xx", 1)
            with self.assertRaisesRegex(ValueError, "Expected a PE image"):
                verify_e1_assets(exe, Path("icons"))

    @patch("windows_tests.subprocess.run")
    @patch("windows_tests.subprocess.Popen")
    def test_runs_remaining_suites_and_checks_log_after_nonzero_exit_or_launch_failure(
        self, popen, check
    ):
        console = io.StringIO()
        log = io.StringIO()
        bundle = Path("target/windows-tests").resolve()
        invoked = {}

        def launch(command, *, env, **kwargs):
            path, *args = command
            name = Path(path).stem
            invoked[name] = args
            self.assertEqual(Path(path).parent, bundle)
            self.assertEqual(env["LAUNCHY_TEST_CLI"], str(bundle / "launchy.exe"))
            self.assertNotIn("LAUNCHY_PACKAGED_CLI", env)
            self.assertEqual(kwargs["encoding"], "utf-8")
            if name == "storage":
                raise FileNotFoundError(path)
            child = MagicMock()
            child.__enter__.return_value = child
            child.stdout = ["юникод\n"]
            child.wait.return_value = 2 if name == "cli" else 0
            return child

        popen.side_effect = launch
        check.return_value = subprocess.CompletedProcess([], 0)
        with (
            patch.dict("os.environ", {"LAUNCHY_PACKAGED_CLI": "release.exe"}),
            patch.object(Path, "open") as open_log,
            contextlib.redirect_stdout(console),
        ):
            open_log.return_value.__enter__.return_value = log
            self.assertEqual(run(bundle), 1)
        open_log.assert_called_once_with("w", encoding="utf-8", newline="\n")
        self.assertEqual(console.getvalue(), log.getvalue())
        self.assertIn("cli.exe exited with status 2", log.getvalue())
        self.assertIn("Cannot run storage.exe", log.getvalue())
        self.assertIn("юникод", log.getvalue())
        self.assertEqual(set(invoked), WINDOWS_LIBTEST.keys() | WINDOWS_PROBES.keys())
        self.assertEqual(invoked["launchy_windows"][2:], ["--exact", *WIN32_TESTS, HARDWARE_TEST])
        self.assertEqual(invoked["interaction"][2:], ["--exact", E1])
        self.assertEqual(invoked["windows_e2e"], [])
        check.assert_called_once()
        self.assertEqual(check.call_args.args[0][1:], ["-X", "utf8", "-B", "scripts/check_ci.py", "windows"])

    @patch("windows_tests.subprocess.run", return_value=subprocess.CompletedProcess([], 1))
    @patch("windows_tests.subprocess.Popen")
    def test_failed_log_validation_controls_exit_even_if_all_suites_exit_successfully(
        self, popen, _check
    ):
        child = popen.return_value.__enter__.return_value
        child.stdout = []
        child.wait.return_value = 0
        with patch.object(Path, "open"), contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(run(Path("target/windows-tests")), 1)
