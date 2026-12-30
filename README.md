<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset=".github/readme/nomo.svg#still">
  <img src=".github/readme/nomo.svg" alt="NOMO · MCP tool governance. Who approves the next write? Allow, hold or deny." width="100%">
</picture>

<p align="center">
  <strong>NOMO is a policy checkpoint for MCP tool calls: it classifies each call, allows, holds or denies it, and records the decision in a signed ledger before the call is dispatched.</strong><br>
  Set a policy, pause risky writes for review and verify the signed record offline.
</p>

<p align="center">
  <a href="#why-nomo">Why NOMO</a> ·
  <a href="#key-features">Features</a> ·
  <a href="#install">Install</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#security-model--honest-limits">Security</a> ·
  <a href="#status-and-roadmap">Status</a> ·
  <a href="#licence-boundaries-and-contributing">Licence</a> ·
  <a href="docs/HANDBOOK.cs.md">Česky</a>
</p>

## Why NOMO

An agent that can call tools can also delete rows, drop a table or overwrite a file. Most of the time the only record of what it did is the agent's own transcript, and the only thing standing between a bad call and your data is the agent's judgement.

NOMO sits between the agent and its MCP tools. The agent talks to NOMO over MCP stdio, and NOMO checks the tool, its arguments and the target facts before it forwards anything to a stdio or HTTP upstream. A risky call waits for a person. Every decision is written to an append-only ledger that someone else can check later without running NOMO.

The question NOMO is built to answer, months later and without trusting the vendor: what did this agent do, on whose authority, and can it be put back?

### One tool, two decisions

An agent asks to delete every draft order. The operator refuses. What happens when the agent asks again, this time for just two rows?

<picture>
  <source media="(max-width: 600px) and (prefers-reduced-motion: reduce)" srcset=".github/readme/hold-mobile.svg#still">
  <source media="(prefers-reduced-motion: reduce)" srcset=".github/readme/hold.svg#still">
  <source media="(max-width: 600px)" srcset=".github/readme/hold-mobile.svg">
  <img src=".github/readme/hold.svg" width="100%" alt="Simulated Postgres deletes. The operator denies the request for 41,883 draft rows and approves a separate request for IDs 17 and 23.">
</picture>

The [default policy](policy/default.yaml) pauses both calls. It allows an `R1` delete automatically only below 100 rows. The second request targets just two rows, but the fixture marks it `R3` (irreversible).

Run the [simulation](scripts/src/moment.mjs) in the [quick start](#quick-start) to see what the agent receives after each decision. Both responses are scripted. No database connection is required.

<!-- TODO(media): short GIF of the simulation output, or of a hold being approved in the Rust TUI. -->

## Key features

- **Classify before deciding.** The [reversibility registry](packages/registry) sorts a call into `R0` to `R3` from declared preconditions and target facts. Reversibility belongs to a call, not permanently to a tool.
- **Policy you control.** A YAML [policy](packages/policy) allows, holds or denies each call. The default posture is fail-closed: unknown tools, unclassified calls, invalid policy, ledger failure and internal errors deny. Ready-made packs: `strict`, `balanced` and `dev`.
- **Approvals bound to what was reviewed.** A held call is released only if its arguments and policy still match the approved digests, and only while the hold is unexpired, uncancelled and unrevoked. If the arguments changed after approval, the call is refused.
- **Signed, hash-chained ledger.** Before dispatch, the decision goes to an append-only [ledger](packages/ledger) with SHA-256 links and Ed25519 signatures.
- **Offline verification.** The zero-dependency [verifier](packages/verifier) checks an exported bundle with a trusted public key, without loading the NOMO runtime.
- **Guarded recovery where state was captured.** Postgres and S3 connectors and the managed runtime can reverse a write when enough before-state was captured. Replay refuses drift. Undo exists only where a connector captured the before-image.
- **Operator surfaces.** A Rust terminal UI (`nomo tui`), a TypeScript terminal fallback, a local web interface (`pnpm gui`), an operator CLI and an in-process [SDK](docs/SDK.md). A native Swift iOS companion in [`apps/apple`](apps/apple) is a bounded read-only surface.
- **Local MCP OAuth slice.** [`@nomo/proxy`](packages/proxy) exports a loopback OAuth authorization server (authorization code + PKCE S256, RFC 8414 metadata, RFC 7009 revocation) for a local MCP HTTP endpoint. It keeps state in process memory only, and the full MCP OAuth profile is not finished.

## Install

NOMO runs from a source checkout. The `@nomo/verifier` package and the bundled `@dawe583/nomo` CLI are not published to a registry yet.

Requirements: **Node.js 24+**, **pnpm 10** and Git. Rust and Cargo are optional and enable the default Rust terminal.

```sh
git clone --depth 1 https://github.com/Dawe583/nomo.git
cd nomo
pnpm install --frozen-lockfile
```

<details>
<summary><strong>Install the nomo command or link your checkout</strong></summary>

Clone the public repository into the default install tree and run the installer:

```sh
git clone --depth 1 https://github.com/Dawe583/nomo.git "$HOME/.local/share/nomo-cli"
bash "$HOME/.local/share/nomo-cli/scripts/install-nomo.sh"
```

The installer clones the repository into `$HOME/.local/share/nomo-cli` when no checkout exists there, installs from the lockfile, builds the Rust TUI when cargo is available, and writes a launcher at `$HOME/.local/bin/nomo`. It does not edit PATH. The repository is public, so cloning needs no credentials.

Set `NOMO_HOME` to choose another tree. `VOID_HOME` is honoured as the compatibility alias, and NOMO settings take precedence over the legacy aliases, including when the NOMO value is explicitly empty. Without a Rust toolchain, `nomo tui` prints the build instruction and `--frontend ts` remains usable. See the [beta runbook](docs/BETA.md) for setup and rollback.

To make the bare `nomo` command available from any directory, run `pnpm setup` once if pnpm's global bin directory is not on PATH, open a new terminal, then link the checkout:

```sh
pnpm link --global
nomo
```

This links the command to that checkout. Repeat the link if you move it or switch to another clone. Without a global link, `./nomo` works on macOS/Linux and `.\nomo.cmd` works on Windows.

</details>

## Quick start

From the checkout, run the scripted hold simulation:

```sh
node scripts/src/moment.mjs
```

| From the checkout | Run |
|---|---|
| Open the Rust terminal with Cargo installed | `pnpm tui:rs && pnpm tui` |
| Open the TypeScript fallback | `pnpm tui --frontend ts` |
| Start the local web interface | `pnpm gui` |
| Classify a recorded session | `node packages/cli/bin/nomo.mjs classify --transcript fixtures/session.jsonl --facts fixtures/facts.json` |

<!-- TODO(media): screenshot of the Rust TUI with a pending hold card. -->

### Review a local model edit in the Rust terminal

Start an OpenAI-compatible server on the same machine and check that
`http://127.0.0.1:8081/v1/models` lists the model you want first. From a Git
checkout, run `nomo tui --local-port 8081 --project .`. NOMO uses the first
local model and saves its provider in this workspace. Use a fresh
`--data-dir` to keep your current default separate. No container is needed.
In this mode model tools and shell access are disabled.

1. Read the access prompt. Press **y** to allow a filtered project copy.
2. Describe one change in chat, for example “Oprav návratový kód pro
   --help, má být 0 místo 2.” NOMO ranks source lines and sends a small
   excerpt to the loopback model. A tie requires a more specific request.
3. Review the path, line and full diff. Press **Shift+A** then **Shift+Y**
   to write that file, or **Esc** to stop. A changed original blocks the
   write. Previously approved files stay applied.
4. Check `git diff` and run the project's own tests.

Search covers up to 2,000 eligible files, 512 KiB per file and 16 MiB
total. It targets one statement in an unchanged file. For a literal rename
across files, explicitly request both quoted strings and scope, e.g.
“Replace "Old label" with "New label" everywhere”. Up to eight matching
files can be reviewed individually. Reopen the project after edits to
refresh your baseline. Use `/changes` to inspect the filtered copy.

Click Chat, Sessions, Runs, Tools or Settings, or use **Alt+1** through
**Alt+5** if your terminal sends Alt as Meta. Alternatively press **Esc**
from the idle composer, then **o**, **R**, **T** or **S**. In Settings
type to filter, move with arrows, press Enter to select and Esc to go back.

<details>
<summary><strong>Run the fixture proxy, verify a ledger or exercise recovery</strong></summary>

Run a real proxy process against the fixture MCP server:

```sh
node packages/proxy/bin/nomo-proxy.mjs --upstream node --args fixtures/e2e-server.mjs --policy fixtures/e2e-policy.yaml --ledger-dir /tmp/nomo-ledger --workspace demo
```

That command waits on stdin because it is an MCP stdio server. Put an MCP client in front of it. With the fixture policy, `echo` is allowed and `orders_delete` is held.

Run the final local product sweep. It creates a temp ledger, reaches a hold, reads the feed, verifies the chain, checks taint, writes an attestation, detects tamper, and exercises the HTTP upstream path when the current wave exposes it:

```sh
node scripts/src/e2e-final.mjs all
```

For connector replay behavior, including drift refusal:

```sh
node scripts/src/e2e-connectors.mjs
```

The whole-product arc drives every surface in one story: the SDK client holds a destructive call, a control-plane operator approves it over HTTP, the upstream executes it, and the ledger arc closes through the CLI:

```sh
node scripts/src/e2e-arc.mjs all
```

A local smoke benchmark of the proxy write path:

```sh
node scripts/src/bench.mjs --scale 200
```

</details>

<details>
<summary><strong>Verify a managed PostgreSQL 17.11 receipt end to end</strong></summary>

The current technical tree also has a managed Postgres recovery demonstration. It is a retained capability, not the primary NOMO product direction. The demo drives a real PostgreSQL 17.11 server: an agent write, a finance write made outside the proxy, then an inverse. The agent's row goes back; the finance write survives.

```sh
export NOMO_PG_URL="postgres://void@127.0.0.1:5432/void_demo"
node --experimental-strip-types scripts/receipt-demo/run.mjs
psql "$NOMO_PG_URL" -f docs/RECEIPT-VERIFY.sql
```

The SQL reports `PASS` only if the row each receipt names is the row the table holds, and `FAIL` if it is not. `scripts/receipt-demo/README.md` records the observed run, including an intentional failure after editing a row by hand.

</details>

## Architecture

The agent speaks MCP over stdio to NOMO. The proxy checks the tool, arguments and target facts before it forwards a call to a stdio or HTTP upstream.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme-architecture-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme-architecture-light.svg">
  <img src="docs/assets/readme-architecture-light.svg" alt="NOMO architecture: operator and agent surfaces above a governance spine of Workbench, MCP Proxy, Reversibility Registry and Policy Engine, above evidence, recovery and targets of the signed ledger, recovery runtime, connectors and independent verifier" width="100%">
</picture>

1. **Classify.** The [registry](packages/registry) uses the declared preconditions to determine what can be undone.
2. **Decide.** The [policy engine](packages/policy) allows, holds or denies the call. A held request must still match the approved arguments, policy and scope when released. Expired, cancelled or revoked requests fail.
3. **Record.** Before dispatch, the [proxy](packages/proxy) writes the decision to an append-only [ledger](packages/ledger) with SHA-256 links and Ed25519 signatures. The [offline verifier](packages/verifier) checks the chain without loading the runtime.

| Component | Path | Role |
|---|---|---|
| MCP proxy | [`packages/proxy`](packages/proxy) | Terminates the agent's MCP stdio session, intercepts tool calls, forwards allowed calls to stdio or HTTP upstreams, and pumps approvals. Also exports the loopback MCP HTTP server and local OAuth authorization server. |
| Reversibility registry | [`packages/registry`](packages/registry) | Registry data, declared preconditions and pure evaluation of `R0` to `R3`. |
| Policy engine | [`packages/policy`](packages/policy) | YAML policy loading, decisions, holds, approval broker and approval channels. |
| Agent policy | [`packages/agent-policy`](packages/agent-policy) | Per-agent rules layered over class policy for an identity the Workbench grant has verified. |
| Signed ledger | [`packages/ledger`](packages/ledger) | Canonical JSON, entry hashes, JSONL store, signing, feed, taint, verification and attestations. |
| Offline verifier | [`packages/verifier`](packages/verifier) | Independent ledger verification with zero dependencies. |
| Connectors and runtime | [`packages/connectors`](packages/connectors), [`packages/runtime`](packages/runtime) | Postgres and S3 connectors, snapshots and manifests; managed execution, encrypted before-images and reconciliation. |
| Workbench | [`packages/workbench`](packages/workbench) | Provider discovery, bounded agent sessions, the Harness and the shared GUI/CLI model loop. |
| Rust TUI | [`packages/tui-rs`](packages/tui-rs) | Rust ratatui client over a versioned NDJSON protocol on stdio. |
| CLI and SDK | [`packages/cli`](packages/cli), [`packages/sdk`](packages/sdk) | Operator commands and the TypeScript terminal fallback; in-process client for app builders. |
| Local web interface | [`apps/control-plane`](apps/control-plane) | Local API and web UI. Closed and paid; carries its own `LICENSE`. |
| Swift iOS companion | [`apps/apple`](apps/apple) | Native read-only companion, generated from `apps/apple/project.yml`. |
| Hosted cloud | [`cloud`](cloud) | Closed and paid. Account broker, encrypted document store, entitlement gate and merchant of record, plus OAuth connections to GitHub, Vercel and Supabase. |

### Verify a ledger offline

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset=".github/readme/ledger.svg#still">
  <img src=".github/readme/ledger.svg" width="100%" alt="With a trusted public key, the offline verifier checks body digests, hash links and Ed25519 signatures.">
</picture>

Give a reviewer the exported JSONL bundle and a trusted public key obtained independently. From this checkout, set `PUBLIC_KEY_SPKI` to the base64-encoded public key and run the [standalone verifier](packages/verifier/README.md).

```sh
node packages/verifier/verify-ledger.mjs ledger-bundle.jsonl --public-key "$PUBLIC_KEY_SPKI"
```

**Without a key**, the verifier checks sequence continuity, hash links and body digests only. An intact chain alone cannot identify the signer.

### What can you undo?

| Class | Meaning | Usual posture |
|:--:|---|---|
| `R0` ✅ | Fully reversible with a direct inverse. | Allow with ledger. |
| `R1` 🟡 | Reversible with a trace or before-image. | Allow for a small blast radius, hold for a large one. |
| `R2` 🟠 | Mitigable only. | Hold or deny. |
| `R3` ⛔ | Irreversible. | Hold or deny. |

Reversibility belongs to a call under declared preconditions, not permanently to a tool. Unknown blast radius is not zero.

### Operating postures

| Posture | Behavior |
|---|---|
| `fail-closed` | The default. Unknown tools, unclassified calls, invalid policy, ledger failure and internal errors deny. Availability is traded for safety. |
| `observe` | Forward calls and record decisions where possible. Non-allow verdicts are printed to stderr. Use this only for trials and shadow runs. |

For Postgres and S3, the [managed runtime](docs/MANAGED-RECOVERY.md) stores captured before-images in an encrypted vault. Replay refuses drift and requires enough captured state to reverse the operation. Restoring a whole database to an earlier time can also erase unrelated writes.

## Operator workspace

### Rust TUI

<img src="docs/assets/readme-tui-preview.svg" alt="Illustrative schematic of the NOMO Rust TUI: header, activity strip, transcript with an R3 tool call and a pending hold card, slash command overlay, and composer" width="100%">

*This schematic combines several Rust TUI states. It is not a screenshot of a live session.*

`nomo tui` opens the Rust client, the default frontend. It runs as a native binary in `packages/tui-rs`, connected to the local Workbench over a versioned NDJSON protocol on stdio. The TypeScript frontend remains an explicit fallback for one release cycle: `nomo tui --frontend ts`.

- **Themes:** Use `/theme` to choose from `default`, `paper`, `dark`, `high-contrast`, `solarized-light`, `solarized-dark`, `omp` and `prime`.
- **Slash autocomplete:** `/theme`, `/approvals`, `/compact`, `/todos`, plus sessions, models, tools, ledger, documents, runs, health, policy, memory and projects panels.
- **Approval flow:** `a` approves and `d` denies the pending hold. The exact operation digest, policy digest, scope, expiry and revocation are rechecked before dispatch.
- **Transcript history:** Scroll with the mouse wheel. With the transcript in focus, use `Page Up` and `Page Down` to move by a page, `Home` for the oldest message, and `End` for the latest.
- **Operator mechanics:** search, prompt queue, clipboard copy with an OSC52 fallback, and a durable recovery journal that offers interrupted work on the next launch.
- **Honest failure:** non-TTY, `TERM=dumb` and `CI` are refused with exit 2 before the alternate screen, raw mode, mouse capture or color.

Read the [TUI workspace guide](docs/TUI-WORKSPACE.md) and the [TUI wire protocol](docs/TUI-WIRE-PROTOCOL.md).

### Local Control Plane GUI

```sh
pnpm gui
```

`pnpm gui` builds the shared client and starts the local API. For frontend development, run the API and the Vite dev server in separate terminals.

```sh
node apps/control-plane/api/server.ts
pnpm dev:web
```

`pnpm build:web` produces the production assets used by Vercel.

- **No default provider and no default model.** An unconfigured workspace reports **Setup required** and dispatches nothing. Existing conversations keep their original provider and model. NOMO never silently falls back to a different provider.
- **Local data without a separate tool server.** Managed documents and captured Undo work without one. Connect a provider in Settings to start model generation.
- **Isolated Project Workspace.** The capability is advertised only to loopback requests. Access, apply and saved-copy delete require the server's `normal` mode and return `403` outside it; diff inspection and revoke remain available in every mode. Apply writes one signed per-root metadata record and makes no commit or push.
- **Exact consent for agent runs.** Preview returns an `id` and `consentDigest`; start accepts exactly that pair and refuses missing, expired or changed consent.
- **No desktop application.** `apps/desktop` was removed in December 2026. The local web interface and the CLI are the supported surfaces. See the [GUI rules](docs/GUI-RULES.md) and [GUI commands](docs/GUI-COMMANDS.md).

<!-- TODO(media): screenshot of the local web interface approval queue. -->

<details>
<summary><strong>Build the native iOS companion on macOS</strong></summary>

`apps/apple` is the native Swift companion project for iOS. `apps/apple/project.yml` is the source of truth and `apps/apple/NOMO.xcodeproj` is a build artifact. These commands are macOS-only and require XcodeGen (`brew install xcodegen`). Run them from the repository root after changing the yml or adding or removing a source file:

```sh
pnpm apple:project
pnpm apple:project:check
```

Commit the regenerated project with the change. `pnpm apple:project:check` proves the committed project still matches the yml without writing to the working tree. Never hand-edit `project.pbxproj`.

</details>

## Security model & honest limits

> [!CAUTION]
> The ledger is tamper **evident**, not tamper proof.
>
> A database superuser bypasses every grant and every trigger, which is exactly why entries are signed. An entry signed by a compromised host key verifies, so past entries are only as trustworthy as the key that signed them, and that is why a published checkpoint matters.
>
> The signature buys one thing and stops there: it establishes that the bytes came from a process holding that key. It does not prove a human identity, and it does not create an independent trust boundary when the recorder, the signer and the verifier run as one OS principal ([`docs/OPERATIONS.md`](docs/OPERATIONS.md)).
>
> The receipt in your database is a durable claim written next to the rows it describes. [`docs/RECEIPT-VERIFY.sql`](docs/RECEIPT-VERIFY.sql) reads your tables rather than trusting the claim.

- **NOMO is cooperative, not a sandbox.** It governs the tools an operator points at it. It does not intercept arbitrary shell commands, other programs, or an agent that was never pointed at it.
- **It does not make a call safe by trusting the model.** A call classified `R0` and allowed by policy is still a call the model chose to make.
- **Local operator identity is server-derived.** The local deployment has no user-to-user authentication. The control plane records the `local-operator` label derived from its loopback request and never treats a caller-supplied name as a verified principal.
- **A stop is not a rollback.** A stop blocks later calls after acknowledgement. It does not cancel a request already dispatched and does not reverse side effects. A timeout remains unresolved until reconciled.
- **A local revoke is not a fleet revoke.** It covers only the Workbench process that applies it plus the signed workspace evidence that process can write. Fleet-wide revoke requires a durable registry record, an inventory of active enforcement nodes, acknowledgements from every required node, and reconciliation.
- **Token, prompt and secret values stay out of logs, events, ledger payloads, screenshots and durable workspace state.** An upstream receives a separate least-privilege credential, never the NOMO proxy token.
- **Reversibility classes are draft classifications**, reviewed against public vendor documentation and not certified by any vendor. See [`NOTICE`](NOTICE).

Report a vulnerability privately as described in [`SECURITY.md`](SECURITY.md).

Read the [threat model](docs/THREAT-MODEL.md) for the full analysis.

## Status and roadmap

> [!IMPORTANT]
> **Local beta.** The proxy, approval queue, signed ledger, guarded replay, Rust terminal and loopback web UI are available from source. Fleet-wide identity and revocation are still planned. Local fixture checks do not certify a production deployment.

The goal is an **Agent Identity & Fleet Control Plane**. Each call will bind to a trusted principal, workspace, registered agent and run. The coding-agent Harness is a v1 release requirement.

**Planned, not shipped:** the registered fleet identity runtime and durable revocation acknowledgement, state migration, an inbound HTTP MCP endpoint, short-lived per-run proxy grants, standard MCP OAuth (Protected Resource Metadata, Authorization Server discovery, PKCE, the `resource` parameter, audience and scope validation, expiry and revocation), and distribution. `@nomo/verifier` and the bundled `@dawe583/nomo` CLI remain unpublished.

See the [MVP specification](docs/superpowers/specs/2026-10-08-nomo-agent-identity-fleet-mvp-spec.md) and [implementation plan](docs/superpowers/plans/2026-10-08-nomo-agent-identity-fleet-mvp-and-roadmap.md).

## Reference

[Operator handbook](docs/HANDBOOK.md) · [Česká příručka](docs/HANDBOOK.cs.md) · [CLI](packages/cli/README.md) · [SDK](docs/SDK.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Licence](#licence-boundaries-and-contributing)

<details>
<summary><strong>Operator CLI commands and policy packs</strong></summary>

The development binary is `node packages/cli/bin/nomo.mjs`. A packaged release exposes the same handlers as `nomo`.

| Need | Command surface | Current note |
|---|---|---|
| Live feed | `feed --ledger <ledger-file> [--json] [--follow]` | Verifies the chain before printing. |
| Approval status | `approvals [--dir <state-dir>]` | Reads pending holds from the approvals state directory. |
| Decide a hold | `approve <holdId> --by <actor> [--reason <text>] [--dir <state-dir>] [--deny] [--json]` | Queues a durable decision file the running proxy consumes. |
| Replay | `replay --ledger <ledger-file> --snapshot-dir <dir> --seq <n> [--dry-run]`, `replay --list-connectors` | The binary loads the static connector set (postgres, s3). Executors come from host environment variables, so a dry-run plan works everywhere and apply fails with a typed error when an executor is absent. |
| Taint | `taint --ledger <dir-or-file> --seq <n> [--depth <n>] [--json]` | Builds graph edges from the verified ledger. |
| Verify | `verify --ledger <dir-or-file> [--attestation <path>]` | Recomputes body hashes, links and signatures. |
| Policy packs | `packages/policy/packs/strict.yaml`, `packages/policy/packs/balanced.yaml`, `packages/policy/packs/dev.yaml` | Ready-made policies loaded through `loadPack` in the policy package. `strict` allows only R0, `balanced` holds R2 and denies R3, `dev` holds every R3. |

</details>

<details>
<summary><strong>Documentation by topic</strong></summary>

| Area | Documents |
|---|---|
| Start here | [Handbook](docs/HANDBOOK.md), [Czech handbook](docs/HANDBOOK.cs.md), [Product context](docs/CONTEXT.md) |
| Terminal | [TUI workspace guide](docs/TUI-WORKSPACE.md), [TUI wire protocol](docs/TUI-WIRE-PROTOCOL.md) |
| Decisions and rules | [Decision log](docs/DECISIONS.md), [Standards](docs/STANDARDS.md), [Threat model](docs/THREAT-MODEL.md) |
| Operations | [Operator runbook](docs/OPERATIONS.md), [Beta runbook](docs/BETA.md), [Upgrade verification](docs/UPGRADE-VERIFICATION.md) |
| Recovery | [Recovery contract](docs/RECOVERY-CONTRACT.md), [Recovery coverage](docs/RECOVERY-COVERAGE.md), [Managed recovery](docs/MANAGED-RECOVERY.md) |
| Policy and connectors | [Policy reference](docs/POLICY-REFERENCE.md), [Connector guide](docs/CONNECTOR-GUIDE.md), [Policy pack README](packages/policy/README.md) |
| Evidence | [Independent verifier](packages/verifier/README.md), [Receipt verification SQL](docs/RECEIPT-VERIFY.sql) |
| SDK and testing | [SDK surface](docs/SDK.md), [Testing rules](docs/TESTING.md), [Agent binaries](docs/AGENT-BINARIES.md) |
| Distribution | [GitHub Packages](docs/GITHUB-PACKAGES.md), [Contributing](CONTRIBUTING.md) |
| Package references | [CLI](packages/cli/README.md), [Connectors](packages/connectors/README.md), [Ledger](packages/ledger/README.md), [Policy](packages/policy/README.md), [Proxy](packages/proxy/README.md), [Registry](packages/registry/README.md), [Runtime](packages/runtime/README.md), [SDK](packages/sdk/README.md), [Verifier](packages/verifier/README.md), [Workbench](packages/workbench/README.md) |

</details>

## Licence, boundaries and contributing

The **Apache 2.0** licence covers the registry, ledger, proxy, policy engine, CLI, connectors and standalone verifier. Full text is in [`LICENSE`](LICENSE); the registry's own caveat travels in [`NOTICE`](NOTICE) and with the data wherever the data goes.

`apps/control-plane` and `cloud` are the closed, paid parts and are **not** covered by the root licence; each carries its own `LICENSE`. `cloud` is the hosted server: the account broker, the encrypted store behind customer documents, the entitlement gate and the merchant of record. It reads the open spine rather than replacing it, so the part that decides whether an agent's write is allowed stays readable. The line is in [`docs/DECISIONS.md`](docs/DECISIONS.md) section 5, along with the rule it exists to hold: **a feature never moves from open to paid.**

The source-only `@nomo/verifier` package has zero dependencies and runs independently of the NOMO runtime.

**Contributing.** Every contribution must carry a `Signed-off-by:` line, the Developer Certificate of Origin 1.1:

```sh
git commit -s -m "..."
```

This is a sign-off, not a Contributor Licence Agreement, and there is deliberately no CLA. Registry data pull requests are the easiest valuable contribution: one entry per tool call, a declared precondition for every case, and a source a reviewer can check. Connector pull requests need prior agreement. A feature that makes a hold reversible by removing it, adds a second ledger, invents a metric or adds a dependency will be declined. [`CONTRIBUTING.md`](CONTRIBUTING.md) says which contributions are easy and which need prior agreement.

**No support obligation.** One person maintains NOMO. The open packages come with no guaranteed response time or fixes.

**Version.** The root [`package.json`](package.json) is the source of truth. `nomo --version` is what a reader should trust for the number.

<p align="center"><a href="#one-tool-two-decisions">↑ Back to the demo</a></p>
