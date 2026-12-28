import contextlib
from pathlib import Path
import runpy
import sys
import tempfile
import unittest
from unittest.mock import patch


SHADER_MODULES = (
    "quad", "opaque_quad", "shadow", "path_tile", "underline",
    "monochrome_sprite", "subpixel_sprite", "polychrome_sprite",
)
SCRIPT = Path(__file__).with_name("check_assets.py").resolve()


class AssetChecks(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.kit = self.root / "kit"
        icons = self.kit / "assets/icons"
        icons.mkdir(parents=True)
        (self.kit / "default-icons.txt").write_text(
            "icons/play.svg\nicons/square.svg\n", encoding="utf-8"
        )
        self.play = icons / "play.svg"
        self.play.write_bytes(b'<svg id="play"/>')
        self.square = icons / "square.svg"
        self.square.write_bytes(b'<svg id="square"/>')

        self.build = self.root / "target/release/build/gpui_renderer_d3d11"
        self.shaders = self.build / "shader-run/out"
        self.shaders.mkdir(parents=True)
        for module in SHADER_MODULES:
            for stage in ("vs", "ps"):
                path = self.shaders / f"{module}_{stage}.cso"
                path.write_bytes(b"DXBC" + path.stem.encode("ascii"))
        self.exe = self.root / "launchy-desktop.exe"
        self.exe.write_bytes(
            self.play.read_bytes() + self.square.read_bytes()
            + b"".join(path.read_bytes() for path in self.shaders.glob("*.cso"))
        )

    def run_check(self):
        with (
            contextlib.chdir(self.root),
            patch.object(sys, "argv", [str(SCRIPT), str(self.exe)]),
            patch("notices.crate_dir", return_value=self.kit),
        ):
            runpy.run_path(str(SCRIPT), run_name="__main__")

    def test_selects_shader_output_among_other_cargo_units(self):
        crate = self.build / "crate/out"
        crate.mkdir(parents=True)
        (crate / "libgpui_renderer_d3d11.rlib").touch()
        script = self.build / "build-script/out"
        script.mkdir(parents=True)
        (script / "build_script_build.exe").touch()

        self.run_check()

    def test_rejects_no_shader_output(self):
        for path in self.shaders.glob("*.cso"):
            path.unlink()
        with self.assertRaisesRegex(ValueError, "found 0"):
            self.run_check()

    def test_rejects_multiple_shader_outputs(self):
        other = self.build / "other-run/out"
        other.mkdir(parents=True)
        (other / "quad_vs.cso").write_bytes(b"DXBC")
        with self.assertRaisesRegex(ValueError, "found 2"):
            self.run_check()

    def test_rejects_wrong_shader_name_even_with_sixteen_files(self):
        (self.shaders / "quad_vs.cso").rename(self.shaders / "typo_vs.cso")
        with self.assertRaisesRegex(ValueError, "missing.*quad_vs.cso.*extra.*typo_vs.cso"):
            self.run_check()

    def test_rejects_non_dxbc_shader_even_if_present_in_exe(self):
        invalid = b"invalid shader"
        (self.shaders / "quad_vs.cso").write_bytes(invalid)
        self.exe.write_bytes(self.exe.read_bytes() + invalid)
        with self.assertRaisesRegex(ValueError, "expected DXBC.*quad_vs.cso"):
            self.run_check()

    def test_rejects_dxbc_bytes_missing_from_exe(self):
        (self.shaders / "quad_vs.cso").write_bytes(b"DXBC different bytecode")
        with self.assertRaisesRegex(ValueError, "Missing embedded D3D11 shader: quad_vs.cso"):
            self.run_check()

    def test_rejects_default_icon_missing_from_exe(self):
        self.exe.write_bytes(self.exe.read_bytes().replace(self.play.read_bytes(), b""))
        with self.assertRaisesRegex(ValueError, "Missing embedded icon: icons/play.svg"):
            self.run_check()

    def test_rejects_missing_toolbar_icon_in_list(self):
        (self.kit / "default-icons.txt").write_text("icons/play.svg\n", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "Missing required toolbar icons"):
            self.run_check()
