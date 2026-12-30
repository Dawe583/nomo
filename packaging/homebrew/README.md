# Draft Homebrew formula

`nomo.rb` installs the prebuilt Rust terminal client `nomo-tui` on macOS and
Linux. It requires the separate NOMO Node.js CLI to run a workbench session.
The committed formula contains placeholders because v1.0.1 has no release
assets. No Homebrew tap has been created or chosen.

After downloading a release's `SHA256SUMS`, fill the formula locally:

```sh
node packaging/homebrew/update-formula.mjs 1.0.2 /path/to/SHA256SUMS
```

An optional third argument selects another formula file. The script requires
all four platform checksums and writes nothing if validation fails. It can
also update a previously filled formula to a new version.

Once David chooses a tap, copy the filled formula into that tap's
`Formula/nomo.rb`, then run `brew audit --strict --online` and `brew test`
there.
