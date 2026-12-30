# Release artifacts

This document describes `.github/workflows/release.yml`, the workflow that
builds NOMO release artifacts. It builds and packages only. It never creates a
tag, never publishes a GitHub Release, and never runs `npm publish`.

## Artifacts

| File | Contents |
|---|---|
| `nomo-<version>-x86_64-unknown-linux-gnu.tar.gz` | Rust TUI client `nomo-tui` + `LICENSE` |
| `nomo-<version>-aarch64-unknown-linux-gnu.tar.gz` | Rust TUI client `nomo-tui` + `LICENSE` |
| `nomo-<version>-x86_64-apple-darwin.tar.gz` | Rust TUI client `nomo-tui` + `LICENSE` (cross-compiled on the arm64 macOS runner) |
| `nomo-<version>-aarch64-apple-darwin.tar.gz` | Rust TUI client `nomo-tui` + `LICENSE` |
| `nomo-<version>-x86_64-pc-windows-msvc.zip` | Rust TUI client `nomo-tui.exe` + `LICENSE` |
| `dawe583-nomo-<version>.tgz` | Bundled Node CLI `@dawe583/nomo`, staged by `scripts/src/package-github-cli.mjs`, packed with `npm pack` |
| `nomo-verifier-<version>.tgz` | `@nomo/verifier`, packed with `npm pack` |
| `SHA256SUMS` | `sha256sum` lines for every file above |
| `SHA256SUMS.sig` / `SHA256SUMS.bundle` | Reserved for signatures. Not produced yet. |

The binary name is `nomo-tui` (crate `nomo-tui` in `packages/tui-rs`), not
`nomo`. It is the native terminal frontend that the Node `nomo` CLI launches;
it is not a standalone `nomo` command. The CLI looks for it at
`packages/tui-rs/target/{release,debug}/nomo-tui` or at the path in
`NOMO_TUI_RS_BIN`. On Windows the lookup does not add `.exe`, so a Windows
install path for the prebuilt binary still needs a decision.

`<version>` is the release version: the tag without its leading `v`, or, on a
dry run without a tag, the version in `packages/cli/package.json`. The crate
version in `packages/tui-rs/Cargo.toml` is `0.1.0` and is not used in names.

The Swift packages under `apps/apple` are not release artifacts here.

## Triggers

| Event | Source built | Draft release |
|---|---|---|
| push of tag `v*` | the tagged commit | created, or updated if it is already a draft |
| `workflow_dispatch` with `tag` empty | the selected branch | none; workflow artifacts only (dry run) |
| `workflow_dispatch` with `tag: v1.0.1` | that existing tag | updated only if the release is a draft |

The workflow fails if the tag does not exist, is not `v<major>.<minor>.<patch>`,
or does not match the `packages/cli` version at that tag. It never creates a tag.

If the release for the tag is already published, the draft job fails instead of
changing it. `v1.0.1` is a published release with no assets, so backfilling it
needs an explicit owner decision first.

Every run uploads a `release-bundle` workflow artifact containing all files
and `SHA256SUMS`, plus per-target artifacts.

## npm publish

Not automated. The existing manual path is
`.github/workflows/publish-nomo-github-package.yml` (dispatch from `main`,
GitHub Packages, `@dawe583/nomo`). `release.yml` keeps a commented
`npm-publish` job sketch that would require a dispatch input and an
environment with required reviewers. Whether and where npm packages are
published is an owner decision (`docs/RELEASE.md`, blocker 1).

## Signing

Not enabled and no secrets are required. The commented placeholder in the
`checksums` job shows keyless cosign (`SHA256SUMS.bundle`, needs
`id-token: write`) and minisign (`SHA256SUMS.sig`, needs a secret key).

## Testing

1. Push this branch and open Actions, "Release artifacts", "Run workflow",
   leave `tag` empty. This is a dry run: it uploads workflow artifacts and
   touches no release.
2. Download `release-bundle` and run `sha256sum -c SHA256SUMS`.
3. Backfill of an existing tag: run with `tag` set to an existing tag. Only
   do this with the owner's OK, and note that a published release is refused.

Hosted GitHub Actions jobs on this account previously did not start because of
account billing (issues #34, #98, #110). Do not resolve that by spending money.
The same artifacts can be built locally:

```sh
cargo build --release --locked --manifest-path packages/tui-rs/Cargo.toml
node scripts/src/package-github-cli.mjs --out /tmp/nomo-pkg
(cd /tmp/nomo-pkg && npm pack --ignore-scripts --pack-destination /tmp/nomo-out)
(cd packages/verifier && npm pack --ignore-scripts --pack-destination /tmp/nomo-out)
```
