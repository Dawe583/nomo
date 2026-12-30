# NOMO documentation

NOMO checks MCP tool calls before they reach your systems. Set a policy, pause
risky writes for review and verify the signed record offline.

Start with the [quickstart](QUICKSTART.md), or [install NOMO](INSTALL.md).
The [operator handbook](HANDBOOK.md) and its
[Czech edition](HANDBOOK.cs.md) remain the full operator reference.

Baseline: `main` at `7354a2ef` (version 1.0.1), checked on 2026-12-30.
NOMO is a local beta.

## What exists today

| Component                              | Location                                                            | Status                                                                                                                                                    |
| -------------------------------------- | ------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| MCP proxy, registry, policy, approvals | `packages/proxy`, `packages/registry`, `packages/policy`            | Implemented. The agent connects over stdio; one proxy forwards to one stdio or HTTP upstream MCP server.                                                  |
| Signed ledger and offline verifier     | `packages/ledger`, `packages/verifier`                              | Implemented. The ledger is tamper-evident, not tamper-proof.                                                                                              |
| Recovery and replay                    | `packages/connectors`, `packages/runtime`                           | Implemented for registered adapters with captured state. The generic proxy does not capture inverses by itself.                                           |
| CLI, Workbench, SDK                    | `packages/cli`, `packages/workbench`, `packages/sdk`                | Implemented in TypeScript. Node runs the checkout directly. The coding-agent Harness is largely built; learned adapters remain inactive.                  |
| Terminal                               | `packages/tui-rs`, `packages/cli/src/tui`                           | Rust is the default frontend. TypeScript is a deprecated fallback. `packages/harness-rs` is a separate small retrieval kernel.                            |
| Local web UI                           | `apps/control-plane`                                                | Implemented. Closed and paid. `gui-web/` is a fixture-only prototype, not the product.                                                                    |
| Hosted cloud                           | `cloud/`                                                            | Hosted control plane. Closed and paid.                                                                                                                    |
| iOS companion                          | `apps/apple`                                                        | Swift project built on macOS. No downloadable app is published in the GitHub releases.                                                                    |
| Python transport client                | `python/nomo-transport`                                             | Standard-library client for an HTTP MCP endpoint.                                                                                                         |
| Agent identity                         | `packages/workbench/src/agent-identity.ts`, `packages/agent-policy` | Partial. Local Workbench grants exist. Per-agent `checkPolicy` is not wired into the proxy. Registered fleet identity and durable revocation are planned. |
| MCP OAuth                              | [Local OAuth server](MCP-OAUTH-LOCAL-SERVER.md)                     | Partial, local and in memory. Not wired into the Workbench entrypoint. A shared inbound HTTP MCP gateway is not available.                                |
| Distribution                           | [Release notes](RELEASE-NOTES-1.0.1.md)                             | Source install only. `v1.0.1` has no assets; `@dawe583/nomo` and `@nomo/verifier` are unpublished. The desktop apps were removed.                         |

## Documentation plan

Keep existing documents where they are. New pages supplement them and link to
the existing contract instead of copying it.

| Order | Section          | Available now                                                                                                               | Next pages                                                                                                                                |
| ----- | ---------------- | --------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| 1     | Get started      | [Quickstart](QUICKSTART.md), [Install](INSTALL.md)                                                                          | Connect a model provider, based on handbook section 6                                                                                     |
| 2     | Concepts         | [Context](CONTEXT.md), [Policy reference](POLICY-REFERENCE.md), [Recovery contract](RECOVERY-CONTRACT.md)                   | Separate pages for the write-path gate, R0 to R3 policy and approvals, signed ledger, and replay; then local agent identity               |
| 3     | MCP integrations | [Proxy](../packages/proxy/README.md), [Adapter conformance](ADAPTER-CONFORMANCE.md), handbook section 14                    | Claude Code, Claude Desktop, Cursor, VS Code, and then Codex and other stdio clients; a separate page for upstream HTTP servers           |
| 4     | Interfaces       | [TUI workspace](TUI-WORKSPACE.md), [GUI commands](GUI-COMMANDS.md)                                                          | Polish the terminal and web guides                                                                                                        |
| 5     | Reference        | [CLI](../packages/cli/README.md), handbook section 10, [SDK](SDK.md), [Companion API inventory](COMPANION-API-INVENTORY.md) | Complete CLI reference generated from or checked against the parser, configuration and environment variables, control-plane API reference |
| 6     | Security         | [Threat model](THREAT-MODEL.md), [Security policy](../SECURITY.md), [Operations](OPERATIONS.md)                             | Refresh the threat model against current code before publishing it on the docs site                                                       |
| 7     | FAQ              | Handbook sections 16 and 17                                                                                                 | Consolidate troubleshooting and common questions                                                                                          |
| 8     | Docs site        | [Marketing site](../site/index.html)                                                                                        | Build a static docs site after agreeing on its location                                                                                   |

### Docs site and landing page

The landing page specification in
[PR #156](https://github.com/Dawe583/nomo/pull/156) keeps the marketing site in
`site/` and links its documentation section to the English and Czech handbooks
on GitHub. It does not define a docs site or a hosting location. Until then, the
landing page should link to this index and the handbooks on GitHub.

A future static docs site should be generated from this `docs/` directory, with
no new paid service. Serve it as static files and keep the existing fonts
self-hosted. Scribe must agree with Pixel on where it is served (for example, a
`docs/` path beside the landing page) and with Cloud on hosting before adding a
site link. Publish only reader-facing pages, not internal handoffs or the
memory vault. Switch the landing page link only after the site is live.

### Writing rules

- Run every new command on a clean local setup and mark anything that could not
  be run. Use fixture data only; never include tokens, private keys or prompts.
- Describe the code as it is. Label partial and planned features.
- Keep the invariants from [Context](CONTEXT.md): R0 to R3 describe a call under
  declared preconditions, not a tool permanently; unknown calls are treated as
  R3; a valid policy with no matching rule holds; a missing or invalid policy
  denies; `fail-closed` is the default. Approvals bind the operation, the policy
  and the operator identity. A stop is not a rollback.
- Check the source files responsible for a behavior, and update the matching
  documentation in the same change.
- Follow [Standards](STANDARDS.md): no en dashes or em dashes, and no links to
  missing files.
