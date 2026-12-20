# NOMO 1.0.1 release notes

Date: 2026-12-20

Status: source-level release notes for `main` covering commits `eeac657d`
through `8b63d710` plus the follow-up release-readiness changes for downloads,
retired-model filtering, and OAuth resource conformance. They cover local
source changes and local verification only. They are not a claim of production
readiness, hosted deployment, sales readiness, or published prebuilt
artifacts.

## Highlights

- Onboarding and active repository metadata now point at `Dawe583/nomo` instead
  of stale `Dawe583/void` links. This covers the README, beta guide, handbook
  setup steps, installer, workspace package metadata, container build, security
  policy, public demo, and site copy. The README and beta guide describe cloning
  the public repository. (`eeac657d`, `46365363`)
- Active demo and GUI paths no longer default to GLM. The public demo uses
  NVIDIA NIM Llama 3.3 70B, GUI fixtures use gpt-oss-120b, and the free-model
  retry table keeps only the verified `text.pollinations.ai` entry for
  `gpt-oss-20b`. The intentional retired-id deny-list is preserved. (`7375f633`)
- The retired GLM master prompt and GLM agent roster files were removed, along
  with their stale changelog entry. (`f5ceeca7`)
- Workbench gained the salvaged PR #151 retrieval path and scoring evidence. The
  Rust/Wasm retrieval prefilter lives in
  `packages/workbench/src/harness-query-screen.ts` with its reference source in
  `packages/harness-rs/screen.rs`; small or dense queries and runtimes without
  Wasm fall back to the existing TypeScript path. Supplementary unreversed
  document operation counts are reported outside scoring criteria and
  guardrails in `packages/workbench/src/harness-scores.ts`. Cancellation-order
  coverage, the r62 PTY restart-persistence driver
  (`scripts/rust-tui-pty/r62_verify.py`), and updated r23cd verification
  (`scripts/rust-tui-pty/r23cd_verify.py`) were added. (`48d3824e`)
- The local MCP HTTP endpoint in
  `packages/proxy/src/transport/http-server.ts` can opt in to RFC 9728
  protected-resource metadata at `/.well-known/oauth-protected-resource` and
  its path-aware `/mcp` form. When an authorization server URL is configured,
  metadata advertises optional `scopes_supported`, Bearer challenges include
  `resource_metadata`, invalid tokens and wrong resources return
  `invalid_token`, and a grant missing `requiredScopes` returns
  `403 insufficient_scope`. Without that option the endpoint remains
  local-grant-only and publishes no metadata. (`fd642e22` and follow-up OAuth
  resource-conformance work)
- The public site and control-plane settings no longer advertise dead desktop
  beta DMG, EXE, or checksum links. They state that prebuilt desktop installers
  are not currently published and point to the releases page and terminal
  setup. (follow-up downloads-truth work)
- Workbench now shares one fail-closed retired/GLM model predicate between
  session validation and provider-catalog construction. Retired and GLM-family
  rows in the pinned manifest cannot appear as configurable descriptors,
  defaults, or import state, while `provider-manifest.json` bytes stay
  unchanged. (follow-up retired-model-filter work)
- Release-readiness audit follow-up nodes were recorded in the task graph. This
  changes no runtime behavior. (`8b63d710`)

## Install and run

Requires Node.js 24 or newer and pnpm. From a source checkout:

```sh
pnpm install --frozen-lockfile
pnpm tui
./nomo --version
```

`./nomo --version` prints `nomo 1.0.1`.

## Verification evidence

The following results were recorded by the parent agent on 2026-12-19/20. They
are cited here as recorded evidence, not as checks rerun by this documentation
change:

- After the release-readiness follow-up changes: Workbench suite 1649 tests,
  1646 passed, 0 failed, 3 skipped.
- Proxy full suite: 203 tests, 203 passed, 0 failed.
- Control-plane UI full suite: 165 tests, 165 passed, 0 failed.
- Documentation truth/release/handbook checks: 26 tests, 26 passed, 0 failed.
- Typecheck: exit 0 across the workspace.
- Earlier recorded Rust retrieval screen: 1/1 passed.
- Earlier recorded PTY verification: r62 and r23cd passed.
- Work-graph check: all zero violations.
- Diff check: clean.
- `./nomo --version`: `nomo 1.0.1`.

A local pass is not a clean-machine, cross-platform, or live-provider
certification.

## Remaining blockers and not verified

- No production Vercel or Supabase credentials were verified, and no hosted
  deployment was exercised.
- Pricing, Polar integration, and legal decisions remain pending.
- Prebuilt desktop beta release assets are absent. Active download descriptors
  and public links now point to the releases page and terminal setup instead
  of missing DMG, EXE, or checksum files. No desktop release asset is uploaded
  or claimed by these notes.
- MCP OAuth Milestone A is incomplete. The resource endpoint enforces optional
  required scopes, exact resource binding, and protected-resource metadata,
  but there is no authorization server, PKCE flow, token introspection, or
  revocation implementation here.
- Protected `tui-rs` credential masking from PR #151 was not ported. The salvage
  commit explicitly omits credential-masking work because it depends on
  protected `tui-rs` changes.
- No npm or GitHub Packages publication was performed. The workspace packages
  remain private, and `@nomo/verifier` and the bundled `@dawe583/nomo` CLI remain
  unpublished.
- Historical evidence in `docs/RELEASE.md` and
  `docs/RELEASE-1.0.1-MATRIX.md` was not rewritten and does not describe new
  verification for 1.0.1.
