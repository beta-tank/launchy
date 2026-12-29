"""Collect notices from the locked Windows production dependency graph."""
from html.parser import HTMLParser
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib


PROJECT = Path(__file__).resolve().parent.parent
LICENSES = PROJECT / "scripts/licenses"

# LICENSE-MIT and LICENSE.chromium match at both locked upstream revisions:
# https://github.com/AccessKit/accesskit/tree/a55d3e1a18bb9ef0e4bccc9083fb13c3e0ad8969
# https://github.com/AccessKit/accesskit/tree/c88605b96d04431f9c3c792464a0f2f253480e94
# The published source files carry additional copyright lines beyond those licenses.
ACCESSKIT_COPYRIGHT_YEARS = {
    "accesskit v0.24.1": (2021, 2023),
    "accesskit_consumer v0.38.0": (2021, 2022, 2023),
    "accesskit_windows v0.34.0": (2021, 2022, 2023, 2024),
}


def accesskit_notices(key):
    mit = ["MIT License", ""]
    mit.extend(
        f"Copyright {year} The AccessKit Authors. All rights reserved."
        for year in ACCESSKIT_COPYRIGHT_YEARS[key]
    )
    if key == "accesskit v0.24.1":
        mit.append("Copyright 2018 The kurbo Authors.")
    mit += ["", (LICENSES / "accesskit-mit.txt").read_text(encoding="utf-8").strip()]

    chromium = (LICENSES / "accesskit-chromium.txt").read_text(encoding="utf-8").strip()
    return "\n".join(mit), (
        "Chromium-derived portions (BSD)\n\n"
        "Copyright 2018 The Chromium Authors. All rights reserved.\n"
        "Copyright 2021 The Chromium Authors. All rights reserved.\n\n" + chromium
    )


class CopyrightText(HTMLParser):
    blocks = {"h1", "h2", "h3", "p", "li", "div", "summary", "pre"}

    def __init__(self):
        super().__init__()
        self.body = self.preformatted = False
        self.parts = []

    def handle_starttag(self, tag, attrs):
        if tag == "body":
            self.body = True
        if self.body and tag in self.blocks:
            self.parts.append("\n")
        if tag == "pre":
            self.preformatted = True

    def handle_endtag(self, tag):
        if self.body and tag in self.blocks:
            self.parts.append("\n")
        if tag == "pre":
            self.preformatted = False
        if tag == "body":
            self.body = False

    def handle_data(self, data):
        if self.body:
            self.parts.append(data if self.preformatted else re.sub(r"\s+", " ", data))


def rust_std_notices():
    channel = tomllib.loads((PROJECT / "rust-toolchain.toml").read_text(encoding="utf-8"))[
        "toolchain"
    ]["channel"]
    sysroot = subprocess.check_output(
        ["rustc", f"+{channel}", "--print", "sysroot"], text=True, encoding="utf-8"
    ).strip()
    docs = Path(sysroot) / "share/doc/rust"
    copyright_path = docs / "COPYRIGHT-library.html"
    parser = CopyrightText()
    parser.feed(copyright_path.read_text(encoding="utf-8-sig"))
    parser.close()
    copyright_text = "".join(parser.parts).strip()
    if not copyright_text:
        raise ValueError(f"Missing Rust standard library notice text: {copyright_path}")
    sections = [f"Rust standard library ({channel})", copyright_text]
    # License texts for the in-tree components listed in COPYRIGHT-library.html.
    for name in ("Apache-2.0", "MIT", "BSD-2-Clause", "LLVM-exception", "Unicode-3.0"):
        path = docs / "licenses" / f"{name}.txt"
        text = path.read_text(encoding="utf-8-sig").strip()
        if not text:
            raise ValueError(f"Empty Rust standard library license: {path}")
        sections.append(f"Rust standard library: {name}\n\n{text}")
    return "\n\n".join(sections)


def crate_dir(name, version):
    registry = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry/src"
    root, = registry.glob(f"index.crates.io-*/{name}-{version}")
    return root


def notice_files(root, meta):
    files = {p for p in root.iterdir() if p.name.lower().startswith(
        ("license", "licence", "copying", "notice", "unlicense", "copyright"))}
    if "license-file" in meta:
        files.add(root / meta["license-file"])
    # The locked packages contain additional Unicode tables and spin code.
    for path in {
        "regex-syntax": ["src/unicode_tables/LICENSE-UNICODE"],
        "tracing-core": ["src/spin/LICENSE"],
        "gpui-kit-assets": ["LICENSE-LUCIDE"],
    }.get(meta["name"], []):
        files.add(root / path)
    for path in files:
        if not path.exists() or not path.resolve().is_relative_to(root.resolve()):
            raise ValueError(f"Missing or external notice: {path}")
    return files


def collect():
    tree = subprocess.check_output([
        "cargo", "tree", "--locked", "--target", "x86_64-pc-windows-msvc",
        "-p", "launchy-ui", "-p", "launchy-cli", "-e", "normal",
        "--prefix", "none", "--format", "{p}",
    ], text=True, encoding="utf-8")
    crates = sorted({tuple(line.split()[:2]) for line in tree.splitlines()
                     if line.strip() and not line.startswith("launchy-")})
    notices = {}
    inventory = []
    for name, version in crates:
        key = f"{name} {version}"
        root = crate_dir(name, version[1:])
        meta = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["package"]
        license_id = meta.get("license", meta.get("license-file"))
        if not license_id:
            raise ValueError(f"Missing license declaration: {key}")
        annotation = ""
        if key in ACCESSKIT_COPYRIGHT_YEARS:
            annotation = "; Chromium-derived portions: BSD-3-Clause"
            for body in accesskit_notices(key):
                notices.setdefault(body, []).append(key)
        inventory.append(f"{key}: {license_id}{annotation}")
        files = notice_files(root, meta)
        # Reviewed crates.io archives without their own Apache text or NOTICE.
        # Changes to this list require checking the new archive.
        if name == "gpui-kit-assets":
            files.add(root.parent / "gpui-0.3.0/LICENSE-APACHE")
        if not files and key not in ACCESSKIT_COPYRIGHT_YEARS:
            if key in {
                "gpui-kit v1.1.0", "lyon_geom v1.0.20", "lyon_path v1.0.19", "mac v0.1.1",
                "profiling v1.0.18", "profiling-procmacros v1.0.18", "svg_fmt v0.4.5",
            } and "Apache-2.0" in license_id:
                files = [root.parent / "gpui-0.3.0/LICENSE-APACHE"]
            elif name.startswith("rust-i18n-"):
                files = [root.parent / ("rust-i18n-" + version[1:]) / "LICENSE"]
            elif key == "taffy v0.16.1" and license_id == "MIT":
                # https://raw.githubusercontent.com/DioxusLabs/taffy/d0ab9cf7344d702d2d24774d31e5237bde989c14/LICENSE
                files = [LICENSES / "taffy-0.16.1-mit.txt"]
            elif key == "seahash v4.1.0" and license_id == "MIT":
                # No license file in the published crate or at the referenced upstream URL:
                # https://gitlab.redox-os.org/redox-os/seahash/-/raw/94b632aeac099031c373599313d5b5f0acbbaec0/LICENSE
                # Use the manifest's MIT declaration and author attribution.
                mit = (PROJECT / "LICENSE").read_text(encoding="utf-8").split("Permission is", 1)[1]
                body = "MIT License\n\nSeaHash authors listed in the manifest: ticki, Tom Almeida.\n\n"
                notices.setdefault(body + "Permission is" + mit.strip("\n"), []).append(key)
                continue
            else:
                raise RuntimeError("Review missing license: " + key)
        for path in sorted(files):
            for text in (sorted(path.rglob("*")) if path.is_dir() else [path]):
                if text.is_file():
                    body = text.read_text(encoding="utf-8-sig").strip()
                    if not body:
                        raise ValueError(f"Empty notice: {text}")
                    notices.setdefault(body, []).append(key)
    missing = {f"{name} {version}" for name, version in crates} - {
        key for group in notices.values() for key in group
    }
    if missing:
        raise ValueError(f"Missing notices: {missing}")
    result = "\n".join(inventory) + "\n"
    for name, version in crates:
        if name == "option-ext":
            result += (
                "\nThe unmodified source for option-ext (MPL-2.0) is available at\n"
                f"https://crates.io/api/v1/crates/{name}/{version[1:]}/download\n"
            )
    for body, names in notices.items():
        result += "\n\n" + ", ".join(names) + "\n\n" + body
    if "Lucide Icons" not in result or "Apache License" not in result:
        raise ValueError("Missing GPUI Kit or Lucide license")
    return result + "\n\n" + rust_std_notices() + "\n"


if __name__ == "__main__":
    Path(sys.argv[1]).write_text(collect(), encoding="utf-8")
