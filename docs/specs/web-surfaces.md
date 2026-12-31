# Spec: NOMO web surfaces — operator dashboard and marketing landing page

- **Date:** 2026-12-30 (Europe/Prague)
- **Baseline:** `main` at [`7354a2ef`](https://github.com/Dawe583/nomo/commit/7354a2efff4624bbcfb608f78c454286b6ec7750)
- **Author:** Atlas (Architect & Technical Planner)
- **Status:** draft for David's review
- **Audit:** [`docs/roadmap-audit.md`](../roadmap-audit.md)

Two surfaces:

- **(a) NOMO web UI / dashboard** — ledger view, policy decisions R0–R3, approvals queue, replay. Built on the existing control-plane UI, not a new app.
- **(b) Marketing landing page** — explains what NOMO is and how to download/install it.

## Shared invariants (both surfaces)

From [`docs/CONTEXT.md`](../CONTEXT.md), [`packages/policy/README.md`](../../packages/policy/README.md), [README](../../README.md):

1. **R0–R3 are reversibility classes of a call under declared preconditions**, not permanent tool properties: `R0` fully reversible with a direct inverse; `R1` reversible with a trace or before-image; `R2` mitigable only (compensation, not inverse); `R3` irreversible. Unknown blast radius is not zero; an unclassified call is treated as `r3`.
2. **Decisions** are `allow`, `hold`, `deny` (plus opt-in `observe-only`). Unmatched rule in a valid policy → hold; broken/missing policy → deny; `fail-closed` is default.
3. **Approval binding:** an approval binds the exact operation digest, policy digest and verifiable operator identity; everything is rechecked before dispatch. Local decisions are recorded as `local-operator`; the UI never presents a typed name as a verified principal.
4. **Ledger boundary:** append-only, hash-chained, signed per entry; decision evidence is written before a high-risk write is forwarded. The ledger is tamper-evident, not tamper-proof. **UI code consumes verified contracts and events; it does not reimplement classification, policy, recovery or ledger logic.**
5. **Stops/revokes:** a stop is not a rollback; a local revoke is not a fleet revoke. Process-scoped fleet events must be labelled "this process only".
6. **Secrets:** no tokens, prompts or secret values in UI payloads beyond what the API already returns, logs, screenshots or browser storage.
7. **Licence line:** `apps/control-plane` and `cloud` are closed/paid; the taint graph on the hosted side is entitlement-gated (`402 capability_not_included`). Nothing moves from open to paid.
8. No invented metrics (CONTRIBUTING).

---

# (a) NOMO web UI / dashboard

## A.1 Goal and non-goals

**Goal:** an operator can, in the browser, see every recorded tool call with its R0–R3 class and policy decision and why, decide pending holds, and preview/apply a guarded replay — all from server-verified data.

**Non-goals:** a new frontend framework; recomputing classification or policy in the browser; fleet-wide revocation UI (Milestone B, not shipped); editing policy files from the browser in this slice; reviving the `gui-web/` prototype or the removed desktop app.

## A.2 Existing baseline (what already ships)

Product UI: [`apps/control-plane/ui/`](../../apps/control-plane/ui/src/main.tsx) (React + Vite), served by [`apps/control-plane/api/server.ts`](../../apps/control-plane/api/server.ts) locally (`pnpm gui`) and by `cloud/` + Nitro on Vercel. Routes: `chat`, `overview`, `sessions`, `runs`, `documents`, `approvals`, `ledger`, `connections`, `models`, `project-workspace`, `settings`.

| Area | Existing UI | Existing API |
|---|---|---|
| Ledger | [`pages.tsx` `Ledger()`](../../apps/control-plane/ui/src/pages.tsx): table `#`, Time, Tool, Class badge, Decision, Digest; filters `workspace`, `decision`, `klass`, `outcome`, `from`, `to`; export link | `GET /api/feed?workspace=…` → `entries[]` (`seq`, body fields, `hash`, `digest`, `prev_hash`), `verified`, `signed`, `substitutionDetected`, `integrity`, `checked`, `verificationKey` |
| Verify | [`ledger-verify.tsx`](../../apps/control-plane/ui/src/ledger-verify.tsx) | `GET /api/ledger/verify` → `ok`, `verified`, `signed`, `substitutionDetected`, `integrity`, `checked`, `head`, `verificationKey` |
| Export | link to `/api/ledger/export` | `GET /api/ledger/export` → `format: "void.signed-ledger.v1"`, entries, head, verification block |
| Record detail | [`ledger-detail.tsx`](../../apps/control-plane/ui/src/ledger-detail.tsx): decision badge, digest, taint graph, replay preview/apply | `GET /api/records/:seq/taint`, `GET|POST /api/records/:seq/replay` |
| Approvals | approvals inbox in [`pages.tsx`](../../apps/control-plane/ui/src/pages.tsx) (risk-first: R3 and R2 on top), [`approval-review.tsx`](../../apps/control-plane/ui/src/approval-review.tsx) with diff and required denial reason | `GET /api/approvals?history=true` (merges Workbench approvals with pending proxy holds), `POST /api/approvals/:id/decision` |
| Fleet | none dedicated | `GET /api/fleet/events?after=` → `items`, `stopAck`, `scope: "this process only"` |

### Data models (as defined in the repo)

Ledger entry [`JsonlEntry`](../../packages/ledger/src/store.ts): `workspace`, `seq`, `body`, `prev_hash`, `hash`, `key_id`, `alg`, `signature`.

Feed record [`LedgerFeedRecord`](../../packages/ledger/src/feed.ts): `seq`, `at`, `tool`, `klass`, `decision`, `argsDigest`, `captureDigest?`, `approvalMs?`, `attribution?`, `reversal?`, `keyId`, `prevDigest`, `digest`.

Attribution [`LedgerAttribution`](../../packages/ledger/src/attribution.ts): `policyDigest`, `modelId?`, `requestDigest?`, `rule?: { index, rationale? }`. Absence of attribution means the record makes no attribution claim.

Approval record [`ApprovalRecord`](../../packages/policy/src/approvals.ts): `holdId`, `decisionToken?`, `call: PolicyCall`, `expiresAt`, `createdAt?`, `status: "pending" | "approved" | "denied" | "expired" | "cancelled"`, `notify`, `policyDigest?`, `argsDigest?`, `by?`, `reason?`, `decidedAt?`, `approvalMs?`.

Policy call [`PolicyCall`](../../packages/policy/src/decide.ts): `tool`, `connector`, `workspace`, `klass`, `blastRadius`, `unclassified?`.

Held call [`HeldCall`](../../packages/policy/src/hold.ts): `id`, `tool`, `klass`, `blastRadius`, `ruleIndex`, `rationale`, `args` (shown to the approver, never stored beyond the process), `heldAt`, `expiresAt`, `notify`, `policyDigest?`, `argsDigest?`.

Decision request body (from [`approval-review.tsx`](../../apps/control-plane/ui/src/approval-review.tsx)): `{ kind: "approved" | "denied", token: decisionToken, reason? }`; denial requires a reason. Server responses: `400 invalid_decision`, `409 decision_refused` (expired, already decided or unknown), `503 approvals_not_wired`. Hosted `cloud/server.mjs` additionally requires the hold token (`403` on mismatch).

Replay (`/api/records/:seq/replay`): `GET` = dry-run preview; `POST { digest }` applies and requires `digest === entry.hash` (`409 preview_digest_required` / "Preview this exact record first."), a configured signature key (`409 signature_key_required`) and `NOMO_SNAPSHOT_DIR` (`409 snapshots_not_configured`). Managed document records use the captured inverse (`operationId`); records without one answer "This call has no captured document inverse." Drift and missing captured state are refused.

## A.3 Gap analysis

| Need | Today | Gap |
|---|---|---|
| Ledger view | Exists with class/decision filters, verify, export | Record detail does not present `attribution` (policy digest, rule index, rationale) as a readable "why"; `reversal` link not prominent |
| Policy decisions R0–R3 | Class badge and decision column | No policy-decision view grouping records by class × decision, and no read-only view of the active policy rules. There is **no `/api/policy` route** |
| Approvals queue | Exists, risk-first, denial reason required | Show binding explicitly: `argsDigest`, `policyDigest`, expiry countdown from server `expiresAt`, and that the recorded actor is `local-operator` locally |
| Replay | Preview/apply with digest binding | Refusal reasons (`snapshots_not_configured`, `signature_key_required`, drift) should be shown verbatim with a plain explanation; never offer apply when preview says `canApply: false` |

## A.4 Pages and sections

### A.4.1 Ledger (`/ledger`, existing, extended)
- Verification banner from `/api/ledger/verify`: distinguish "chain integrity" from "signature-checked" (`signed`), and show `substitutionDetected` when true. Never label a hash-only check "verified".
- Table as today, plus optional columns **Rule** (`attribution.rule.index`) and **Reversal** (`reversal` present → link to the reversed record).
- Record drawer: tool, class, decision, `argsDigest`, `approvalMs`, attribution block (policy digest, rule index + rationale, model id), key id, prev/current digest, taint (respecting hosted `402`), replay preview.

### A.4.2 Policy decisions (`/ledger?view=decisions`, new view inside Ledger)
- Matrix **R0–R3 × allow/hold/deny** computed client-side **only by counting** records returned by `/api/feed` for the selected workspace and time range. Counts are labelled "records in this view", never as rates or metrics.
- Class definitions shown next to the matrix, copied from README.
- Clicking a cell filters the ledger table to that class and decision.
- Read-only **active policy** panel: requires a new Harbor endpoint (see A.5). Until it exists, the panel is hidden, not faked. It shows rule order (first match wins), match keys, decision, hold seconds, rationale, and the policy digest, so an operator can compare it with `attribution.policyDigest`.

### A.4.3 Approvals queue (`/approvals`, existing, extended)
- Pending first, R3/R2 on top (existing behaviour).
- Card: tool, connector, workspace, class badge, blast radius ("unknown" when undefined, never 0), rule index and rationale, created/expiry time, status.
- Review: diff (existing), binding block (`argsDigest`, `policyDigest`), approve / deny (reason required to deny).
- After decision: show server result; on `409` show "already resolved or expired" and refresh; never retry automatically.
- History tab: approved, denied, expired, cancelled with `by`, `reason`, `approvalMs` when present.

### A.4.4 Replay (record drawer, existing, extended)
- Step 1 Preview (`GET`): show returned `lines`, `digest`, `canApply`.
- Step 2 Apply (`POST { digest }`) enabled only after a successful preview of the same digest and `canApply !== false`; explicit confirmation naming the record `seq`.
- Refusals displayed with the server `error`/`message`. Copy states that replay refuses drift and needs captured state, and that a point-in-time restore is not an inverse.

## A.5 API changes (Harbor)

| Change | Why | Contract |
|---|---|---|
| Confirm `/api/feed` entries include `attribution` and `reversal` | Detail and policy view need them | If missing from the response, pass through the feed record fields unchanged; no new computation |
| New `GET /api/policy?workspace=` (read-only) | Active policy panel | Returns `{ version, digest, source, rules: [{ index, match, decision, seconds?, notify?, rationale? }], loaded: boolean, error?: string }` from the same loader the proxy uses (`loadPolicy`). Never returns secrets. A broken policy returns `loaded: false` with the error, matching the deny-on-broken-policy rule |
| No write endpoints for policy in this slice | Avoid policy mutation from the browser | — |

## A.6 Acceptance criteria (a)

1. Ledger, approvals and replay views render only fields returned by the API; no client-side classification, policy evaluation or signature verification.
2. A record with `klass` R2/R3 is never shown as reversible; unknown blast radius renders "unknown".
3. Verification banner shows three distinct states: signature-checked, integrity-only, failed; `substitutionDetected: true` is visible.
4. Policy-decision matrix counts equal the filtered ledger rows for the same filters (checked by Sentinel on fixture data).
5. Approval decision sends `kind`, `token` and optional `reason`; deny without reason is blocked client-side and server-side; `409` shows a conflict message and refreshes.
6. Replay apply is impossible without a prior preview of the same digest; refusal codes are shown verbatim.
7. Fleet events, if shown, carry "this process only".
8. Keyboard navigation, visible focus, and layouts at 320, 768 and 1280 px widths; Czech/English labels follow existing `t()` pattern.
9. No token or secret appears in the DOM beyond existing API fields; `decisionToken` is never rendered as text.
10. Existing control-plane UI tests still pass (run only when David authorizes tests, per `AGENTS.local.md`).

## A.7 Owner split (a)

| Owner | Work |
|---|---|
| Prism (Pixel review) | Ledger drawer attribution, policy-decision view, approvals binding block, replay refusal presentation, responsive/a11y |
| Harbor | Verify/pass through `attribution`/`reversal` in `/api/feed`; read-only `GET /api/policy`; keep hosted entitlement behaviour |
| Cloud | Preview deployment of the branch (no production deploy without David); confirm hosted vs local API parity |
| Studio | Screenshots for docs/marketing from fixture data only, secrets excluded |
| Sentinel | QA against A.6, invariant wording review, regression check |

## A.8 Open questions (a)

1. Should the policy-decision view be a Ledger tab or a separate route?
2. Is a read-only `GET /api/policy` acceptable on the hosted side, or local-only?
3. Should harness proposal approvals (already in the UI) appear in the same approvals queue or stay separate? They are a different approval type (proposal digest).
4. Hosted taint is paid (`402`); should the dashboard hide the taint button or show an upgrade explanation?

---

# (b) Marketing landing page

## B.1 Goal and non-goals

**Goal:** a visitor understands what NOMO is in under a minute and can install it from source, find releases, docs and the GitHub repository.

**Non-goals:** accounts, payments, newsletter capture, analytics that need consent banners, advertising unpublished installers, claiming production readiness or fleet features.

## B.2 Existing baseline

- [`site/index.html`](../../site/index.html) + [`site/styles.css`](../../site/styles.css) + fonts + [`site/whitepaper/`](../../site/whitepaper/index.html): a downloads page. Problems found on 2026-12-30:
  - `canonical` and `og:url` = `https://dawe583.github.io/void/` → **404**; GitHub Pages disabled on the repo.
  - Source ZIP pinned to `bf407da98deb7ad7d75648911e989f24bdea9f23` (14 September 2026).
  - Positioning is recovery-first; README positions NOMO as MCP tool governance.
  - Not included in `pnpm build`; no live host found.
  - Guarded by [`scripts/src/site-origin-links.test.mjs`](../../scripts/src/site-origin-links.test.mjs) (canonical origin allowlist, no download-shaped paths).
- Live web app: `https://nomo-vercel-services.vercel.app/` (canonical origin per [`docs/BETA.md`](../BETA.md)).
- Releases: [`v1.0.1`](https://github.com/Dawe583/nomo/releases/tag/v1.0.1) has no assets; desktop installers are not published.

## B.3 Positioning and copy source

Use README as the source of truth: "NOMO checks MCP tool calls before they reach your systems. Set a policy, pause risky writes for review and verify the signed record offline." Honest limits from README "Local beta" and "Security Model" must be kept: fleet-wide identity and revocation are planned; the ledger is tamper-evident, not tamper-proof.

## B.4 Page sections

1. **Hero** — headline + one-sentence description (README wording), primary CTA "Install" (scroll to install), secondary "Open web app" → `https://nomo-vercel-services.vercel.app/`, "GitHub" → `https://github.com/Dawe583/nomo`. Visual: existing [`.github/readme/hold.svg`](../../.github/readme/hold.svg) or Studio asset, labelled as illustration if schematic.
2. **How it works: the write path** — Classify → Decide → Record (README "The write path"), with architecture SVG [`docs/assets/readme-architecture-*.svg`](../assets/).
3. **Reversibility classes R0–R3** — the README table, with "Reversibility belongs to a call under declared preconditions, not permanently to a tool."
4. **Approvals** — held calls wait for a person; approval binds the exact operation and policy; expired holds fail.
5. **Signed ledger and offline verification** — `node packages/verifier/verify-ledger.mjs ledger-bundle.jsonl --public-key "$PUBLIC_KEY_SPKI"`; note "tamper-evident, not tamper-proof".
6. **Interfaces** — Rust terminal (`nomo tui`), local web UI (`pnpm gui`), CLI commands (`feed`, `approvals`, `approve`, `replay`, `verify`).
7. **Install** (see B.5).
8. **Status and limits** — local beta; planned items from README roadmap; no desktop installers published.
9. **Docs and links** — [Handbook](https://github.com/Dawe583/nomo/blob/main/docs/HANDBOOK.md), [Česká příručka](https://github.com/Dawe583/nomo/blob/main/docs/HANDBOOK.cs.md), [Releases](https://github.com/Dawe583/nomo/releases), [Issues](https://github.com/Dawe583/nomo/issues), [Licence](https://github.com/Dawe583/nomo/blob/main/LICENSE), whitepaper.
10. **Footer** — Apache-2.0 for the open core; note that `apps/control-plane` and `cloud` are closed/paid.

## B.5 Install section: real commands from the repo

Requirements: Node.js 24 or newer, pnpm 10, Git; Rust/cargo optional for the default TUI.

Install the `nomo` command (README and [`docs/BETA.md`](../BETA.md)):

```sh
git clone --depth 1 https://github.com/Dawe583/nomo.git "$HOME/.local/share/nomo-cli"
bash "$HOME/.local/share/nomo-cli/scripts/install-nomo.sh"
```

Or from a checkout:

```sh
git clone --depth 1 https://github.com/Dawe583/nomo.git
cd nomo
pnpm install --frozen-lockfile
pnpm tui:rs && pnpm tui     # Rust terminal (cargo required)
pnpm tui --frontend ts     # TypeScript fallback
pnpm gui                   # local web interface
node scripts/src/moment.mjs   # scripted approval simulation, no database needed
```

Links:
- Releases: `https://github.com/Dawe583/nomo/releases` (state plainly that `v1.0.1` has no prebuilt assets).
- Source: `https://github.com/Dawe583/nomo/archive/refs/heads/main.zip` or the `v1.0.1` tag archive, **not** the pinned `bf407da` snapshot.
- npm / GitHub Packages: do **not** show an `npm install` command; `@dawe583/nomo` and `@nomo/verifier` are unpublished.

## B.6 Data sources

Static content only, copied from README, `docs/BETA.md`, release notes. Optional build-time version from root `package.json` (`1.0.1`). No runtime API calls, no third-party scripts, no cookies.

## B.7 Acceptance criteria (b)

1. Every link returns 200 (or a GitHub page that exists) at review time; no link to `dawe583.github.io/void`, `void-pi-six.vercel.app` or `void-tui.vercel.app`.
2. `canonical`/`og:url` point at the landing page's real host once Cloud decides it.
3. Install commands match README/BETA verbatim and were run once on a clean checkout by Sentinel (when tests/runs are authorized).
4. No download button for desktop installers or package registries; releases link states assets status truthfully.
5. R0–R3 definitions match README exactly; planned features are labelled planned.
6. `node --test scripts/src/site-origin-links.test.mjs` passes.
7. Works without JavaScript; responsive at 320–1440 px; keyboard navigable; respects `prefers-reduced-motion`; self-hosted fonts only (as today).
8. CSP-compatible with the repo's header policy if served from the same project.
9. Page weight budget agreed between Pixel and Pulse; images have alt text.

## B.8 Owner split (b)

| Owner | Work |
|---|---|
| Pixel (Beacon copy/SEO) | Page structure, copy layout, styling on existing `site/` tokens, responsive/a11y |
| Beacon | Product copy and SEO (canonical and Open Graph metadata) |
| Relay (Probe tests) | Downloads, install commands and release links; build-time version injection only if needed; keep link-guard test aligned |
| Cloud | Choose and configure host (separate project/static host, free tier), set repo homepage, DNS if any |
| Studio | Hero visual, OG image, optional teaser cut from `marketing/teaser/` |
| Sentinel | Link check, install-command verification, claims review against README limits |
| Atlas | Copy review against invariants; update this spec after decisions |

## B.9 Open questions (b)

1. Host for the landing page (separate Vercel project, path on the app deployment, or GitHub Pages)?
2. Lead message: governance (README) or recovery (`site/` today)?
3. Keep `site/whitepaper/` and link it, or retire it?
4. Czech version of the landing page (a Czech handbook exists)?
5. Replace the repo homepage URL as part of this work?
