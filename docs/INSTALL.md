# Install NOMO

NOMO 1.0.1 is a local beta installed from source. The
[v1.0.1 release](https://github.com/Dawe583/nomo/releases/tag/v1.0.1) has no
downloadable assets. There is no published npm package, GitHub Packages CLI
release, or desktop installer. The CLI package is planned as `@dawe583/nomo` for
GitHub Packages; do not follow registry installation instructions until it is
published.

Unless marked otherwise, the commands below were run on Linux with Node.js
24.24.0 and pnpm 10.33.0. The installer was tested against an existing checkout
in an isolated home directory.

## Requirements

| Requirement                 | Needed for                                                                                                      |
| --------------------------- | --------------------------------------------------------------------------------------------------------------- |
| Git                         | Cloning and updating the source                                                                                 |
| Node.js 24 or newer         | CLI, MCP proxy, and web interface. The TypeScript CLI runs directly from source; no TypeScript build is needed. |
| pnpm 10 (pinned to 10.33.0) | Installing dependencies from the lockfile                                                                       |
| Rust and Cargo, optional    | Building the default Rust terminal client                                                                       |

Check your tools:

```sh
git --version
node --version
pnpm --version
rustc --version
```

The repository does not declare a minimum Rust version. The locked terminal
dependencies require at least Rust 1.88, and the terminal source uses an API
that needs Rust 1.89. Rust 1.85.1 failed to build it when this guide was
checked. Use a current stable Rust toolchain.

If `pnpm` is not available and Corepack is, run pnpm through Corepack. For
example, in the cloned repository:

```sh
corepack pnpm install --frozen-lockfile
```

The installer itself runs `pnpm` by name. If it cannot find `pnpm`, it tries
`corepack enable pnpm`, which can fail when the Node installation directory is
not writable.

Corepack also needs a writable cache. If you see
`Failed to create cache directory`, set `COREPACK_HOME` to a writable directory
for the current shell:

```sh
export COREPACK_HOME="$HOME/.cache/corepack-home"
```

## Install the `nomo` command on Linux or macOS

```sh
git clone --depth 1 https://github.com/Dawe583/nomo.git "$HOME/.local/share/nomo-cli"
bash "$HOME/.local/share/nomo-cli/scripts/install-nomo.sh"
```

This public repository can be cloned without credentials. The
[installer](../scripts/install-nomo.sh):

1. Checks for Node.js, Git, and pnpm.
2. Reuses the checkout in `$HOME/.local/share/nomo-cli`, or clones one if none
   exists. It does not update an existing checkout.
3. Runs `pnpm install --frozen-lockfile` when `node_modules` is missing or older
   than the lockfile.
4. Builds the Rust terminal with `cargo build --release` in
   `packages/tui-rs` when Cargo is available.
5. Writes the launcher `$HOME/.local/bin/nomo`. It refuses to overwrite a file
   there that it did not create.

If the Rust build fails, or Cargo is missing, the installer prints a warning
but still installs the launcher and exits successfully. Read the output to see
whether the Rust build succeeded.

The installer does not edit PATH. Add the launcher directory to your current
shell, and add the same line to your shell's startup file if you want it in new
terminals:

```sh
export PATH="$HOME/.local/bin:$PATH"
nomo --version
```

Opening a new terminal enables the command only if that terminal already
includes `$HOME/.local/bin` on PATH.

Then prepare your local workspace:

```sh
nomo init
nomo doctor
nomo config
```

`nomo init` creates the local workspace. `nomo doctor` checks the environment.
On a fresh install, warnings about missing ledger files, signing key, or model
provider are expected; the ledger and a development signing key are created on
first use.

## Use a checkout in another directory

```sh
git clone --depth 1 https://github.com/Dawe583/nomo.git
cd nomo
pnpm install --frozen-lockfile
./nomo --version
```

`./nomo`, `pnpm nomo`, and `node packages/cli/bin/nomo.mjs` all run the CLI from
the repository root.

To install a launcher for this checkout, set `NOMO_HOME` to its absolute path.
Running the installer from a checkout does **not** by itself select that
checkout; without `NOMO_HOME`, the script uses `$HOME/.local/share/nomo-cli`.

```sh
export NOMO_HOME="$PWD"
bash scripts/install-nomo.sh
```

The launcher reads `NOMO_HOME` every time it runs, so keep the same value in
each shell that uses the launcher. With `NOMO_HOME` unset, it looks for
`VOID_HOME`, the legacy name, and then falls back to the default directory.
`NOMO_HOME` takes precedence over `VOID_HOME`. Do not set `NOMO_HOME` to an empty
value; the installer refuses it.

You can also link the checkout through pnpm. This alternative was not run for
this guide:

```sh
pnpm setup        # only if pnpm's global bin directory is not on PATH
pnpm link --global
```

## Open the terminal or web interface

From the repository root, build and open the default Rust terminal:

```sh
pnpm tui:rs && pnpm tui
```

This builds the debug version of the terminal client; the installer builds the
release version. The CLI can use either. **The Rust build did not succeed on the
verification machine because its Rust version was too old, and the interactive
terminal was not run.**

If Rust is unavailable, use the TypeScript fallback, which is deprecated:

```sh
pnpm tui --frontend ts
```

To print one frame of the TypeScript terminal and exit:

```sh
./nomo tui --frontend ts --once
```

The interactive terminal needs a TTY. Without a configured model provider, the
workspace shows that no model is connected. See
[the handbook](HANDBOOK.md#6-connect-a-model-provider) to connect one.

Start the local web interface from the repository root:

```sh
pnpm gui
```

This builds the web client and serves it on `127.0.0.1`, port `8081` by default.
The startup message still uses the old name "VOID control plane API". To choose
another port:

```sh
PORT=18081 pnpm gui
```

The web interface was checked by requesting its home page on the alternate
port; browser interaction was not checked. The control plane
(`apps/control-plane`) and cloud code (`cloud/`) are closed and paid. The open
core is licensed under Apache-2.0. See [NOTICE](../NOTICE).

## Windows

**Not verified.** The Bash installer is for Linux and macOS. In Windows Command
Prompt, from the repository root, the checkout launcher is:

```bat
pnpm install --frozen-lockfile
nomo.cmd --version
nomo.cmd tui --frontend ts
```

See [platform differences](HANDBOOK.md#16-platform-differences). Some recovery
features are unavailable or restricted on Windows.

## Other components

- **Native iOS companion:** `apps/apple` builds only on macOS. Run
  `pnpm apple:project` with XcodeGen installed to generate the Xcode project,
  and `pnpm apple:project:check` to check it. **Not run; requires macOS.**
- **Docker:** the repository has a [Dockerfile](../Dockerfile). It is not a
  published image, and its initial dependency step copies only some of the
  workspace package manifests. **Not built or verified.**
- **Standalone verifier:** `packages/verifier/verify-ledger.mjs` uses only Node.js
  built-ins and can be copied to another machine without installing NOMO.

## Update, roll back, or uninstall

Check for updates without changing the checkout:

```sh
nomo update --check
```

**The update and removal commands in the rest of this section were not run.**

```sh
nomo update
```

The updater follows the tracked branch, normally `main`, and refuses to
overwrite uncommitted changes to tracked files. When it updates the code, it
installs dependencies and rebuilds the Rust terminal if the Rust inputs
changed. There are no stable or canary channels.

For rollback, including deepening a shallow clone first, see
[the beta runbook](BETA.md#installing-and-updating-on-a-machine).

To remove the installation, delete the launcher and the source checkout:

```sh
rm "$HOME/.local/bin/nomo"
rm -rf "$HOME/.local/share/nomo-cli"
```

If you used `NOMO_HOME`, remove that directory only if it is the checkout you
want to delete. User data is separate and remains in `$HOME/.nomo`, including
the ledger, workspace data, approvals, and signing keys. Back up anything you
need before deleting that directory.

Continue with the [quickstart](QUICKSTART.md).
