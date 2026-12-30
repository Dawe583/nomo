# Releasing NOMO

Short release procedure for NOMO. For compatibility details and existing release
blockers, see [the versioning plan](VERSIONING-AND-UPDATE-PLAN.md) and
[the release runbook](RELEASE.md).

## Versioning

NOMO uses [Semantic Versioning](https://semver.org/): `MAJOR.MINOR.PATCH`.
Product tags are `vX.Y.Z`. The earlier `desktop-v*` tags belong to the retired
VOID desktop application.

- **Major:** incompatible changes to the CLI, MCP tools, SDK, or persisted data.
- **Minor:** backward-compatible features.
- **Patch:** backward-compatible fixes. Do not silently rewrite signed ledger
  records; document any migration required by a persisted-format change.

The first tagged NOMO release was `v1.0.1`; there is no `v1.0.0` tag.

## Approval requirements

Each of the following requires David's explicit approval through Kai for the
specific release:

1. Creating or pushing a release tag.
2. Publishing a GitHub Release, including attaching or replacing assets on an
   already published release.
3. Publishing any package to npm or GitHub Packages.

Preparing a release branch, updating the changelog, running local checks, and
building local artifacts do not publish anything. Never move a published tag;
fix a bad public release with a new version.

## Release steps

1. Choose the version and record compatibility or migration notes in
   [CHANGELOG.md](../CHANGELOG.md).
2. On a clean release branch from current `main`, update the workspace versions:
   ```sh
   node scripts/src/set-version.mjs X.Y.Z
   node scripts/src/set-version.mjs X.Y.Z --check
   ```
   Also review versions not updated by this script, including
   `server.json`, lockfiles, and the separate Rust crate. Release archives use
   the product release version, which can differ from the Rust crate version.
3. Move the relevant entries from `[Unreleased]` into a new dated
   `[X.Y.Z] - YYYY-MM-DD` section, leave an empty `[Unreleased]` section, and
   update the comparison links. Open a signed-off pull request for review.
   Merging to `main` also requires David's approval.
4. Run the release checks on the reviewed commit:
   ```sh
   pnpm run typecheck
   pnpm test
   pnpm run build
   cargo test --locked --manifest-path packages/tui-rs/Cargo.toml
   ```
   Record failures and checks that could not run.
5. **David's approval required:** create and push only the approved annotated
   tag on the approved commit:
   ```sh
   git tag -a vX.Y.Z <approved-commit> -m "NOMO X.Y.Z"
   git push origin refs/tags/vX.Y.Z
   ```
6. Build the npm tarballs and the Rust `nomo-tui` archives for macOS, Linux,
   and Windows. Name binary archives `nomo-X.Y.Z-<target-triple>.tar.gz`, or
   `.zip` on Windows, and generate a single `SHA256SUMS` covering all archives.
   Put them in a draft GitHub Release for review. `SHA256SUMS.sig` is reserved
   for a detached signature; the signing method has not been selected.
7. Verify the draft: check every expected asset, run `sha256sum -c SHA256SUMS`,
   and install an archive on a clean user account. Fill in the Homebrew formula
   if Homebrew distribution is being prepared.
8. **David's approval required:** publish the GitHub Release.
9. **Separate approval from David required:** publish the approved npm
   tarballs. The public npm name or scope is still undecided.
10. Check the public downloads and record the result. Update a Homebrew tap only
    after David has chosen that tap.
