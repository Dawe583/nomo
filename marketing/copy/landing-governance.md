<!-- Copy source for the landing page. Every product claim keeps the limits stated in the source documents. -->

# NOMO landing copy: governance

## Hero

**Headline:** Decide which AI writes go through.

**Subheadline:** NOMO checks MCP tool calls before they reach your systems. Set a policy, pause writes for review, and verify the signed record offline.

- **Primary CTA:** [Try the local simulation](https://github.com/Dawe583/nomo#quick-start)
- **Secondary CTA:** [Open web demo](https://nomo-vercel-services.vercel.app/)
- **Note under the buttons:** NOMO is a beta you run from source. The local simulation is scripted and needs no database. The web demo uses isolated demo documents.

## Value props

**Section heading:** Review the write before it happens.

### Hold writes that need a person

NOMO classifies each routed call by reversibility under its declared conditions. Your policy allows it, holds it for approval, or denies it. An approval applies to the exact operation you reviewed. If the operation, policy or scope no longer matches, or the hold expires, NOMO refuses the call.

### Keep a record you can check offline

Before forwarding a high-risk write, NOMO records the decision in an append-only, signed ledger. Export the ledger and give a reviewer a trusted public key to verify it offline. The ledger is tamper-evident, not tamper-proof.

### Reverse supported changes

When a connector captured enough state, you can undo supported changes to PostgreSQL, S3 and managed documents. Recovery refuses to proceed if the data has changed since the capture. Not every action can be undone.

## How it works

**Section heading:** What happens when an agent tries to write.

1. **Route the call through NOMO.** Connect your agent to the NOMO proxy over MCP. The proxy checks the tool, its arguments and the facts about the target.
2. **Classify the call.** NOMO assigns a reversibility class from R0 (fully reversible) to R3 (irreversible). The class belongs to that call under its declared conditions, not to the tool in general. These are draft classifications, not vendor certifications.
3. **Allow, hold or deny.** Your policy decides. A held call waits until an operator approves or denies it. In the default fail-closed mode, unknown tools, invalid policy and ledger failures lead to denial.
4. **Record and verify.** For high-risk writes, NOMO saves the decision before dispatch and refuses to forward the write if that record cannot be saved. Reviewers can verify exported records later without running NOMO.

## Audience

**Section heading:** For the people responsible for what agents change.

### Developers and platform teams

You connect AI agents to MCP tools and want to decide which writes can run on their own and which need your approval. Start with the [default policy](../../policy/default.yaml) or one of the ready-made strict, balanced and dev policy packs.

### Security reviewers

You need to check what was decided after the fact. The open core lets you read the code that allows or refuses a write, and the standalone verifier checks an exported ledger independently of the NOMO runtime.

### App builders

You are building an application that acts through tools. The NOMO SDK gives you an in-process client with hold handles and typed errors.

## Comparison

**Section heading:** Different ways to handle an unwanted AI write.

These approaches solve different problems and can be used together. Here, NOMO means calls that an operator routes through it in the default fail-closed mode.

| | Prompt instructions | Full database restore | NOMO |
|---|---|---|---|
| How it works | Tells the model what it should or should not do. | Returns a database to an earlier point in time. | Applies your policy to each MCP tool call routed through the proxy. |
| When it acts | Before the model responds, by shaping what it is asked to do. | After the change, from a backup or earlier state. | Before the routed call is forwarded, with optional undo for supported captured changes. |
| Effect | Shapes the model's behavior but does not enforce a rule outside the model. | Also removes unrelated writes made after the restore point. | Allows, holds or denies the call, and records decisions in a signed ledger. Recovery changes only the specific effect it names. |
| Limit | The model may not follow the instruction. | Useful for recovering a whole database, but too broad for removing a single change. | Covers only routed tools. Undo requires a captured, supported change and refuses drifted data. |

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

**Heading:** See your policy make a decision.

**Body:** Run a scripted approval and denial locally, or explore isolated documents in the web demo without installing NOMO.

- **Primary CTA:** [Try the local simulation](https://github.com/Dawe583/nomo#quick-start)
- **Secondary CTA:** [Open web demo](https://nomo-vercel-services.vercel.app/)
- **Additional link:** [View NOMO on GitHub](https://github.com/Dawe583/nomo)

## SEO

Implementation notes: add the canonical URL and `og:url` once the landing page host is decided. Add `og:image` and `twitter:image` with alt text once the final share image exists. If a large share image is added, `twitter:card` can change to `summary_large_image`. The JSON-LD draft leaves out the URL until then and includes no ratings, reviews, offers or prices.

| Field | Value |
|---|---|
| `<title>` | NOMO: MCP Tool Governance for AI Agents |
| `description` | NOMO checks AI agent tool calls before they reach your systems. Hold writes for human approval, verify signed records, and undo supported changes. |
| `og:type` | website |
| `og:site_name` | NOMO |
| `og:locale` | en_US |
| `og:title` | NOMO: decide which AI writes go through |
| `og:description` | Set a policy for MCP tool calls, hold writes for review, and verify the signed record offline. Try the local beta from source or open the web demo. |
| `twitter:card` | summary |
| `twitter:title` | Decide which AI writes go through | NOMO |
| `twitter:description` | NOMO checks MCP tool calls before they reach your systems. Allow, hold or deny writes with your own policy, and verify signed decisions offline. |

### SoftwareApplication JSON-LD draft

```json
{
  "@context": "https://schema.org",
  "@type": "SoftwareApplication",
  "name": "NOMO",
  "description": "NOMO checks AI agent tool calls before they reach your systems. Hold writes for human approval, verify signed records, and undo supported changes.",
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
