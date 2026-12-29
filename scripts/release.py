"""Promote a verified CI Preview to a GitHub Release without rebuilding it."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib
from urllib.parse import urlencode


PROJECT = Path(__file__).resolve().parents[1]
NUMBER = r"(?:0|[1-9][0-9]*)"
TAG = re.compile(rf"v({NUMBER})\.({NUMBER})\.({NUMBER})")
CI_JOBS = {
    "Build Windows x64 ZIP (Linux)",
    "Compile Windows tests and run MSVC Clippy (Linux)",
    "linux",
    "windows",
    "preview",
}


def api(endpoint, *options, body=None):
    command = ["gh", "api", endpoint, *options]
    data = None
    if body is not None:
        command += ["--input", "-", "-H", "Content-Type: application/json"]
        data = json.dumps(body)
    response = subprocess.run(command, input=data, text=True, stdout=subprocess.PIPE, check=True)
    return json.loads(response.stdout)


def select_preview(run_path, repository_id, branch, sha):
    run = api(run_path)
    if (run["path"] != ".github/workflows/ci.yml"
            or run["event"] not in {"push", "workflow_dispatch"}
            or (run.get("head_repository") or {}).get("id") != repository_id
            or run["head_branch"] != branch or run["head_sha"] != sha
            or (run["status"], run["conclusion"]) != ("completed", "success")):
        raise ValueError("Select a successful ci.yml push or manual run from this repository, branch and commit")

    attempt = run["run_attempt"]
    pages = api(f"{run_path}/attempts/{attempt}/jobs", "--paginate", "--slurp")
    successful_jobs = {
        job["name"] for page in pages for job in page["jobs"]
        if job["conclusion"] == "success" and job["head_sha"] == sha
        and job.get("run_attempt", attempt) == attempt
    }
    if not CI_JOBS <= successful_jobs:
        raise ValueError("Select full CI with every required job successful in one attempt (Re-run all jobs if needed)")

    name = f"preview-{sha}-{attempt}"
    pages = api(f"{run_path}/artifacts?{urlencode({'name': name})}", "--paginate", "--slurp")
    artifacts = [
        artifact for page in pages for artifact in page["artifacts"]
        if artifact["name"] == name and artifact["expired"] is False
    ]
    if len(artifacts) != 1:
        raise ValueError(f"Expected exactly one unexpired {name} artifact")
    return artifacts[0]["id"], attempt, run["event"]


def next_tag(major_text, tags):
    if not re.fullmatch(NUMBER, major_text):
        raise ValueError("RELEASE_MAJOR must contain a non-negative integer without leading zeros")
    major = int(major_text)
    versions = []
    for tag in tags:
        match = TAG.fullmatch(tag)
        if match:
            version = tuple(map(int, match.groups()))
            if version[0] == major:
                versions.append(version)
    if not versions:
        return "v0.1.0" if major == 0 else f"v{major}.0.0"
    _, minor, patch = max(versions)
    return f"v{major}.{minor}.{patch + 1}"


def sha256(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def verify_assets(directory, version, sha, run_url, event):
    if not re.fullmatch(r"[0-9][0-9A-Za-z.+-]*", version):
        raise ValueError("Invalid Cargo version for the package filename")
    name = f"Launchy-{version}-windows-x64.zip"
    archive, checksum, report = [directory / filename for filename in (name, f"{name}.sha256", "report.txt")]
    assets = (archive, checksum, report)
    if set(directory.iterdir()) != set(assets) or any(p.is_symlink() or not p.is_file() for p in assets):
        raise ValueError("Expected only the original Windows ZIP, its .sha256 and report.txt")

    digest = sha256(archive).upper()
    if checksum.read_text(encoding="ascii") != f"{digest}  {name}\n":
        raise ValueError("ZIP SHA-256 or checksum filename does not match")
    expected_lines = {
        f"Checked out and packaged: {sha}",
        f"Event: {event}, PR head: ",
        f"Run: {run_url}",
        f"Unpacked CLI smoke and K2 passed. SHA256 {digest}",
        "Linux L/G/V passed (see frames artifact); MSVC Clippy and native Windows tests passed.",
    }
    if not expected_lines <= set(report.read_text(encoding="utf-8-sig").splitlines()):
        raise ValueError("Preview report does not match the commit, CI run, ZIP checksum or test results")
    return assets


def publish(repo, sha, run_url, attempt, event, directory):
    version = tomllib.loads((PROJECT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    assets = verify_assets(directory, version, sha, run_url, event)
    # Lightweight tags have no creation timestamp. Compare versions numerically
    # across every page, including Git tags created outside GitHub Releases.
    pages = api(f"{repo}/tags", "--paginate", "--slurp")
    tags = (item["name"] for page in pages for item in page)
    tag = next_tag((PROJECT / "RELEASE_MAJOR").read_text().strip(), tags)
    ref = f"refs/tags/{tag}"
    pages = api(f"{repo}/releases", "--paginate", "--slurp")
    if any(r["tag_name"] == tag for page in pages for r in page):
        raise ValueError(f"{tag} is already in use; see docs/releasing.md before retrying")

    notes = (
        f"Publication tag: `{tag}`. The Windows ZIP is the original verified CI Preview. "
        f"Its filename and binaries retain the Cargo version `{version}`.\n\n"
        f"Commit: `{sha}`\n\n"
        f"[Verified CI attempt {attempt}]({run_url}/attempts/{attempt})"
    )
    print(f"Preparing draft {tag} for {sha}", flush=True)
    draft = api(f"{repo}/releases", "--method", "POST",
                body={"tag_name": tag, "target_commitish": sha, "name": f"Launchy {tag}",
                      "body": notes, "draft": True})
    endpoint = f"{repo}/releases/{draft['id']}"
    print(f"Draft: {draft['html_url']}", flush=True)
    upload = draft["upload_url"].split("{", 1)[0]
    for path in assets:
        asset = api(f"{upload}?{urlencode({'name': path.name})}", "--method", "POST",
                    "--input", str(path), "-H", "Content-Type: application/octet-stream")
        if (asset["name"] != path.name or asset["state"] != "uploaded"
                or asset.get("digest") != f"sha256:{sha256(path)}"):
            raise ValueError(f"Release upload verification failed for {path.name}")

    # Creating a ref is atomic and fails if another publisher has claimed this tag.
    api(f"{repo}/git/refs", "--method", "POST", body={"ref": ref, "sha": sha})
    release = api(endpoint, "--method", "PATCH", body={"draft": False})
    print(f"Published {release['html_url']}")


def main():
    action, = sys.argv[1:]
    env = os.environ
    run_id = env["CI_RUN_ID"]
    if not re.fullmatch(r"[1-9][0-9]*", run_id):
        raise ValueError("CI run ID must be the positive number from the Actions run URL")
    repo = f"repos/{env['GITHUB_REPOSITORY']}"
    sha = env["GITHUB_SHA"]
    if action == "select":
        artifact_id, attempt, event = select_preview(
            f"{repo}/actions/runs/{run_id}", int(env["GITHUB_REPOSITORY_ID"]), env["GITHUB_REF_NAME"], sha,
        )
        with Path(env["GITHUB_OUTPUT"]).open("a") as output:
            output.write(f"artifact-id={artifact_id}\nattempt={attempt}\nevent={event}\n")
    elif action == "publish":
        run_url = f"{env['GITHUB_SERVER_URL']}/{env['GITHUB_REPOSITORY']}/actions/runs/{run_id}"
        publish(repo, sha, run_url, int(env["CI_ATTEMPT"]), env["CI_EVENT"], Path(env["PREVIEW_DIR"]))
    else:
        raise ValueError(f"Unknown action: {action}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
