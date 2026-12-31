# Install the prebuilt NOMO terminal client

These installers install `nomo-tui` (`nomo-tui.exe` on Windows), built from
`packages/tui-rs`. It is the Rust terminal frontend and is not a standalone
replacement for the Node.js `nomo` CLI. To install the complete CLI from source,
use [the source installer](../scripts/install-nomo.sh).

The published v1.0.1 release has no downloadable assets. These installers need
a published GitHub Release containing the platform archive and `SHA256SUMS`.

## macOS and Linux

```sh
sh install.sh
sh install.sh --version v1.0.2
NOMO_INSTALL_DIR="$HOME/bin" sh install.sh
```

Supports x86_64 and ARM64 on macOS and Linux. On Linux, the installer uses GNU/glibc
builds by default and automatically selects a static musl build when glibc is
absent, for example on Alpine Linux. To choose explicitly:

```sh
NOMO_LIBC=musl sh install.sh
sh install.sh --libc gnu
```

`NOMO_LIBC` accepts `auto`, `gnu`, or `musl`. The installer does not fall back
to a different Linux build if the selected archive is missing.
The script is POSIX sh and can also be run from standard input:
`sh -s -- --version v1.0.2 < install.sh`.

## Windows

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1
powershell -ExecutionPolicy Bypass -File .\install.ps1 -Version v1.0.2 -InstallDir "$HOME\bin"
```

Supports Windows x86_64.

## Behavior

- The default version is the latest stable GitHub Release. `NOMO_VERSION`
  selects a pinned version, with or without the `v` prefix.
- The default destination is `~/.local/bin`. `NOMO_INSTALL_DIR` overrides it.
  Neither installer uses sudo or administrator rights, changes shell profiles,
  or changes the persistent PATH.
- The existing `nomo` CLI is left untouched.
- Before extracting anything, the installer checks the archive's SHA-256
  against `SHA256SUMS`. A missing, duplicate, invalid or mismatched checksum
  stops the installation and preserves any existing binary.
- Checksums detect corruption. Optional minisign and GitHub attestation
  verification are described below.
- Archives contain `nomo-tui` at the root. The installers also accept it inside
  a top-level directory named like the archive without its extension.
- `NOMO_RELEASE_BASE_URL` can point to an HTTPS mirror, or a local `file://`
  directory, with the same `latest/download/` and `download/vX.Y.Z/` layout as
  GitHub Releases.

After installation, point the NOMO CLI at the downloaded frontend:

```sh
export NOMO_TUI_RS_BIN="$HOME/.local/bin/nomo-tui"
nomo tui
```

## Signature verification

Starting with the planned v1.0.2 release, releases are intended to include a
minisign signature, `SHA256SUMS.minisig`, and GitHub artifact attestations.
No official minisign public key exists yet. Obtain the trusted public key
through a trusted channel once David approves and publishes it.

```sh
NOMO_MINISIGN_PUBLIC_KEY="$TRUSTED_KEY" sh install.sh
sh install.sh --minisign-public-key ./minisign.pub
```

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1 -MinisignPublicKey "$env:TRUSTED_KEY"
```

The key can be the base64 minisign public key or the path to a public key file.
If a key is provided and `minisign` is installed, the installer verifies the
original bytes of `SHA256SUMS` before installing anything. A missing or invalid
signature stops installation. If no key is provided, or if `minisign` is not
installed, the installer reports that the signature was not verified and still
checks SHA-256.

GitHub artifact attestations provide an additional optional check. Download
the release archive and run:

```sh
gh attestation verify ./nomo-1.0.2-x86_64-unknown-linux-gnu.tar.gz --repo Dawe583/nomo
```

The installers do not run this GitHub CLI check automatically.

## Tests

```sh
node --test scripts/src/prebuilt-install.test.mjs
```

The tests use a local mock release directory. The PowerShell test runs on Unix
when `pwsh` is available (or set `PWSH` to its executable) and requires Python 3
to create ZIP fixtures. Signature tests use `minisign` when available, or the
executable named by `MINISIGN`; otherwise they use a compatible Node.js test
verifier. Test keys are generated only for the duration of each test.
