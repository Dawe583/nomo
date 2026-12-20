<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme-hero-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme-hero-light.svg">
  <img src="docs/assets/readme-hero-light.svg" alt="NOMO hero: the NOMO grid mark and wordmark above a flow from Intercept through Classify R0 to R3, Policy, Signed Ledger and Guarded Replay" width="100%">
</picture>

**NOMO sits in the write path of MCP-capable agents: it classifies each call, holds or denies what policy does not allow, and signs the decision into a hash-chained ledger before dispatch.**

<p>
  <a href="LICENSE"><img alt="License: Apache-2.0, open spine" src="https://img.shields.io/badge/license-Apache--2.0%20%28Open%20Spine%29-0b7285?style=for-the-badge&amp;logo=apache&amp;logoColor=white"></a>
  <img alt="Node.js 24 or newer" src="https://img.shields.io/badge/Node.js-%E2%89%A524-339933?style=for-the-badge&amp;logo=nodedotjs&amp;logoColor=white">
  <img alt="Rust TUI built with ratatui" src="https://img.shields.io/badge/Rust%20TUI-ratatui-000000?style=for-the-badge&amp;logo=rust&amp;logoColor=white">
  <img alt="TypeScript 5.9" src="https://img.shields.io/badge/TypeScript-5.9-3178C6?style=for-the-badge&amp;logo=typescript&amp;logoColor=white">
  <img alt="Protocol: MCP stdio agent side and HTTP upstream" src="https://img.shields.io/badge/Protocol-MCP%20stdio%20%2B%20HTTP%20upstream-6e56cf?style=for-the-badge">
  <img alt="Posture: fail-closed by default" src="https://img.shields.io/badge/Posture-Fail--Closed%20Default-ff705e?style=for-the-badge">
  <img alt="Evidence: Ed25519 signed ledger" src="https://img.shields.io/badge/Evidence-Ed25519%20Signed%20Ledger-00a9bd?style=for-the-badge">
  <img alt="Package manager: pnpm 10" src="https://img.shields.io/badge/pnpm-10-F69220?style=for-the-badge&amp;logo=pnpm&amp;logoColor=white">
</p>

[**Quick Start**](#quick-start-5-minute-local-path) · [**Architecture**](#architecture--write-path-governance) · [**Rust TUI**](#rust-tui) · [**Control Plane**](#local-control-plane-gui) · [**Operator CLI**](#operator-cli-reference) · [**Packages**](#complete-repository--package-map) · [**Docs**](#documentation-hub) · [**License**](#licensing-boundaries--contributing)

</div>

---

> [!IMPORTANT]
> **Status: the local capability is real; the fleet runtime is not shipped.**
>
> NOMO's product direction is an **Agent Identity & Fleet Control Plane** for agents that use MCP tools, with a required coding-agent **Harness** as a product-v1 release gate. The target runtime binds every call to a trusted principal, workspace, registered agent and run. All calls get identity and scope checks, reads and low-risk calls use a bounded fast path, high-risk writes take the full policy and durable-evidence path, and operators can approve, deny, revoke and inspect unresolved work.
>
> **Working locally today:** the fail-closed MCP proxy (stdio agent side, HTTP upstream), R0 to R3 classification, policy packs, holds and approvals, the Ed25519 hash-chained ledger, attestations, taint tracing, Postgres and S3 guarded replay, the Rust TUI, the loopback control plane with an isolated project workspace, and the generated iOS companion project. These are source and fixture checks, not a production or live-provider certification.
>
> **Planned, not shipped:** the registered fleet identity runtime and durable revocation acknowledgement, state migration, an inbound HTTP MCP endpoint, short-lived per-run proxy grants, standard MCP OAuth (Protected Resource Metadata, Authorization Server discovery, PKCE, the `resource` parameter, audience and scope validation, expiry and revocation), and distribution. `@nomo/verifier` and the bundled `@dawe583/nomo` CLI remain unpublished.
>
> The market is active in identity, credential brokerage, MCP gateways and runtime control. NOMO makes no production, first/only or empty-market claim, and no autonomous test or demo touches a production account. Boundaries and acceptance gates live in the [MVP spec](docs/superpowers/specs/2026-10-08-nomo-agent-identity-fleet-mvp-spec.md) and the [implementation plan](docs/superpowers/plans/2026-10-08-nomo-agent-identity-fleet-mvp-and-roadmap.md).

## Core Capabilities

| | Capability | What is actually there |
|:--:|---|---|
| 🛡️ | **Fail-Closed Write Governance** | Every call is classified `R0` to `R3` from registry cases and target facts. Policy packs decide `Allow`, `Hold` or `Deny`. Unknown tools, unclassified calls, invalid policy, ledger failure and internal errors deny. A held call is rechecked before dispatch: if the arguments change, the policy digest changes, scope is revoked, the hold expires or the caller cancels, the call is refused. |
| 🔏 | **Cryptographic Hash-Chained Ledger** | Canonical JSON, SHA-256 entry hashes, Ed25519 signatures, an append-only JSONL store, attestations and a feed that verifies the chain before printing. `@nomo/verifier` recomputes hashes, links and signatures with zero dependencies. |
| 🖥️ | **Rust-Native Terminal Client** | `packages/tui-rs` is the default `nomo tui` frontend over a versioned NDJSON stdio protocol. It supports six color themes, width-tiered hint chips, slash autocomplete and panels for approvals, ledger, documents, tools, runs and health. |
| 🧭 | **Local Control Plane & Isolated Project Workspace** | `pnpm gui` serves the React/TypeScript client in `apps/control-plane/ui` from a loopback API. The Project Workspace capability is loopback-scoped and project copies are isolated; `normal`, `plan` and `read-only` are server-authoritative; AgentRunner start requires an exact consent digest; no provider or model is defaulted, and nothing silently falls back. |
| ↩️ | **Guarded Replay & Managed Recovery** | Postgres and S3 connectors capture before-images; the managed runtime stores them in an encrypted vault, refuses drift, and applies a true inverse only when the connector captured enough state. A point-in-time restore is not an inverse. |

## Architecture & Write-Path Governance

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme-architecture-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme-architecture-light.svg">
  <img src="docs/assets/readme-architecture-light.svg" alt="NOMO architecture: operator and agent surfaces above a governance spine of Workbench, MCP Proxy, Reversibility Registry and Policy Engine, above evidence, recovery and targets of the signed ledger, recovery runtime, connectors and independent verifier" width="100%">
</picture>

Every surface above the spine is a client. Every guarantee below it is evidence. The proxy is an enforcement boundary, not an agent: it terminates a tool call, validates and classifies it, evaluates policy, then forwards, holds or refuses it. It does not invent business intent.

### The six-step write path

| Step | Stage | What happens |
|:--:|---|---|
| 1 | **Intercept** | The MCP proxy terminates the tool call before it reaches the upstream. |
| 2 | **Classify** | Registry cases and declared target facts assign `R0`, `R1`, `R2` or `R3`. |
| 3 | **Apply policy** | The active pack evaluates the call, workspace and declared preconditions. |
| 4 | **Decide** | `Allow`, `Hold` or `Deny`. Fail-closed is the default posture. |
| 5 | **Record** | The decision is appended to the signed hash-chained ledger before dispatch. |
| 6 | **Replay** | Connector snapshots and manifests drive a true inverse where one exists. |

### Reversibility classes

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

## Interactive Surfaces

### Rust TUI

<img src="docs/assets/readme-tui-preview.svg" alt="Illustrative schematic of the NOMO Rust TUI: header, activity strip, transcript with an R3 tool call and a pending hold card, slash command overlay, and composer" width="100%">

*This schematic combines several Rust TUI states. It is not a screenshot of a live session.*

`nomo tui` opens the Rust client, the default frontend since the 2026-12-03 operator decision. It runs as a native binary in `packages/tui-rs`, connected to the local Workbench over a versioned NDJSON protocol on stdio. The TypeScript frontend remains an explicit fallback for one release cycle: `nomo tui --frontend ts`.

- **Six themes:** `default`, `paper`, `dark`, `high-contrast`, `solarized-light`, `solarized-dark`. `classic` and `nerd` stay TypeScript-only presets that the Rust client refuses.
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

`pnpm gui` builds the shared client and starts the local API. For frontend development, run the API and the Vite dev server in separate terminals:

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

### Native iOS Companion

`apps/apple` is the native companion project. `apps/apple/project.yml` is the source of truth and `apps/apple/NOMO.xcodeproj` is a build artifact. These commands are macOS-only and require XcodeGen (`brew install xcodegen`). Run them from the repository root after changing the yml or adding or removing a source file:

```sh
pnpm apple:project
pnpm apple:project:check
```

Commit the regenerated project with the change. `pnpm apple:project:check` proves the committed project still matches the yml without writing to the working tree. Never hand-edit `project.pbxproj`.

## Quick Start (5-Minute Local Path)

### 1. Install the `nomo` executable

Clone the public repository into the default install tree and run the installer:

```sh
git clone --depth 1 https://github.com/Dawe583/nomo.git "$HOME/.local/share/nomo-cli"
bash "$HOME/.local/share/nomo-cli/scripts/install-nomo.sh"
```

Prerequisites are Node.js 24 or newer, git and pnpm; Rust and cargo are optional and enable the default TUI frontend. The installer clones the repository into `$HOME/.local/share/nomo-cli` when no checkout exists there, installs from the lockfile, builds the Rust TUI when cargo is available, and writes a launcher at `$HOME/.local/bin/nomo`. It does not edit PATH. The repository is public, so cloning needs no credentials.

Set `NOMO_HOME` to choose another tree. `VOID_HOME` is honoured as the compatibility alias, and NOMO settings take precedence over the legacy aliases, including when the NOMO value is explicitly empty. Without a Rust toolchain, `nomo tui` prints the build instruction and `--frontend ts` remains usable. See the [beta runbook](docs/BETA.md) for setup and rollback.

### 2. Run from a checkout

```sh
pnpm install --frozen-lockfile
pnpm tui      # or: pnpm nomo
pnpm gui
```

To make the bare `nomo` command available from any directory, run `pnpm setup` once if pnpm's global bin directory is not on PATH, open a new terminal, then link the checkout:

```sh
pnpm link --global
nomo
```

This links the command to that checkout. Repeat the link if you move it or switch to another clone. Without a global link, `./nomo` works on macOS/Linux and `.\nomo.cmd` works on Windows.

### 3. Verified local demos

Start with the simulated hold moment:

```sh
node scripts/src/moment.mjs
```

You should see one denied Postgres delete, one approved Postgres delete, and the lines an agent would read after a hold resolves.

Run a real proxy process against the fixture MCP server:

```sh
node packages/proxy/bin/nomo-proxy.mjs --upstream node --args fixtures/e2e-server.mjs --policy fixtures/e2e-policy.yaml --ledger-dir /tmp/nomo-ledger --workspace demo
```

That command waits on stdin because it is an MCP stdio server. Put an MCP client in front of it. With the fixture policy, `echo` is allowed and `orders_delete` is held.

Classify a fixture transcript without running the proxy:

```sh
node packages/cli/bin/nomo.mjs classify --transcript fixtures/session.jsonl --facts fixtures/facts.json
```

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

### 4. Managed PostgreSQL receipt demo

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

## Operator CLI Reference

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

## Complete Repository & Package Map

### Packages

| Package or crate | Path | Owns |
|---|---|---|
| `@nomo/registry` | `packages/registry` | Registry data, declared preconditions, pure evaluation and facts. Imports nothing. |
| `@nomo/ledger` | `packages/ledger` | Canonical JSON, entry hashes, JSONL store, signing, feed, taint, verification and attestations. |
| `@nomo/policy` | `packages/policy` | YAML policy loading, decisions, holds, approval broker and approval channels. |
| `@nomo/agent-policy` | `packages/agent-policy` | Per-agent rules layered over class policy for an identity the Workbench grant has verified. |
| `@nomo/proxy` | `packages/proxy` | MCP session plumbing, stdio and HTTP upstream transports, forwarding, interception and approval pumping. |
| `@nomo/connectors` | `packages/connectors` | Connector registry, Postgres and S3 logic, probes, snapshots and manifests. |
| `@nomo/runtime` | `packages/runtime` | Managed execution, signed lifecycle, encrypted before-images, retention and reconciliation. |
| `@nomo/workbench` | `packages/workbench` | Provider discovery, bounded agent sessions, the Harness and the shared GUI/CLI model loop. |
| `@nomo/cli` | `packages/cli` | Operator command handlers, terminal render models and the TypeScript fallback frontend. |
| `@nomo/sdk` | `packages/sdk` | In-process client wrapper for app builders: hold handles and typed errors. |
| `@nomo/verifier` | `packages/verifier` | Independent offline ledger verification with zero dependencies. |
| `nomo-tui` | `packages/tui-rs` | Rust ratatui client over the versioned NDJSON protocol. |

### Applications and services

| Surface | Path | Boundary |
|---|---|---|
| Control plane API and UI | `apps/control-plane` | Closed and paid. Carries its own `LICENSE`. |
| Native iOS companion | `apps/apple` | Generated from `apps/apple/project.yml`. |
| Hosted cloud | `cloud` | Closed and paid. The account broker, encrypted document store, entitlement gate and merchant of record. |

### Beta scope

See [`docs/BETA.md`](docs/BETA.md) for supported features, verification evidence, remote authentication, runtime configuration and remaining roadmap work. The web app and backend run on Vercel, with Workflow and a Neon database. Model generation requires an active Vercel AI Gateway account or a provider key. Native agent adapters and automatic snapshot capture for arbitrary MCP tools are not included in this beta.

## Documentation Hub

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

## Security Model & Honest Limits

> [!CAUTION]
> The ledger is tamper **evident**, not tamper proof.
>
> A database superuser bypasses every grant and every trigger, which is exactly why entries are signed. An entry signed by a compromised host key verifies, so past entries are only as trustworthy as the key that signed them, and that is why a published checkpoint matters.
>
> The signature buys one thing and stops there: it establishes that the bytes came from a process holding that key. It does not prove a human identity, and it does not create an independent trust boundary when the recorder, the signer and the verifier run as one OS principal ([`docs/OPERATIONS.md`](docs/OPERATIONS.md)).
>
> The receipt in your database is a durable claim written next to the rows it describes. [`docs/RECEIPT-VERIFY.sql`](docs/RECEIPT-VERIFY.sql) reads your tables rather than trusting the claim.

- **Local operator identity is server-derived.** The local deployment has no user-to-user authentication. The control plane records the `local-operator` label derived from its loopback request and never treats a caller-supplied name as a verified principal.
- **A stop is not a rollback.** A stop blocks later calls after acknowledgement. It does not cancel a request already dispatched and does not reverse side effects. A timeout remains unresolved until reconciled.
- **A local revoke is not a fleet revoke.** It covers only the Workbench process that applies it plus the signed workspace evidence that process can write. Fleet-wide revoke requires a durable registry record, an inventory of active enforcement nodes, acknowledgements from every required node, and reconciliation.
- **Token, prompt and secret values stay out of logs, events, ledger payloads, screenshots and durable workspace state.** An upstream receives a separate least-privilege credential, never the NOMO proxy token.

## Licence, boundaries and contributing

The interception spine is **Apache 2.0**, and that is the part you should be able to read before putting it in a write path: the registry, the ledger, the proxy, the policy engine, the CLI, the connectors, and the standalone verifier. Full text is in [`LICENSE`](LICENSE); the registry's own caveat travels in [`NOTICE`](NOTICE) and with the data wherever the data goes.

`apps/control-plane` and `cloud` are the closed, paid parts and are **not** covered by the root licence; each carries its own `LICENSE`. `cloud` is the hosted server: the account broker, the encrypted store behind customer documents, the entitlement gate and the merchant of record. It reads the open spine rather than replacing it, so the part that decides whether an agent's write is allowed stays readable. The line is in [`docs/DECISIONS.md`](docs/DECISIONS.md) section 5, along with the rule it exists to hold: **a feature never moves from open to paid.**

The source-only `@nomo/verifier` package is not published to npm yet. It has no dependencies and remains independent of the NOMO runtime by design. An auditor who has to trust the vendor's dependency tree is not getting an independent check.

**Contributing.** Every contribution must carry a `Signed-off-by:` line, the Developer Certificate of Origin 1.1:

```sh
git commit -s -m "..."
```

This is a sign-off, not a Contributor Licence Agreement, and there is deliberately no CLA. Registry data pull requests are the easiest valuable contribution: one entry per tool call, a declared precondition for every case, and a source a reviewer can check. Connector pull requests need prior agreement. A feature that makes a hold reversible by removing it, adds a second ledger, invents a metric or adds a dependency will be declined. [`CONTRIBUTING.md`](CONTRIBUTING.md) says which contributions are easy and which need prior agreement.

**No support obligation.** There is none on the open packages. NOMO is maintained by one person. Issues are read, a response time is not promised, and a bug is not guaranteed to be fixed. Contributing is the reliable way to get a change made.

**Version.** The root [`package.json`](package.json) is the source of truth. `nomo --version` is what a reader should trust for the number.
