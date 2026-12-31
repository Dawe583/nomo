# Draft Homebrew formula

`nomo-tui.rb` installs the prebuilt Rust terminal client `nomo-tui` on macOS
and Linux. Linux uses the x86_64 and ARM64 GNU builds. Users who need static musl
builds, for example on Alpine Linux, can use the shell installer with
`NOMO_LIBC=musl`. The terminal client requires the separate NOMO Node.js CLI
to run a workbench session.

The intended tap is **Dawe583/homebrew-nomo**, which Homebrew addresses as
`dawe583/nomo`. This repository has not been created and requires David's
approval. The committed formula contains placeholders. Leave the published
v1.0.1 release unchanged; the first formula release is planned as v1.0.2.

## Tap layout

```text
homebrew-nomo/
  README.md
  LICENSE
  Formula/
    nomo-tui.rb
```

| This repository | Tap repository |
| --- | --- |
| `packaging/homebrew/nomo-tui.rb`, with release values filled in | `Formula/nomo-tui.rb` |
| A short description and installation instructions | `README.md` |
| `LICENSE` | `LICENSE` |

The filename determines the formula name: `nomo-tui.rb` contains
`class NomoTui < Formula`.

## Install

Once the tap exists and contains a published formula:

```sh
brew tap dawe583/nomo
brew install dawe583/nomo/nomo-tui
```

Upgrade or remove it with:

```sh
brew upgrade dawe583/nomo/nomo-tui
brew uninstall dawe583/nomo/nomo-tui
```

Then connect the terminal client to the NOMO CLI:

```sh
export NOMO_TUI_RS_BIN="$(brew --prefix nomo-tui)/bin/nomo-tui"
nomo tui
```

## Update the formula

Download `SHA256SUMS` and `SHA256SUMS.minisig` from the release. Once the
official minisign public key has been approved and published, verify the
checksum file with that trusted key:

```sh
minisign -V -P "$NOMO_MINISIGN_PUBLIC_KEY" -m /path/to/SHA256SUMS -x /path/to/SHA256SUMS.minisig
```

No official minisign public key exists yet. You can also optionally verify a
downloaded archive with
`gh attestation verify ./nomo-1.0.2-x86_64-unknown-linux-gnu.tar.gz --repo Dawe583/nomo`.

Fill the formula locally:

```sh
node packaging/homebrew/update-formula.mjs 1.0.2 /path/to/SHA256SUMS
```

An optional third argument selects another formula file, such as an existing
tap checkout:

```sh
node packaging/homebrew/update-formula.mjs 1.0.2 /path/to/SHA256SUMS /path/to/homebrew-nomo/Formula/nomo-tui.rb
```

The script requires all four platform checksums and writes nothing if
validation fails. It can also update a previously filled formula to a new
version. If the target tap file does not exist yet, update the formula in this
repository and copy it into the tap.

Copy the filled formula into the tap's `Formula/nomo-tui.rb`, then verify it:

```sh
brew audit --strict --online dawe583/nomo/nomo-tui
brew test dawe583/nomo/nomo-tui
```

Push updates to the tap only with David's approval after the corresponding
NOMO release is published.
