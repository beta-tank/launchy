"""Cross-build the Windows test bundle on Linux and run it without Cargo on Windows."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

from check_ci import WINDOWS_LIBTEST, WINDOWS_PROBES
from notices import crate_dir


BUNDLE = Path("target/windows-tests")
LIBRARIES = {"launchy_store", "launchy_windows"}
REQUIRED_EXES = {*WINDOWS_LIBTEST, *WINDOWS_PROBES, "launchy"}
E1_ICONS = ("chevron-up.svg", "plus.svg", "play.svg", "square.svg")


def collect_artifacts(lines):
    executables = {}
    for line in lines:
        message = json.loads(line)
        if message["reason"] == "compiler-message":
            rendered = message["message"].get("rendered")
            if rendered:
                sys.stderr.write(rendered)
        if message["reason"] != "compiler-artifact" or not message.get("executable"):
            continue
        target = message["target"]
        name = target["name"]
        if name not in REQUIRED_EXES:
            continue
        if name == "launchy":
            if target["kind"] != ["bin"] or message["profile"]["test"]:
                continue
        elif name in LIBRARIES:
            if target["kind"] != ["lib"] or not message["profile"]["test"]:
                continue
        elif target["kind"] != ["test"]:
            continue
        path = Path(message["executable"])
        if path.suffix != ".exe":
            raise ValueError(f"Expected a Windows executable for {name}: {path}")
        if name in executables:
            raise ValueError(f"Duplicate Cargo executable for {name}: {path}")
        executables[name] = path
    return executables


def verify_e1_assets(executable, icons):
    binary = executable.read_bytes()
    pe_offset = int.from_bytes(binary[60:64], "little")
    if not binary.startswith(b"MZ") or binary[pe_offset:pe_offset + 4] != b"PE\0\0":
        raise ValueError(f"Expected a PE image: {executable}")
    for icon in E1_ICONS:
        svg = (icons / icon).read_bytes()
        if b"<svg" not in svg or svg not in binary:
            raise ValueError(f"Missing embedded SVG in {executable}: {icon}")


def build(bundle):
    result = subprocess.run(
        ["cargo", "test", "--locked", "--target", "x86_64-pc-windows-msvc", "--no-run",
         "--message-format=json-render-diagnostics",
         "-p", "launchy-store", "-p", "launchy-cli", "-p", "launchy-windows", "-p", "launchy-ui"],
        stdout=subprocess.PIPE, encoding="utf-8",
    )
    executables = collect_artifacts(result.stdout.splitlines())
    result.check_returncode()
    missing = REQUIRED_EXES - executables.keys()
    if missing:
        raise ValueError(f"Missing Cargo executables: {', '.join(sorted(missing))}")
    verify_e1_assets(
        executables["interaction"], crate_dir("gpui-kit-assets", "1.1.0") / "assets/icons",
    )
    bundle.mkdir(parents=True, exist_ok=True)
    for name, executable in executables.items():
        shutil.copyfile(executable, bundle / f"{name}.exe")
    print(f"Copied {len(executables)} executables to {bundle}")


def run(bundle):
    bundle = bundle.resolve()
    env = os.environ.copy()
    env["LAUNCHY_TEST_CLI"] = str(bundle / "launchy.exe")
    env.pop("LAUNCHY_PACKAGED_CLI", None)
    commands = {}
    for name, (passes, ignores, filtered) in WINDOWS_LIBTEST.items():
        filters = ("--exact", *passes, *ignores) if filtered else ()
        commands[name] = ("--format=pretty", "--color=never", *filters)
    commands.update({name: () for name in WINDOWS_PROBES})

    failed = False
    with Path("tests.log").open("w", encoding="utf-8", newline="\n") as log:
        def write(text):
            print(text, end="", flush=True)
            log.write(text)

        for name, args in commands.items():
            exe = bundle / f"{name}.exe"
            write(f"\n=== {exe.name} ===\n")
            try:
                with subprocess.Popen(
                    [str(exe), *args], env=env, stdin=subprocess.DEVNULL,
                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                    encoding="utf-8", errors="replace",
                ) as child:
                    for line in child.stdout:
                        write(line)
                    code = child.wait()
                if code:
                    failed = True
                    write(f"\n{exe.name} exited with status {code}\n")
            except OSError as error:
                failed = True
                write(f"Cannot run {exe.name}: {error}\n")

    validation = subprocess.run(
        [sys.executable, "-X", "utf8", "-B", "scripts/check_ci.py", "windows"], check=False,
    )
    return int(failed or validation.returncode != 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("build", "run"))
    command = parser.parse_args().command
    if command == "build" and not sys.platform.startswith("linux"):
        parser.error("build requires Linux")
    if command == "run" and sys.platform != "win32":
        parser.error("run requires Windows")
    sys.stdout.reconfigure(encoding="utf-8")
    try:
        if command == "build":
            build(BUNDLE)
            return 0
        return run(BUNDLE)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(error, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
