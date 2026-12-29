# Publishing a Launchy Release

Publishing requires a manual dispatch of **Publish Release** by someone with
write access to the repository. CI builds and tests the Windows package; only
the separate release workflow can publish it. GitHub must have
`.github/workflows/release.yml` on the default branch before the workflow can
be dispatched. If the repository restricts release tag creation, its rules
must permit the workflow's `GITHUB_TOKEN` to create the tag.

## Release from `main`

1. After merging, use the automatic CI run for the push to `main`. If it
   reused a PR run and did not produce a Preview, choose
   **Actions → Launchy Preview → Run workflow** on `main` and leave
   `build_only` unchecked.
2. Wait for the full run to succeed. Copy the numeric run ID from the run
   URL (`…/actions/runs/123456789`).
3. Open **Actions → Publish Release → Run workflow**, choose `main`, and enter
   that ID in `ci_run_id`. Or dispatch from the repository with GitHub CLI:

   ```sh
   gh workflow run release.yml --ref main -f ci_run_id=123456789
   ```

The CI run must come from a push or manual dispatch in this repository on the
same branch **and commit** as the release dispatch. If the branch advanced,
select a new full run for the new commit. The latest attempt of the selected
run must have completed successfully with all five build, test, and Preview jobs and its
`preview-<commit SHA>-<attempt>` artifact still available. If a partial rerun
was used, choose **Re-run all jobs** before dispatching the release.

The workflow checks the ZIP's SHA-256 against the `.sha256` file and the test
report, and checks the report's commit and CI run. It publishes the original
Windows ZIP, `.sha256`, and `report.txt` as GitHub Release assets. The assets
remain available with the Release after the Actions artifact expires. The
Release tag is the publication number; the ZIP name and binaries retain the
tested Cargo version (for example, `0.1.0-preview.1`). The release notes record
both versions and link to the verified CI attempt.

## Tag policy

[`RELEASE_MAJOR`](../RELEASE_MAJOR) is the maintainer-controlled major number, written as a
non-negative integer without leading zeros. A release tag is exactly
`vMAJOR.MINOR.PATCH`, with no leading zeros in the components. The workflow
reads all Git tags, including those without a GitHub Release. Lightweight tags
have no creation timestamp, so it takes the numerically greatest version for
the configured major and increments its patch. For example, `v0.1.9` becomes
`v0.1.10`. With no matching tag, it starts at `v0.1.0` for major `0` or
`vMAJOR.0.0` for a new nonzero major.

Other majors and names such as `v0.2.0-preview.1` do not advance the version.
An existing Release entry with the proposed name blocks publication. If another
publisher creates the proposed tag during the upload, GitHub rejects the new
tag and the draft stays unpublished.

## If publication is interrupted

Release dispatches are serialized across branches. The workflow uploads and
checks all three assets on a draft, creates a Git tag pointing at the verified
commit, then publishes that draft. GitHub rejects creation if the tag name is
already taken.

If a run fails after creating a draft, check its log and the Releases page
before retrying. A draft without a tag can block a retry. A tag that was
already created advances the next version. Check that the draft belongs to
the failed dispatch before removing it. Leave published releases and tags in
place. If publication already succeeded, use the existing release.
