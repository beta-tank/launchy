from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import notices


class NoticeCollection(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.tree = [
            "accesskit v0.24.1", "accesskit_consumer v0.38.0",
            "accesskit_windows v0.34.0", "gpui-kit-assets v1.1.0",
        ]
        for entry in self.tree:
            license_id = "MIT OR Apache-2.0" if entry.startswith("accesskit") else "Apache-2.0"
            self.make_crate(entry, license_id)
        kit = self.crate_path("gpui-kit-assets", "1.1.0")
        (kit / "LICENSE-LUCIDE").write_text("Lucide Icons", encoding="utf-8")
        gpui = self.crate_path("gpui", "0.3.0")
        gpui.mkdir()
        (gpui / "LICENSE-APACHE").write_text("Apache License", encoding="utf-8")

        self.sysroot = self.root / "Rust 🦀 sysroot"
        self.rust_docs = self.sysroot / "share/doc/rust"
        (self.rust_docs / "licenses").mkdir(parents=True)
        for name in ("MIT", "Apache-2.0", "BSD-2-Clause", "LLVM-exception", "Unicode-3.0"):
            (self.rust_docs / "licenses" / f"{name}.txt").write_text(
                f"Rust {name} text", encoding="utf-8"
            )
        (self.rust_docs / "COPYRIGHT-library.html").write_text(
            "<!DOCTYPE html><html><head><title>Metadata</title></head><body>"
            "<h1>Copyright notices for The Rust Standard Library</h1>"
            "<p>Copyright: <b>The Rust Project Developers</b></p>"
            "<details><summary>License A &amp; B</summary><pre>Line one\nLine two</pre></details>"
            "</body></html>", encoding="utf-8"
        )

    def crate_path(self, name, version):
        return self.root / f"{name}-{version}"

    def make_crate(self, entry, license_id):
        name, version = entry.split()
        crate = self.crate_path(name, version[1:])
        crate.mkdir()
        (crate / "Cargo.toml").write_text(
            f'[package]\nname = "{name}"\nlicense = "{license_id}"\n', encoding="utf-8"
        )

    def command(self, args, **kwargs):
        if args[0] == "cargo":
            return "\n".join(self.tree)
        if args == ["rustc", "+1.101.0", "--print", "sysroot"]:
            return str(self.sysroot) + "\r\n"
        raise AssertionError(f"Unexpected command: {args}")

    def collect(self):
        with (
            patch.object(notices, "crate_dir", side_effect=self.crate_path),
            patch.object(notices.subprocess, "check_output", side_effect=self.command),
        ):
            return notices.collect()

    def test_accesskit_includes_chromium_bsd_and_accesskit_attribution(self):
        text = self.collect()
        self.assertIn("Copyright 2024 The AccessKit Authors.", text)
        self.assertIn("Copyright 2018 The kurbo Authors.", text)
        self.assertIn("Copyright 2015 The Chromium Authors.", text)
        self.assertIn("Copyright 2018 The Chromium Authors.", text)
        self.assertIn("Copyright 2021 The Chromium Authors.", text)
        self.assertIn("Redistributions in binary form must reproduce", text)

    def test_rust_std_uses_pinned_sysroot_and_keeps_notice_text(self):
        text = self.collect()
        self.assertIn("The Rust Project Developers", text)
        self.assertIn("License A & B", text)
        self.assertIn("Line one\nLine two", text)
        self.assertIn("Rust MIT text", text)
        self.assertIn("Rust Apache-2.0 text", text)
        self.assertNotIn("<pre>", text)

    def test_missing_rust_std_notice_fails_collection(self):
        (self.rust_docs / "COPYRIGHT-library.html").unlink()
        with self.assertRaisesRegex(FileNotFoundError, "COPYRIGHT-library.html"):
            self.collect()

    def test_uses_reviewed_mit_notices_for_locked_taffy_and_seahash(self):
        for entry in ("taffy v0.16.1", "seahash v4.1.0"):
            self.make_crate(entry, "MIT")
            self.tree.append(entry)
        text = self.collect()
        self.assertIn("Copyright (c) 2026 Taffy Authors", text)
        self.assertIn("SeaHash authors listed in the manifest: ticki, Tom Almeida.", text)

    def test_rejects_missing_notices_for_unreviewed_versions(self):
        for entry in ("accesskit v0.24.2", "taffy v0.16.2", "seahash v4.1.1"):
            with self.subTest(entry=entry):
                self.make_crate(entry, "MIT")
                self.tree.append(entry)
                try:
                    with self.assertRaisesRegex(RuntimeError, f"Review missing license: {entry}"):
                        self.collect()
                finally:
                    self.tree.pop()
