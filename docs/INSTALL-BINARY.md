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

Supports x86_64 and ARM64 on macOS, and x86_64 and ARM64 on Linux with glibc.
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
- Checksums detect corruption. The installers do not verify
  `SHA256SUMS.sig`; the release signing method has not been selected.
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

## Tests

```sh
node --test scripts/src/prebuilt-install.test.mjs
```

The tests use a local mock release directory. The PowerShell test runs on Unix
when `pwsh` is available (or set `PWSH` to its executable) and requires Python 3
to create ZIP fixtures.
