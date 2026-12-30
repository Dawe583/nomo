# Release artifacts

This document describes `.github/workflows/release.yml`, the workflow that
builds NOMO release artifacts. It builds and packages only. It never creates a
tag, never publishes a GitHub Release, and never runs `npm publish`.

This workflow owns the release assets. The next planned release is `v1.0.2`,
and cutting it needs David's explicit OK. The published `v1.0.1` release is
left as it is: it stays without assets and is not backfilled.

## Artifacts

| File | Contents |
|---|---|
| `nomo-<version>-x86_64-unknown-linux-gnu.tar.gz` | Rust TUI client `nomo-tui` + `LICENSE` |
| `nomo-<version>-aarch64-unknown-linux-gnu.tar.gz` | Rust TUI client `nomo-tui` + `LICENSE` |
| `nomo-<version>-x86_64-unknown-linux-musl.tar.gz` | Static musl build of `nomo-tui` + `LICENSE` |
| `nomo-<version>-aarch64-unknown-linux-musl.tar.gz` | Static musl build of `nomo-tui` + `LICENSE` |
| `nomo-<version>-x86_64-apple-darwin.tar.gz` | Rust TUI client `nomo-tui` + `LICENSE` (cross-compiled on the arm64 macOS runner) |
| `nomo-<version>-aarch64-apple-darwin.tar.gz` | Rust TUI client `nomo-tui` + `LICENSE` |
| `nomo-<version>-x86_64-pc-windows-msvc.zip` | Rust TUI client `nomo-tui.exe` + `LICENSE` |
| `dawe583-nomo-<version>.tgz` | Bundled Node CLI `@dawe583/nomo` for npmjs.org, staged by `scripts/src/package-github-cli.mjs`, packed with `npm pack` |
| `dawe583-nomo-verifier-<version>.tgz` | `@dawe583/nomo-verifier` for npmjs.org, packed with `npm pack` |
| `SHA256SUMS` | `sha256sum` lines for every file above |
| `SHA256SUMS.minisig` | minisign signature of `SHA256SUMS`, only when the `MINISIGN_SECRET_KEY` secret exists |

The npmjs.org target names are `@dawe583/nomo` and `@dawe583/nomo-verifier`.
The unscoped npmjs `nomo` name belongs to another maintainer, and the npm
`@nomo` organisation does not exist (checked 2026-12-30). `packages/verifier`
is still named `@nomo/verifier` until the separate package-rename change
lands, so the workflow renames only its own staging copy before `npm pack`.

The binary name is `nomo-tui` (crate `nomo-tui` in `packages/tui-rs`), not
`nomo`. It is the native terminal frontend that the Node `nomo` CLI launches;
it is not a standalone `nomo` command. The CLI looks for it at
`packages/tui-rs/target/{release,debug}/nomo-tui` or at the path in
`NOMO_TUI_RS_BIN`. On Windows the lookup did not add `.exe`; that is fixed by
Ferro's PR #171, which is pending merge. For now the prebuilt binary must be on
`PATH`, or pointed to with `NOMO_TUI_RS_BIN`, until Ferro's CLI discovery
follow-up lands. The current CLI lookup does not search `PATH`; it checks
`NOMO_TUI_RS_BIN` and `packages/tui-rs/target/{release,debug}/`, so
`NOMO_TUI_RS_BIN` is the override that works today.

`<version>` is the release version: the tag without its leading `v`, or, on a
dry run without a tag, the version in `packages/cli/package.json`. The crate
version in `packages/tui-rs/Cargo.toml` is `0.1.0` and is not used in names.

The Swift packages under `apps/apple` are not release artifacts here.

## Triggers

| Event | Source built | Draft release |
|---|---|---|
| push of tag `v*` | the tagged commit | created, or updated if it is already a draft |
| `workflow_dispatch` with `tag` empty | the selected branch | none; workflow artifacts only (dry run) |
| `workflow_dispatch` with `tag` set | that existing tag | updated only if the release is a draft |

The workflow fails if the tag does not exist, is not `v<major>.<minor>.<patch>`,
or does not match the `packages/cli` version at that tag. It never creates a tag.

If the release for the tag is already published, the draft job fails instead of
changing it. The backfill path stays for draft releases only. `v1.0.1` is
published, so it is refused and left as it is.

Every run uploads a `release-bundle` workflow artifact containing all files
and `SHA256SUMS`, plus per-target artifacts.

## npm publish

Not automated. The target is npmjs.org with `@dawe583/nomo` and
`@dawe583/nomo-verifier`. `release.yml` keeps a commented `npm-publish` job
sketch that would require a dispatch input and an environment with required
reviewers, and would publish both tarballs with `--provenance --access public`
using npm trusted publishing (`id-token: write`), so no npm token is needed.
Publishing needs David's explicit OK. The existing manual GitHub Packages path
is `.github/workflows/publish-nomo-github-package.yml`.

## Signing and provenance

**Build provenance.** The `checksums` job runs
`actions/attest-build-provenance` (pinned by commit SHA) over every file in
`dist/`, with `id-token: write` and `attestations: write`. No secret is
needed. Verify a downloaded file with:

```sh
gh attestation verify <file> --repo Dawe583/nomo
```

**minisign.** If the repository secret `MINISIGN_SECRET_KEY` exists, the
workflow signs `SHA256SUMS` and writes `SHA256SUMS.minisig`. If the secret
does not exist, the step prints a skip message and succeeds. If the key is
password-protected, the password is read from the optional secret
`MINISIGN_PASSWORD`. The workflow never generates a key. The key pair is
created only when David approves a release.

**Public key placement.** Once the key exists, commit the minisign public key
as `packaging/minisign.pub` and publish the same text in the release notes and
install docs, so users can verify without trusting the repository alone:

```sh
minisign -V -p packaging/minisign.pub -m SHA256SUMS -x SHA256SUMS.minisig
```

The file does not exist yet.

## Testing

1. Actions, "Release artifacts", "Run workflow", leave `tag` empty. This is a
   dry run: it uploads workflow artifacts and touches no release.
   `workflow_dispatch` can only be started once the workflow file is on the
   default branch.
2. Download `release-bundle` and run `sha256sum -c SHA256SUMS`.
3. Backfill of an existing tag: run with `tag` set to an existing tag whose
   release is a draft. Only do this with the owner's OK.

Hosted GitHub Actions jobs on this account previously did not start because of
account billing (issues #34, #98, #110). Do not resolve that by spending money.
The same artifacts can be built locally:

```sh
cargo build --release --locked --manifest-path packages/tui-rs/Cargo.toml
node scripts/src/package-github-cli.mjs --out /tmp/nomo-pkg
(cd /tmp/nomo-pkg && npm pack --ignore-scripts --pack-destination /tmp/nomo-out)
```
