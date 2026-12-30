<!-- Copy source for the landing page. Every product claim keeps the limits stated in the source documents. -->

# NOMO landing copy: recovery

## Hero

**Headline:** Undo one AI change. Keep unrelated work.

**Subheadline:** NOMO reverses captured, supported changes made by AI agents without rolling back unrelated work, and gives you a signed record of its decisions.

- **Primary CTA:** [Try the local simulation](https://github.com/Dawe583/nomo#quick-start)
- **Secondary CTA:** [Open web demo](https://nomo-vercel-services.vercel.app/)
- **Note under the buttons:** NOMO is a beta you run from source. The local simulation is scripted and needs no database. The web demo uses isolated demo documents.

## Value props

**Section heading:** Correct one change without rewinding everything.

### Reverse the change you choose

For a captured, supported change, NOMO reverses that specific effect and leaves unrelated writes in place. Restoring an entire database to an earlier time can also erase those later writes.

### Stop when the data has changed

Recovery refuses to proceed when the current data no longer matches what NOMO captured, or when the required evidence is missing or modified. NOMO also tells you when a call has no inverse.

### Check the result yourself

NOMO records decisions in a signed ledger that a reviewer can verify offline. After a managed PostgreSQL restore, you can check the receipt in your own database with SQL. The ledger is tamper-evident, not tamper-proof.

## How it works

**Section heading:** From an agent's write to a guarded undo.

1. **Route the call through NOMO.** Connect your agent to the NOMO proxy over MCP. NOMO classifies the call by how reversible it is under the declared conditions. These are draft classifications, not vendor certifications.
2. **Check the policy and capture the change.** Your policy allows the call, holds it for approval, or denies it. Calls that can only be mitigated or are irreversible are usually held or denied. Supported connectors capture the state needed for undo.
3. **Choose a captured change to undo.** For managed documents, preview the restored content and explicitly confirm. For PostgreSQL and S3, you can create a dry-run replay plan before applying it.
4. **Verify the outcome.** NOMO checks the captured state before recovery and refuses if the data has drifted. Verify the signed ledger offline, or use SQL to check a managed PostgreSQL restore receipt in your database.

## Audience

**Section heading:** For people who need a way back from an agent's mistake.

### Developers and platform teams

You give AI agents write access through MCP tools and want to correct a supported change without restoring a whole database. Check the documented recovery coverage for each connector before relying on undo.

### Security reviewers

You need to inspect the decisions behind an agent's actions. The signed ledger can be exported and verified offline with a trusted public key.

### People working with managed documents

You use NOMO to create and edit managed documents. NOMO captures those changes automatically, and you can preview a restoration before confirming it. This applies to documents in NOMO's managed storage, not to arbitrary files on your computer.

## Comparison

**Section heading:** Different ways to handle an unwanted AI write.

These approaches solve different problems and can be used together. Here, NOMO means calls that an operator routes through it in the default fail-closed mode.

| | Prompt instructions | Full database restore | NOMO |
|---|---|---|---|
| How it works | Tells the model what it should or should not do. | Returns a database to an earlier point in time. | Checks routed MCP calls against your policy and captures supported changes for undo. |
| Scope of recovery | Does not itself reverse a change that has already happened. | Recovers a whole database, including unrelated writes made later. | Reverses the specific captured change it names and leaves unrelated writes in place. |
| Effect | Shapes the model's behavior but does not enforce a rule outside the model. | Useful when the whole database needs to return to an earlier state. | Allows, holds or denies calls before forwarding them, and provides guarded recovery for supported changes. |
| Limit | The model may not follow the instruction. | A broad restore is more than is needed to correct one change. | Works only for routed tools. Undo requires a captured, supported change and refuses drifted data. |

## FAQ and limits

### How can I try NOMO today?

NOMO is a local beta available from source. With Git, Node.js 24 or newer and pnpm 10, you can [run the local simulation](https://github.com/Dawe583/nomo#quick-start): both responses are scripted, and no database connection is required. The terminal, CLI and local web interface also run from a source checkout. There is no desktop application. You can also [open the web demo](https://nomo-vercel-services.vercel.app/), which operates only on isolated demo documents and has no access to your computer or connected accounts. Local checks do not certify a production deployment.

### What is open source, and what is paid?

The NOMO core is licensed under Apache-2.0. This covers the registry, ledger, proxy, policy engine, CLI, connectors and standalone verifier. The control plane (`apps/control-plane`) and the hosted cloud (`cloud`) are closed and paid, and each has its own license. A feature never moves from open to paid.

### Is NOMO a sandbox?

No. NOMO governs only the tools an operator routes through it. It does not intercept arbitrary shell commands, other programs, or agents that were never pointed at it. An action you allow is still an action the model chose. The optional observe-only mode forwards calls, so use it only for trials and shadow runs.

### Can I undo every AI change?

No. Undo works only for captured, supported changes where a connector saved enough state to reverse the operation. Supported cases include managed documents, restricted managed PostgreSQL changes and captured S3 operations. Arbitrary remote MCP tools get policy checks and execution evidence, but no automatic undo without a capture integration. Some calls can only be mitigated or are irreversible. NOMO refuses recovery when the current data no longer matches the capture or when required evidence is missing or modified. NOMO does not rewind several systems as one transaction.

### What does the signed record prove?

The ledger is tamper-evident, not tamper-proof. With a trusted public key obtained independently, a reviewer can check offline that an entry was signed by a holder of the corresponding key and detect later changes made without that key. A signature does not prove a human identity. Without a key, the verifier checks sequence continuity, hash links and body digests only.

### Can I make or undo changes with the iOS companion?

No. The iOS companion is a limited, read-only surface and cannot write. The executor is always the Mac or the cloud.

### Does the current beta include fleet-wide identity and revocation?

No. Fleet-wide identity and revocation are planned and have not shipped. Local revocation applies to the Workbench process that performs it. Stopping later calls does not cancel a request already sent and does not reverse its effects.

## Closing CTA

**Heading:** Try undoing a change in the demo.

**Body:** Explore managed documents and undo in the web demo, or follow the quick start to run the local simulation from source.

- **Primary CTA:** [Try the local simulation](https://github.com/Dawe583/nomo#quick-start)
- **Secondary CTA:** [Open web demo](https://nomo-vercel-services.vercel.app/)
- **Additional link:** [View NOMO on GitHub](https://github.com/Dawe583/nomo)

## SEO

Implementation notes: add the canonical URL and `og:url` once the landing page host is decided. Add `og:image` and `twitter:image` with alt text once the final share image exists. If a large share image is added, `twitter:card` can change to `summary_large_image`. The JSON-LD draft leaves out the URL until then and includes no ratings, reviews, offers or prices.

| Field | Value |
|---|---|
| `<title>` | NOMO: Reverse Single Changes Made by AI Agents |
| `description` | NOMO reverses captured, supported changes made by AI agents while keeping unrelated work. Verify signed records and review risky writes before they run. |
| `og:type` | website |
| `og:site_name` | NOMO |
| `og:locale` | en_US |
| `og:title` | NOMO: undo one AI change and keep unrelated work |
| `og:description` | Reverse captured, supported agent changes without restoring a whole database. NOMO stops recovery if the data has changed. Try the local beta or web demo. |
| `twitter:card` | summary |
| `twitter:title` | Undo one AI change. Keep unrelated work. | NOMO |
| `twitter:description` | NOMO reverses supported agent changes and keeps unrelated work. Recovery refuses if the data has drifted, and some actions cannot be undone. |

### SoftwareApplication JSON-LD draft

```json
{
  "@context": "https://schema.org",
  "@type": "SoftwareApplication",
  "name": "NOMO",
  "description": "NOMO reverses captured, supported changes made by AI agents while keeping unrelated work. Verify signed records and review risky writes before they run.",
  "applicationCategory": "DeveloperApplication",
  "operatingSystem": "Linux, macOS, Windows",
  "inLanguage": "en",
  "sameAs": "https://github.com/Dawe583/nomo",
  "featureList": [
    "Policy checks for routed MCP tool calls",
    "Human approval for held writes",
    "Signed ledger with offline verification",
    "Undo for captured, supported changes"
  ]
}
```

## Sources for reviewers

Do not publish this section or the implementation notes on the landing page.

- [README](../../README.md): quick start, write path, reversibility classes, offline verification, beta status, planned features, security limits and licensing.
- [Context](../../docs/CONTEXT.md): product direction, approval checks, recovery contract and ledger limits.
- [Beta limits](../../docs/BETA.md): recovery coverage by surface and the public demo boundary.
- [Handbook](../../docs/HANDBOOK.md), sections 1, 2, 3 and 8: scope, undo, database receipts, iOS companion and the difference between prompt instructions and enforcement.
- [Recovery coverage](../../docs/RECOVERY-COVERAGE.md): adapter-specific recovery requirements.
