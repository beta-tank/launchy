import hashlib
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import package


def image(subsystem):
    binary = bytearray(160)
    binary[:2] = b"MZ"
    binary[60] = 64
    binary[64:70] = b"PE\0\0\x64\x86"
    binary[88:90] = b"\x0b\x02"
    binary[156] = subsystem
    return bytes(binary) + b"PerMonitorV2"


class PackageTests(unittest.TestCase):
    @patch.dict("os.environ", GITHUB_REPOSITORY="owner/launchy", GITHUB_SHA="abc123")
    def test_ci_readme_links_to_the_packaged_revision(self):
        with TemporaryDirectory() as tmp, patch.object(package, "PROJECT", Path(tmp)):
            (Path(tmp) / "README.md").write_text(
                "![Launchy](docs/images/launchy.png) [Guide](AGENTS.md) [Site](https://example.org)"
            )
            self.assertEqual(package.packaged_readme(), (
                b"![Launchy](https://github.com/owner/launchy/raw/abc123/docs/images/launchy.png) "
                b"[Guide](https://github.com/owner/launchy/blob/abc123/AGENTS.md) [Site](https://example.org)"
            ))

    def test_checked_in_shaders_match_the_pinned_bytecode(self):
        # CI runs Python tests before Cargo has populated the local registry.
        with patch.object(package, "HLSL_SHA256", hashlib.sha256(b"test").hexdigest()):
            with TemporaryDirectory() as tmp:
                source = Path(tmp) / "src/shaders.hlsl"
                source.parent.mkdir()
                source.write_bytes(b"test")
                with patch.object(package, "crate_dir", return_value=Path(tmp)):
                    package.check_shaders()
                    source.write_bytes(b"changed")
                    with self.assertRaisesRegex(ValueError, "HLSL"):
                        package.check_shaders()

    def test_reject_wrong_machine_and_subsystem(self):
        with self.assertRaisesRegex(ValueError, "x64 PE"):
            package.check_pe("desktop", image(3), 2)
        with self.assertRaisesRegex(ValueError, "x64 PE"):
            package.check_pe("cli", image(3).replace(b"\x64\x86", b"\x4c\x01"), 3)

    def test_archive_contains_only_the_two_checked_images_and_documents(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "Cargo.toml").write_text('[workspace.package]\nversion="1"')
            (root / "README.md").write_text("readme")
            (root / "LICENSE").write_text("license")
            (root / "launchy.exe").write_bytes(image(3))
            (root / "launchy-desktop.exe").write_bytes(image(2))
            (root / "helper.exe").write_bytes(image(3))
            with (
                patch.object(package, "PROJECT", root),
                patch.object(package, "RELEASE", root),
                patch.object(package, "check_shaders"),
                patch.object(package, "crate_dir", return_value=root),
                patch.object(package, "verify") as verify,
                patch.object(package, "collect", return_value="notices"),
            ):
                package.package()
                verify.assert_called_once_with(image(2), root, package.SHADERS)
            archive = root / "dist/Launchy-1-windows-x64.zip"
            checksum = hashlib.sha256(archive.read_bytes()).hexdigest().upper()
            self.assertEqual(archive.with_suffix(".zip.sha256").read_text(), f"{checksum}  {archive.name}\n")
            with ZipFile(archive) as data:
                self.assertEqual(set(data.namelist()), {
                    "launchy.exe", "launchy-desktop.exe", "LICENSE", "README.md", "THIRD-PARTY.txt",
                })
                self.assertEqual(data.read("THIRD-PARTY.txt"), b"notices")
