from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import release


SHA = "a" * 40
RUN_PATH = "repos/owner/launchy/actions/runs/123"
RUN_URL = "https://github.com/owner/launchy/actions/runs/123"
VERSION = "0.1.0-preview.1"


class TagTests(unittest.TestCase):
    def test_first_tag_for_a_major(self):
        self.assertEqual(release.next_tag("0", []), "v0.1.0")
        self.assertEqual(release.next_tag("2", ["v0.9.9"]), "v2.0.0")

    def test_increments_the_numerically_greatest_git_tag_for_this_major(self):
        tags = [
            "v0.9.90", "v0.10.11", "v0.10.2", "unrelated",
            "v0.997.0-preview.1", "v00.996.0", "v3.0.0",
        ]
        self.assertEqual(release.next_tag("0", tags), "v0.10.12")

    def test_rejects_invalid_major(self):
        for major in ("", "-1", "01", "1.0", "+1"):
            with self.subTest(major=major), self.assertRaisesRegex(ValueError, "RELEASE_MAJOR"):
                release.next_tag(major, [])


class PreviewSelectionTests(unittest.TestCase):
    def setUp(self):
        self.run = {
            "path": ".github/workflows/ci.yml", "event": "workflow_dispatch",
            "head_repository": {"id": 7}, "head_branch": "main", "head_sha": SHA,
            "status": "completed", "conclusion": "success", "run_attempt": 2,
        }
        self.jobs = [{"name": name, "conclusion": "success", "head_sha": SHA, "run_attempt": 2}
                     for name in release.CI_JOBS]
        self.artifacts = [
            {"name": f"preview-{SHA}-1", "id": 40, "expired": False},
            {"name": f"preview-{SHA}-2", "id": 41, "expired": False},
        ]

    def select_preview(self):
        with patch.object(release, "api", side_effect=[self.run, [{"jobs": self.jobs}],
                                                      [{"artifacts": self.artifacts}]]) as api:
            result = release.select_preview(RUN_PATH, 7, "main", SHA)
            api.assert_any_call(f"{RUN_PATH}/attempts/2/jobs", "--paginate", "--slurp")
            return result

    def test_selects_the_exact_artifact_for_the_successful_attempt(self):
        self.assertEqual(self.select_preview(), (41, 2, "workflow_dispatch"))

    def test_rejects_wrong_run_metadata(self):
        for key, value in (("path", ".github/workflows/other.yml"), ("event", "pull_request"),
                           ("head_repository", {"id": 6}), ("head_branch", "dev"),
                           ("head_sha", "b" * 40), ("status", "in_progress"), ("conclusion", "failure")):
            with self.subTest(key=key), patch.dict(self.run, {key: value}):
                with self.assertRaisesRegex(ValueError, "this repository"):
                    self.select_preview()

    def test_build_only_or_partial_rerun_cannot_be_promoted(self):
        for changes in ({"conclusion": "skipped"}, {"run_attempt": 1}):
            with self.subTest(changes=changes), patch.dict(self.jobs[0], changes):
                with self.assertRaisesRegex(ValueError, "every required job"):
                    self.select_preview()

    def test_rejects_expired_missing_or_ambiguous_artifact(self):
        artifact = self.artifacts[1]
        for artifacts in ([], [self.artifacts[0]], [dict(artifact, expired=True)], [artifact, artifact]):
            with self.subTest(artifacts=artifacts):
                self.artifacts = artifacts
                with self.assertRaisesRegex(ValueError, "exactly one unexpired"):
                    self.select_preview()


class PublicationTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "Cargo.toml").write_text(f'[workspace.package]\nversion = "{VERSION}"\n')
        (self.root / "RELEASE_MAJOR").write_text("0\n")
        self.directory = self.root / "preview"
        self.directory.mkdir()
        self.archive = self.directory / f"Launchy-{VERSION}-windows-x64.zip"
        self.archive.write_bytes(b"original ZIP bytes")
        self.digest = release.sha256(self.archive).upper()
        self.checksum = self.archive.with_suffix(".zip.sha256")
        self.checksum.write_text(f"{self.digest}  {self.archive.name}\n")
        self.report = self.directory / "report.txt"
        self.report.write_text(
            f"Checked out and packaged: {SHA}\nEvent: push, PR head: \nRun: {RUN_URL}\n"
            f"Unpacked CLI smoke and K2 passed. SHA256 {self.digest}\n"
            "Linux L/G/V passed (see frames artifact); MSVC Clippy and native Windows tests passed.\n"
        )

    def verify(self):
        return release.verify_assets(self.directory, VERSION, SHA, RUN_URL, "push")

    def publish(self, api_responses):
        with patch.object(release, "PROJECT", self.root), patch.object(release, "api", side_effect=api_responses) as api:
            release.publish("repos/owner/launchy", SHA, RUN_URL, 2, "push", self.directory)
            return api.call_args_list

    def test_rejects_replaced_zip_or_wrong_checksum_filename(self):
        original = self.archive.read_bytes()
        self.archive.write_bytes(b"other ZIP bytes")
        with self.assertRaisesRegex(ValueError, "ZIP SHA-256"):
            self.verify()
        self.archive.write_bytes(original)
        self.checksum.write_text(f"{self.digest}  other.zip\n")
        with self.assertRaisesRegex(ValueError, "checksum filename"):
            self.verify()

    def test_report_must_match_the_run_commit_and_tested_zip(self):
        original = self.report.read_text()
        for value in (SHA, RUN_URL, self.digest, "Event: push", "Linux L/G/V passed"):
            with self.subTest(value=value):
                self.report.write_text(original.replace(value, "incorrect"))
                with self.assertRaisesRegex(ValueError, "report does not match"):
                    self.verify()

    def test_rejects_unexpected_files(self):
        (self.directory / "another.zip").touch()
        with self.assertRaisesRegex(ValueError, "Expected only"):
            self.verify()

    def test_uploads_original_assets_before_creating_ref_and_publishing(self):
        assets = self.verify()
        asset_responses = [
            {"name": path.name, "state": "uploaded", "digest": f"sha256:{release.sha256(path)}"}
            for path in assets
        ]
        calls = self.publish([
            [[]], [[]], {"id": 99, "html_url": "draft", "upload_url": "https://uploads.github.com/asset{?name,label}"},
            *asset_responses, {}, {"html_url": "published release"},
        ])
        self.assertTrue(calls[2].kwargs["body"]["draft"])
        self.assertIn(VERSION, calls[2].kwargs["body"]["body"])
        self.assertEqual([call.args[4] for call in calls[3:6]], [str(path) for path in assets])
        self.assertEqual(calls[6].kwargs["body"], {"ref": "refs/tags/v0.1.0", "sha": SHA})
        self.assertEqual(calls[7].args, ("repos/owner/launchy/releases/99", "--method", "PATCH"))
        self.assertEqual(calls[7].kwargs["body"], {"draft": False})

    def test_git_tag_without_release_on_a_later_page_advances_the_version(self):
        with patch.object(release, "PROJECT", self.root), patch.object(release, "api", side_effect=[
            [[{"name": "v0.1.0"}], [{"name": "v0.1.9"}]], [[]],
            subprocess.CalledProcessError(1, "stop before creation"),
        ]) as api:
            with self.assertRaises(subprocess.CalledProcessError):
                release.publish("repos/owner/launchy", SHA, RUN_URL, 2, "push", self.directory)
            api.assert_any_call("repos/owner/launchy/tags", "--paginate", "--slurp")
            self.assertEqual(api.call_args.kwargs["body"]["tag_name"], "v0.1.10")

    def test_occupied_draft_blocks_publication(self):
        with self.assertRaisesRegex(ValueError, "already in use"):
            self.publish([[[]], [[{"tag_name": "v0.1.0", "draft": True}]]])

    def test_failed_upload_does_not_create_tag(self):
        with self.assertRaisesRegex(ValueError, "upload verification failed"):
            self.publish([
                [[]], [[]], {"id": 99, "html_url": "draft", "upload_url": "https://uploads.github.com/asset"},
                {"name": self.archive.name, "state": "uploaded", "digest": "sha256:wrong"},
            ])

    def test_ref_creation_conflict_does_not_publish_draft(self):
        asset_responses = [
            {"name": path.name, "state": "uploaded", "digest": f"sha256:{release.sha256(path)}"}
            for path in self.verify()
        ]
        with self.assertRaises(subprocess.CalledProcessError):
            self.publish([
                [[]], [[]], {"id": 99, "html_url": "draft", "upload_url": "https://uploads.github.com/asset"},
                *asset_responses, subprocess.CalledProcessError(1, "gh api"),
            ])
