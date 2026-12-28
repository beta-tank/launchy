"""Assemble and check the Windows release ZIP on the Linux build host."""
import hashlib
import os
from pathlib import Path
import re
import tempfile
import tomllib
from zipfile import ZIP_DEFLATED, ZipFile

from check_assets import verify
from notices import PROJECT, collect, crate_dir


SHADERS = PROJECT / "scripts/gpui-shaders"
RELEASE = PROJECT / "target/x86_64-pc-windows-msvc/release"
HLSL_SHA256 = "2ad091dc17a94084f160656f1bedd7fb76dbe0691e6a2908bd952cd94695b8e2"
DXBC_SHA256 = "9546becedf53826aaabcca16438b29a13fc068d90993e50f31182c660479107e"


def check_shaders():
    packages = tomllib.loads((PROJECT / "Cargo.lock").read_text())["package"]
    versions = [p["version"] for p in packages if p["name"] == "gpui_renderer_d3d11"]
    if versions != ["0.3.0"]:
        raise ValueError("Review GPUI renderer update; see scripts/gpui-shaders/README.md")
    source = crate_dir("gpui_renderer_d3d11", versions[0]) / "src/shaders.hlsl"
    if hashlib.sha256(source.read_bytes()).hexdigest() != HLSL_SHA256:
        raise ValueError("GPUI HLSL source changed; rebuild the shaders")
    digest = hashlib.sha256()
    for path in sorted(SHADERS.glob("*.cso")):
        digest.update(path.name.encode("ascii"))
        digest.update(path.read_bytes())
    if digest.hexdigest() != DXBC_SHA256:
        raise ValueError("Unexpected GPUI shader bytecode")


def check_pe(name, binary, subsystem):
    offset = int.from_bytes(binary[60:64], "little")
    if (binary[:2] != b"MZ" or binary[offset:offset+6] != b"PE\0\0\x64\x86"
            or binary[offset+24:offset+26] != b"\x0b\x02"
            or int.from_bytes(binary[offset+92:offset+94], "little") != subsystem):
        raise ValueError(f"Incorrect x64 PE or subsystem: {name}")


def packaged_readme():
    # CI distributes a five-file ZIP. Keep its documentation and screenshot
    # links tied to the tested commit even after the default branch advances.
    text = (PROJECT / "README.md").read_text(encoding="utf-8")
    repository = os.environ.get("GITHUB_REPOSITORY")
    revision = os.environ.get("GITHUB_SHA")
    if repository and revision:
        base = f"https://github.com/{repository}"

        def absolute(match):
            label, path = match.groups()
            kind = "raw" if label.startswith("!") else "blob"
            return f"{label}({base}/{kind}/{revision}/{path})"

        text = re.sub(r"(!?\[[^\]\n]*\])\(((?:docs/|scripts/|AGENTS\.md)[^)\s]*)\)", absolute, text)
    return text.encode("utf-8")


def package():
    check_shaders()
    version = tomllib.loads((PROJECT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    dist = PROJECT / "dist"
    dist.mkdir(exist_ok=True)
    name = f"Launchy-{version}-windows-x64.zip"
    files = {
        "launchy.exe": (RELEASE / "launchy.exe").read_bytes(),
        "launchy-desktop.exe": (RELEASE / "launchy-desktop.exe").read_bytes(),
        "README.md": packaged_readme(),
        "LICENSE": (PROJECT / "LICENSE").read_bytes(),
        "THIRD-PARTY.txt": collect().encode("utf-8"),
    }
    with tempfile.TemporaryDirectory(dir=dist) as tmp:
        archive = Path(tmp) / name
        with ZipFile(archive, "w", ZIP_DEFLATED) as output:
            for filename, data in files.items():
                output.writestr(filename, data)
        with ZipFile(archive) as result:
            if result.namelist() != list(files) or any(
                not data or result.read(filename) != data for filename, data in files.items()
            ):
                raise ValueError("Unexpected or damaged package contents")
            check_pe("launchy.exe", result.read("launchy.exe"), 3)
            desktop = result.read("launchy-desktop.exe")
            check_pe("launchy-desktop.exe", desktop, 2)
            if b"PerMonitorV2" not in desktop:
                raise ValueError("Missing GPUI DPI manifest")
            verify(desktop, crate_dir("gpui-kit-assets", "1.1.0"), SHADERS)
        checksum = hashlib.sha256(archive.read_bytes()).hexdigest().upper()
        archive.replace(dist / name)
        (dist / (name + ".sha256")).write_text(f"{checksum}  {name}\n", encoding="ascii")
        print(f"{dist / name}\nSHA256 {checksum}")


if __name__ == "__main__":
    package()
