# NOMO roadmap audit and prioritized delivery plan

- **Date:** 2026-12-30 (Europe/Prague)
- **Audited revision:** `main` at [`7354a2ef`](https://github.com/Dawe583/nomo/commit/7354a2efff4624bbcfb608f78c454286b6ec7750) (2026-12-29 22:21 CET, "chore(graph): record review tests and terminal verification")
- **Author:** Atlas (Architect & Technical Planner)
- **Status:** proposal for David's review. Nothing here changes code, closes issues, or merges anything.
- **Companion spec:** [`docs/specs/web-surfaces.md`](specs/web-surfaces.md)

## 0. Scope, method and sources

Read on 2026-12-30 from a fresh clone of `Dawe583/nomo` plus the GitHub API (`gh`, logged in as Dawe583):

| Source | What was checked |
|---|---|
| `main` tree | 2,556 tracked files; top-level `packages/`, `apps/`, `cloud/`, `site/`, `gui-web/`, `policy/`, `paid/` |
| Guidance | [`AGENTS.md`](../AGENTS.md), [`AGENTS.local.md`](../AGENTS.local.md), [`README.md`](../README.md) |
| Contracts | [`docs/CONTEXT.md`](CONTEXT.md), [`docs/DECISIONS.md`](DECISIONS.md), [`docs/nomo/CONTRACT.md`](nomo/CONTRACT.md), [`packages/policy/README.md`](../packages/policy/README.md), [`policy/default.yaml`](../policy/default.yaml) |
| Plans / roadmaps | [`docs/superpowers/plans/2026-10-08-nomo-agent-identity-fleet-mvp-and-roadmap.md`](superpowers/plans/2026-10-08-nomo-agent-identity-fleet-mvp-and-roadmap.md) (the product roadmap, Milestones A–E), [`docs/RELEASE.md`](RELEASE.md), [`docs/RELEASE-NOTES-1.0.1.md`](RELEASE-NOTES-1.0.1.md), [`docs/BETA.md`](BETA.md), [`docs/MCP-OAUTH-LOCAL-SERVER.md`](MCP-OAUTH-LOCAL-SERVER.md), `docs/plans/*`, `docs/GUI-UPGRADE-*` |
| Work record | [`.nomo/work-state.json`](../.nomo/work-state.json): 305 nodes, 302 done, 1 active, 1 blocked, 1 cancelled |
| History | latest ~35 commits on `main` (2026-12-20 → 2026-12-29), 83 remote branches |
| PRs | 5 open (#151, #133, #135, #138, #140), recently merged (#152, #150, #149, #148) |
| Issues | 13 open (#1, #4, #10, #13, #32, #34, #55, #98, #110, #131, #153, #154, #155 — see §3.3), recently closed (#145, #146, #125–#127, #143, #144) |
| Releases | [`v1.0.1`](https://github.com/Dawe583/nomo/releases/tag/v1.0.1) (2026-12-20, **0 assets**), four `desktop-v0.1.0-beta.*` prereleases (VOID-era) |
| Code markers | `TODO`/`FIXME` comments in `packages/`, `apps/`, `cloud/`, `scripts/`: **none found**. Every hit is the product's own TODO checklist feature (`todo-tool.ts`, TUI "TODO n/m" rail) or `test.todo(...)` used to record an unwitnessed gate. |
| Live URLs | `https://nomo-vercel-services.vercel.app/` → 200 (control-plane web app); `https://dawe583.github.io/void/` → 404; repo homepage `https://void-pi-six.vercel.app` → 404; `https://void-tui.vercel.app/` → 404 |

There is no `docs/roadmap.md` or `ROADMAP` file in the repository. The authoritative roadmap is the Milestone A–E plan above, and `docs/SESSION-HANDOFF.md` names `.nomo/work-state.json` as the work record.

## 1. Core invariants this plan must respect

Taken from the repository, not invented:

1. **Reversibility classes R0–R3** ([README "What can you undo?"](../README.md#what-can-you-undo), [`packages/policy/README.md`](../packages/policy/README.md)):
   - `R0` fully reversible with a direct inverse — allow with ledger.
   - `R1` reversible with a trace or before-image — allow for a small blast radius, hold for a large one.
   - `R2` mitigable only, compensation rather than an inverse — hold or deny.
   - `R3` irreversible — hold or deny.
   - "Reversibility belongs to a call under declared preconditions, not permanently to a tool. Unknown blast radius is not zero." An unclassified call is treated as `r3`.
2. **Policy outcomes and defaults** ([`packages/policy/README.md`](../packages/policy/README.md), [`docs/CONTEXT.md`](CONTEXT.md)): decisions are `allow`, `hold`, `deny` (plus opt-in `observe-only`, never an error fallback). No rule matched in a valid file → **hold**. Missing, unreadable, invalid or unknown-version policy → **deny**. `fail-closed` is the default posture. None of the packs turns an R2 or R3 call into a reversible call.
3. **Approval binding** ([`docs/CONTEXT.md`](CONTEXT.md)): a hold approval binds the exact canonical operation digest, the policy digest and the operator identity the deployment can verify. Scope, expiry, revocation, policy digest and current decision are rechecked before dispatch. The local deployment has no user-to-user authentication and records the server-derived `local-operator` label; a caller-supplied name is never a verified principal.
4. **Ledger boundary** ([`docs/CONTEXT.md`](CONTEXT.md), [README "Security Model"](../README.md#security-model--honest-limits)): the ledger is append-only ("exposes append and read, never update"), hash-chained and signed per entry. Write-decision evidence is appended **before** forwarding a high-risk write; if the append fails, the call is not dispatched. The ledger is tamper-**evident**, not tamper-proof; a signature does not prove a human identity. "UI code consumes verified contracts and events; it does not reimplement classification, policy, recovery or ledger logic."
5. **Stops and revokes:** a stop blocks later calls after acknowledgement; it does not cancel a dispatched request or reverse side effects. A local revoke is not a fleet revoke.
6. **Secrets:** token, prompt and secret values never enter logs, events, ledger payloads, screenshots or durable workspace state. No agent token in browser storage.
7. **Licence line** ([`docs/DECISIONS.md`](DECISIONS.md) §5): Apache-2.0 open core; `apps/control-plane` and `cloud` are closed/paid. "A feature never moves from open to paid."
8. **Contributing rule** ([README](../README.md)): a feature that makes a hold reversible by removing it, adds a second ledger, invents a metric or adds a dependency will be declined.

Every step below is written so that a UI or marketing surface only **displays** server decisions and never recomputes a class, decision or verification verdict.

## 2. What is done (with evidence)

### 2.1 Product core

| Capability | Evidence |
|---|---|
| Classification registry, policy engine (allow/hold/deny), approval broker, signed hash-chained ledger, offline verifier | [`packages/registry`](../packages/registry), [`packages/policy`](../packages/policy), [`packages/ledger`](../packages/ledger), [`packages/verifier`](../packages/verifier); README "The write path" |
| Local control-plane web UI with Overview, Sessions, Runs, Documents, **Approvals**, **Ledger** (filters by class/decision, verify, export, record detail with taint + replay preview/apply), Settings | [`apps/control-plane/ui/src/main.tsx`](../apps/control-plane/ui/src/main.tsx) route table; [`pages.tsx`](../apps/control-plane/ui/src/pages.tsx) `Ledger()`, approvals inbox; [`ledger-detail.tsx`](../apps/control-plane/ui/src/ledger-detail.tsx); [`approval-review.tsx`](../apps/control-plane/ui/src/approval-review.tsx) |
| Control-plane API: `/api/approvals`, `/api/approvals/:id/decision`, `/api/feed`, `/api/ledger/verify`, `/api/ledger/export`, `/api/records/:seq/taint`, `/api/records/:seq/replay`, `/api/fleet/events` | [`apps/control-plane/api/server.ts`](../apps/control-plane/api/server.ts); hosted equivalents in [`cloud/server.mjs`](../cloud/server.mjs) |
| Rust TUI is the default `nomo tui` frontend; TS frontend deprecated fallback | [`docs/plans/2026-12-02-frontend-flip.md`](plans/2026-12-02-frontend-flip.md) (executed 2026-12-03); CHANGELOG "Unreleased" |
| Source installer and `nomo` launcher | [`scripts/install-nomo.sh`](../scripts/install-nomo.sh); README "Install the nomo command" |
| 1.0.1 source-level release: links moved to `Dawe583/nomo`, GLM defaults removed, protected-resource metadata slice, download links no longer advertise absent desktop installers | [`v1.0.1`](https://github.com/Dawe583/nomo/releases/tag/v1.0.1), [`docs/RELEASE-NOTES-1.0.1.md`](RELEASE-NOTES-1.0.1.md), commits [`46365363`](https://github.com/Dawe583/nomo/commit/46365363), [`6f31b6e1`](https://github.com/Dawe583/nomo/commit/6f31b6e1) |
| Local MCP OAuth authorization server slice (authorization code + PKCE loopback, RFC 8414 metadata) and RFC 7009 `POST /revoke` | [`57548e3e`](https://github.com/Dawe583/nomo/commit/57548e3e), [`507d23c2`](https://github.com/Dawe583/nomo/commit/507d23c2), [`docs/MCP-OAUTH-LOCAL-SERVER.md`](MCP-OAUTH-LOCAL-SERVER.md) |
| Canonical web origin `https://nomo-vercel-services.vercel.app/` in site, settings and OAuth callbacks | [`7338e86f`](https://github.com/Dawe583/nomo/commit/7338e86f), [`c0b9ca9c`](https://github.com/Dawe583/nomo/commit/c0b9ca9c), [`271032f8`](https://github.com/Dawe583/nomo/commit/271032f8) |
| TUI issues #153, #154, #155 implemented (saved theme default, `ms` delay unit, compact Help) | [`4fbd1d79`](https://github.com/Dawe583/nomo/commit/4fbd1d79) "feat(tui): add saved theme default, delay units and compact help (#153 #154 #155)" — the issues are still **open** on GitHub |
| Native tool-preview credential masking (release notes said PR #151 masking was not ported) | [`1f0188b2`](https://github.com/Dawe583/nomo/commit/1f0188b2) is on `main` |
| Latest TUI wave: studio navigation, session explorer, hunk review, diff approvals bound to reviewed edits | [`396184ce`](https://github.com/Dawe583/nomo/commit/396184ce), [`456b7b41`](https://github.com/Dawe583/nomo/commit/456b7b41), [`cd31ddde`](https://github.com/Dawe583/nomo/commit/cd31ddde), [`594547f3`](https://github.com/Dawe583/nomo/commit/594547f3) (2026-12-27 → 12-29) |

### 2.2 Recently merged PRs

- [#152](https://github.com/Dawe583/nomo/pull/152) native terminal release checks (merged 2026-12-19)
- [#150](https://github.com/Dawe583/nomo/pull/150) harness: compare signed eval runs, independent preference ballots (merged 2026-12-13)
- [#149](https://github.com/Dawe583/nomo/pull/149) TUI integration: work theater, sessions browser, ledger, a11y (merged 2026-11-23)
- [#148](https://github.com/Dawe583/nomo/pull/148) harness proposal fate fed back to reviewer (merged 2026-11-21)

## 3. What is unfinished

### 3.1 Product roadmap (Milestones A–E)

From [`docs/superpowers/plans/2026-10-08-nomo-agent-identity-fleet-mvp-and-roadmap.md`](superpowers/plans/2026-10-08-nomo-agent-identity-fleet-mvp-and-roadmap.md) and the README "What is still on the roadmap?" section.

| Item | State on `main` | Evidence |
|---|---|---|
| **A. MCP OAuth profile** (PRM, AS discovery, PKCE, `resource`, audience/scope, expiry, revocation, 401 challenge) | **Partial.** PRM + challenges + resource/scope conformance, local AS slice with PKCE and in-process revocation exist. Missing: refresh tokens, introspection, dynamic client registration, persistence, Workbench wiring. | [`docs/MCP-OAUTH-LOCAL-SERVER.md` "Honest Limitations"](MCP-OAUTH-LOCAL-SERVER.md); [`docs/RELEASE-NOTES-1.0.1.md`](RELEASE-NOTES-1.0.1.md) |
| **A. Trusted agent and run registry**, short-lived per-run proxy grants | **Not shipped** (README lists "registered fleet identity runtime" and "short-lived per-run proxy grants" as planned) | [README](../README.md) |
| **A. Per-agent policy wired into the proxy** | **Not wired.** `@nomo/agent-policy` implements `checkPolicy`; no non-test file outside the package references it. | [`docs/nomo/CONTRACT.md` status table](nomo/CONTRACT.md) ("Proxy wiring of `checkPolicy` — not started") |
| **A. State migration** (`.void` → `.nomo`) | Listed as planned in README; environment aliases exist with NOMO precedence | [README](../README.md), [`docs/CONTEXT.md`](CONTEXT.md) |
| **B. Hosted control plane and live fleet state**: durable identity store, registration/enrollment, `active/revoking/revoked/disconnected/unknown` feed, fleet revoke with acknowledgement accounting, policy rollout preview/rollback | **Not shipped.** `/api/fleet/events` reports `"scope": "this process only"`. The Milestone B ADR is in progress by Atlas; Fleet will implement it. | [`server.ts`](../apps/control-plane/api/server.ts) fleet events handler; README |
| **C. Complete coding-agent Harness** | Largely built (learning loop, proposal review, retrieval prefilter, presets); graph node `h17-human-validated-reward-model` is **blocked** on independently human-labelled preference data; learned adapters stay inactive | [`.nomo/work-state.json`](../.nomo/work-state.json) |
| **D. Design-partner beta**, **E. GA** | Not started as programs; demand "remains unvalidated" | roadmap plan; [`docs/CONTEXT.md`](CONTEXT.md) |

### 3.2 Release and distribution

From [`docs/RELEASE.md` "Blocks public release"](RELEASE.md) and [`docs/RELEASE-NOTES-1.0.1.md`](RELEASE-NOTES-1.0.1.md):

- `@nomo/verifier` and bundled `@dawe583/nomo` (GitHub Packages) are **unpublished**; the manual publish workflow has not been run. `server.json` still says version `0.1.0`.
- No clean-machine / five-minute quickstart evidence; no MCP Registry listing.
- `v1.0.1` release has **no downloadable assets**.
- Real-service e2e (disposable Postgres/S3) and replay apply with a real executor.
- Production KMS and key-rotation drill; physical mobile keyboards, VoiceOver/TalkBack, true 200% zoom acceptance ([docs/MOBILE-ACCESSIBILITY-ACCEPTANCE.md](MOBILE-ACCESSIBILITY-ACCEPTANCE.md), [`docs/BETA.md`](BETA.md)).
- Pricing, Polar integration and legal decisions pending (1.0.1 notes).
- No production Vercel/Supabase credential verification or hosted deployment exercise recorded for 1.0.1.
- Human approval identity and authenticated remote access "remain unimplemented" (RELEASE blocker 7).

### 3.3 Open GitHub issues

| Issue | Summary | Assessment |
|---|---|---|
| [#153](https://github.com/Dawe583/nomo/issues/153), [#154](https://github.com/Dawe583/nomo/issues/154), [#155](https://github.com/Dawe583/nomo/issues/155) | TUI theme save, delay unit, compact Help | Implemented by [`4fbd1d79`](https://github.com/Dawe583/nomo/commit/4fbd1d79); needs verification against each issue's acceptance list, then David decides on closing |
| [#32](https://github.com/Dawe583/nomo/issues/32) | Packaged CLI installs offline; human release decision remains | Owner decision: package identity and publication |
| [#55](https://github.com/Dawe583/nomo/issues/55) | Paid capabilities without enforcement point; licence boundary | Partly historical; draft PR #140 addresses comments only; product/legal decision open |
| [#131](https://github.com/Dawe583/nomo/issues/131) | Blocked OMP/Prime provider transports lacking documented contracts | External contract dependency |
| [#10](https://github.com/Dawe583/nomo/issues/10), [#13](https://github.com/Dawe583/nomo/issues/13) | Owner-only permissions; Windows Node 24/26 matrix unverified | Needs a Windows verification run |
| [#4](https://github.com/Dawe583/nomo/issues/4) | Vercel preview blocked for unlinked commit authors | Vercel team access; account action |
| [#98](https://github.com/Dawe583/nomo/issues/98), [#110](https://github.com/Dawe583/nomo/issues/110), [#34](https://github.com/Dawe583/nomo/issues/34) | GitHub Actions jobs never start (account billing) | Account-level; repo workflows are now `*.yml.disabled`, and RELEASE.md says hosted CI is not an engineering prerequisite. Do **not** resolve by spending money. |
| [#1](https://github.com/Dawe583/nomo/issues/1) | Program: first €10k MRR (VOID-era) | Its canonical plan is in the documentation retirement set; decide whether to close or rewrite for NOMO |

### 3.4 Open pull requests

| PR | State | Assessment |
|---|---|---|
| [#151](https://github.com/Dawe583/nomo/pull/151) integration candidate | open, 18 ahead / 124 behind `main` | Retrieval screen salvaged by [`48d3824e`](https://github.com/Dawe583/nomo/commit/48d3824e); masking later landed via `1f0188b2`. Needs a diff review of what remains unique, then close or rebase |
| [#133](https://github.com/Dawe583/nomo/pull/133) unify harness instructions | draft, 874 behind | Stale; re-evaluate |
| [#135](https://github.com/Dawe583/nomo/pull/135) Windows workspace test isolation | draft, 874 behind | Related to #10/#13 |
| [#138](https://github.com/Dawe583/nomo/pull/138) unblock CI for harness readiness | draft, 874 behind | Tied to hosted CI |
| [#140](https://github.com/Dawe583/nomo/pull/140) licence boundary docs | draft, 874 behind | Notes `apps/control-plane/LICENSE` wording conflict for the owner |

### 3.5 Web surfaces (detail in the companion spec)

- **Marketing site [`site/`](../site/index.html)** is a downloads page with stale content:
  - canonical and `og:url` point at `https://dawe583.github.io/void/`, which returns **404**, and GitHub Pages is not enabled on the repo;
  - the source ZIP link is pinned to `bf407da` (14 September 2026), far behind `main` and `v1.0.1`;
  - copy leads with recovery ("NOMO reverses one write…"), while the README positions NOMO as MCP tool governance ("Who approves the next write?");
  - it is not part of the Vercel build (`pnpm build` builds the control-plane web app), so it has no known live host.
- The GitHub repository homepage is `https://void-pi-six.vercel.app`, which returns **404**.
- **Web UI/dashboard:** the control-plane UI already has ledger, approvals and replay. Gaps: no dedicated policy view (there is no `/api/policy` route; policy attribution exists only as `attribution.policyDigest` / `attribution.rule` on ledger records), class R0–R3 is shown as a badge but the decision rationale/rule is not surfaced as a first-class policy-decision view, and fleet events are process-scoped.
- [`gui-web/`](../gui-web/README.md) is a fixture-only prototype and must not be presented as the product.

### 3.6 Other open items

- Graph node `wave5-adversarial-review-20261223` is still **active** (read-only adversarial review reconciliation).
- Rust parity decisions still open: `/pet` product scope and model-picker pane split ([`docs/plans/2026-12-06-rust-theme-and-pet-decisions.md`](plans/2026-12-06-rust-theme-and-pet-decisions.md)).
- BETA remaining roadmap: native Codex/Claude Code/OpenCode process adapters, PTY embedding, product multi-agent orchestration, production KMS.

## Team & ownership

| Area | Agent |
|---|---|
| General code | Forge |
| Web UI and landing page implementation | Pixel |
| Marketing media | Studio |
| Deploy, infrastructure and database | Cloud |
| Review and QA | Sentinel |
| Architecture and ADRs | Atlas |
| MCP and OAuth, Milestone A | Vector |
| Policy engine and wiring `checkPolicy` into the proxy | Warden |
| Agent identity and revocation, Milestone B | Fleet |
| Cryptography and audit ledger | Ledger |
| Rust TUI | Ferro |
| Swift/Apple | Orbit |
| Release and distribution (release assets, npm publishing, downloads) | Relay |
| Developer documentation | Scribe |
| Landing page product copy and SEO | Beacon |
| Control-plane dashboard frontend | Prism |
| Backend/API (e.g. read-only `/api/policy`) | Harbor |
| Tests | Probe |
| Security red-team | Breach |
| Performance and observability | Pulse |
| Launch and community | Herald |

The Milestone B ADR is in progress by Atlas; Fleet will implement it. **David** retains the decisions only he can make.

## 4. Ordered next steps

Owners follow the Team & ownership table above. A secondary owner or reviewer is shown in parentheses. **David** marks decisions only he can make.

| # | Step | Owner | Depends on | Acceptance criteria |
|---|---|---|---|---|
| 1 | Verify #153/#154/#155 against their acceptance lists on `main` (`4fbd1d79`), record evidence in each issue | Ferro (Sentinel review) | — | Each acceptance bullet mapped to a passing check or a named gap; recommendation to close or keep open. Closing is David's call |
| 2 | Fix repository homepage (dead `void-pi-six.vercel.app`) to the canonical origin or the future landing page | David (repo setting) / Cloud | Step 9 host decision | `gh api repos/Dawe583/nomo --jq .homepage` returns a URL that answers 200 |
| 3 | Landing page content refresh in `site/`: governance positioning, current install commands, `v1.0.1` release link, remove dead canonical/OG URLs and pinned `bf407da` ZIP | Pixel + Beacon (Relay: downloads and release links) | Spec (b) approved | Spec (b) acceptance criteria pass; `node --test scripts/src/site-origin-links.test.mjs` passes; no link to a 404 |
| 4 | Decide and configure a host for `site/` (separate Vercel project or static host on an existing free tier) without changing the root `vercel.json` of the app | Cloud | Step 3 | Landing page served at a stable HTTPS URL; app deployment unaffected; no paid plan |
| 5 | Landing media: hero visual of the approval flow, short teaser cut from [`marketing/teaser/`](../marketing/teaser/README.md), OG image | Studio | Step 3 copy freeze | Assets committed or linked, labelled as illustration where not a live capture, no secrets in frames |
| 6 | Dashboard: policy-decision view over existing ledger attribution (R0–R3 class, decision, rule index + rationale, policy digest) | Harbor (API shape if a field is missing) + Prism (UI; Pixel review) | Spec (a) approved | Spec (a) §A acceptance; UI never recomputes class or decision |
| 7 | Dashboard: approvals queue and replay polish (expiry countdown, digest binding shown, replay refusal reasons) | Prism (Pixel review) | Step 6 | Spec (a) §A acceptance for approvals and replay |
| 8 | QA pass of dashboard + landing: accessibility (keyboard, contrast, 200% zoom where feasible), mobile widths, link check, invariant wording check | Sentinel (Probe tests; Pulse performance) | Steps 3, 6, 7 | Written QA report with evidence; no claim exceeds what the server returns |
| 9 | Triage stale PRs #151, #133, #135, #138, #140: list unique remaining changes, recommend close/rebase | Sentinel → David | — | One table per PR; no merge or close without David |
| 10 | Milestone A completion: persist OAuth grants/revocations, wire the local AS into the Workbench entrypoint, refresh/introspection decision, wire `checkPolicy` per-agent policy into the proxy | Vector (OAuth and Workbench) + Warden (`checkPolicy` proxy wiring); Breach security review | David confirms contract items in `docs/nomo/CONTRACT.md` | Milestone A exit gate: positive and negative conformance for issuer, audience, resource, scope, PKCE, expiry, revoked and wrong-resource tokens, 401 responses, no upstream token passthrough |
| 11 | Distribution decision: publish `@dawe583/nomo` to GitHub Packages (manual workflow) and/or attach source/bundle assets to a release; fix `server.json` version | David decides → Relay executes (Cloud infra) | Step 10 not required | Clean-machine install from the published artifact reaches the first hold; release page lists the asset |
| 12 | Windows Node 24/26 verification for #10/#13 on a Windows machine | Probe (Sentinel review) | Windows host available | Matrix results recorded with command output |
| 13 | Milestone B design: durable identity/fleet store, acknowledgement states, fleet revoke semantics (design only first) | Atlas (ADR, in progress) → Fleet (implementation; Cloud DB, Ledger crypto) | Step 10 | ADR reviewed; ledger stays independently verifiable and is not replaced by the DB as trust root |

Priority rationale: steps 1–5 are small, unblock the public face of NOMO and need no product decisions beyond hosting; 6–8 make the existing dashboard explain policy decisions; 9 cleans the queue; 10–13 are the product roadmap proper.

## 5. Open questions for David

1. Where should the marketing landing page live: a new path on the existing Vercel project, a separate free Vercel project, or GitHub Pages? (`gui-web/README.md` warns against editing the root `vercel.json` for previews.)
2. Should the landing page lead with MCP tool governance (README) or with recovery/undo (`site/` today)?
3. Close #153–#155 after Sentinel verification?
4. Is publishing `@dawe583/nomo` to GitHub Packages approved, and should it be public?
5. Keep or close the VOID-era program issue #1?
