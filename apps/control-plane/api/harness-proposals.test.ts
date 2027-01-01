import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { generateKeyPairSync, randomBytes } from "node:crypto";
import type { JsonlEntry } from "../../../packages/ledger/src/store.ts";
import { verifyChain } from "../../../packages/ledger/src/verify.ts";
import { isolatedWorkbench } from "../../../packages/workbench/src/test-fixture.ts";
import { Workbench } from "../../../packages/workbench/src/index.ts";
import { listenControlPlane } from "./server.ts";
import type { RefinementProposal } from "../../../packages/workbench/src/refine-pass.ts";

/**
 * The harness proposals an operator has to decide, over HTTP.
 *
 * The terminal had this path and the web surface did not, so an operator who
 * works in the browser could not approve what the harness learned, which is
 * the one action the learning loop exists for. What these prove: the pending
 * proposals are listable with the digest a decision binds to, an approval
 * activates exactly that digest, a rejection removes the proposal without
 * activating it, and the refusals read as refusals: an unknown session is a
 * 404 and a digest nobody proposed is the workbench's own sentence.
 */

const fetcher = async (url: unknown) =>
  String(url).endsWith("/models")
    ? Response.json({ data: [{ id: "fixture" }] })
    : Response.json({ choices: [{ message: { role: "assistant", content: "Ready" } }] });

const proposal = (title: string): RefinementProposal => ({
  summary: "repeated lesson",
  rationale: "supported by signed records",
  expectedOutcome: "fewer repeated approvals",
  edits: [{
    action: "create",
    kind: "memory",
    title,
    content: "The operator repeatedly approved the same action.",
    derivedFromSeq: [1],
    reason: "the pattern repeats",
  }],
});

async function fixture(t: { after(fn: () => Promise<void>): void }) {
  const root = await mkdtemp(join(tmpdir(), "void-api-harness-proposals-"));
  const app = new Workbench({ NOMO_DATA_DIR: root }, fetcher as typeof fetch);
  await app.configure({ baseUrl: "https://fixture.test/v1", apiKey: "fixture" });
  const session = await app.start("Review the workspace", "fixture");
  await app.settled();
  // The seed record gives the proposal a ledger sequence to cite.
  await app.editDocument(session.id, {
    path: "source.md",
    content: "signed source record",
    expectedRevision: null,
  });
  const server = await listenControlPlane({
    env: { NOMO_DATA_DIR: root },
    workbench: app,
  });
  t.after(async () => {
    await server.close();
    await app.shutdown();
    await rm(root, { recursive: true, force: true });
  });
  const origin = `http://127.0.0.1:${server.port}`;
  return {
    app,
    session,
    origin,
    list: async () =>
      (await (
        await fetch(`${origin}/api/sessions/${session.id}/harness/proposals`)
      ).json()) as {
        proposals: { digest: string; summary: string; proposal: RefinementProposal }[];
      },
    decide: (
      digest: string,
      action: "approve" | "reject" | "rollback",
      body?: unknown,
    ) =>
      fetch(`${origin}/api/sessions/${session.id}/harness/proposals/${digest}/${action}`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body ?? {}),
      }),
  };
}

test("GET lists the pending proposals with the digest a decision binds to", async (t) => {
  const f = await fixture(t);
  const created = await f.app.refineHarness(f.session.id, proposal("approval pattern"));

  const listed = await f.list();

  assert.equal(listed.proposals.length, 1);
  assert.equal(listed.proposals[0]!.digest, created.proposalDigest);
  assert.equal(listed.proposals[0]!.summary, "repeated lesson");
  assert.equal(
    listed.proposals[0]!.proposal.edits[0]!.title,
    "approval pattern",
  );
});

test("POST approve activates the named digest and the proposal stops being pending", async (t) => {
  const f = await fixture(t);
  const created = await f.app.refineHarness(f.session.id, proposal("approval pattern"));

  const approved = await f.decide(created.proposalDigest!, "approve");

  assert.equal(approved.status, 200);
  const body = (await approved.json()) as { applied: unknown[] };
  assert.equal(body.applied.length, 1);
  const listed = await f.list();
  assert.deepEqual(listed.proposals, []);
  const entries = await f.app.harnessEntries(f.session.workspace);
  assert.equal(entries.length, 1);
  assert.equal(entries[0]!.content, "The operator repeatedly approved the same action.");
});

test("POST reject records the rejection and nothing is activated", async (t) => {
  const f = await fixture(t);
  const created = await f.app.refineHarness(f.session.id, proposal("approval pattern"));

  const rejected = await f.decide(created.proposalDigest!, "reject", {
    reason: "one call is not a pattern",
  });

  assert.equal(rejected.status, 200);
  const listed = await f.list();
  assert.deepEqual(listed.proposals, []);
  assert.deepEqual(await f.app.harnessEntries(f.session.workspace), []);
});

test("an unknown session reads 404 and an unknown digest reads as refused", async (t) => {
  const f = await fixture(t);
  const unknownSession = await fetch(
    `${f.origin}/api/sessions/00000000-0000-4000-8000-000000000000/harness/proposals`,
  );
  assert.equal(unknownSession.status, 404);
  const body = (await unknownSession.json()) as { message?: string };
  assert.equal(body.message, "Session not found.");

  const unknownDigest = await f.decide("a".repeat(64), "approve");
  assert.notEqual(unknownDigest.status, 200);
  const refused = (await unknownDigest.json()) as { message?: string };
  assert.match(refused.message ?? "", /No pending refinement matches that digest\./);
});

test("POST rollback undoes an activation and the lesson stops being read", async (t) => {
  const f = await fixture(t);
  const created = await f.app.refineHarness(f.session.id, proposal("approval pattern"));
  await f.decide(created.proposalDigest!, "approve");
  assert.equal((await f.app.harnessEntries(f.session.workspace)).length, 1);

  const rolled = await f.decide(created.proposalDigest!, "rollback");

  assert.equal(rolled.status, 200);
  const body = (await rolled.json()) as { applied: unknown[] };
  assert.equal(body.applied.length, 1);
  assert.deepEqual(await f.app.harnessEntries(f.session.workspace), []);
});

test("POST rollback of a digest nobody activated reads as refused", async (t) => {
  const f = await fixture(t);
  const rolled = await f.decide("b".repeat(64), "rollback");
  assert.notEqual(rolled.status, 200);
  const refused = (await rolled.json()) as { message?: string };
  assert.match(refused.message ?? "", /No activated refinement matches that digest\./);
});

test("a rejection reason is bounded before it is written into the ledger", async (t) => {
  const f = await fixture(t);
  const created = await f.app.refineHarness(f.session.id, proposal("approval pattern"));

  // The reason lands in the durable rejection record verbatim, so overlong or
  // control-carrying text is a shape refusal and the proposal stays pending.
  for (const reason of ["x".repeat(2001), "bad\x07reason"]) {
    const refused = await f.decide(created.proposalDigest!, "reject", { reason });
    assert.equal(refused.status, 400);
    assert.deepEqual(await refused.json(), { error: "invalid_rejection_reason" });
  }
  assert.equal((await f.list()).proposals.length, 1, "a refused rejection decided the proposal");

  // Prose whitespace inside the bound stays legal and rejects as before.
  const accepted = await f.decide(created.proposalDigest!, "reject", { reason: "one call\nis not a pattern" });
  assert.equal(accepted.status, 200);
});

test("demotion clears active lessons, not the signed operator history after restart", async (t) => {
  // Pin a disposable key before either server starts. Never trust a key from
  // the export we are testing, or read the operator's own workbench.
  const pair = generateKeyPairSync("ed25519");
  const publicKey = pair.publicKey.export({ type: "spki", format: "der" });
  const f = await isolatedWorkbench(t, fetcher, {
    NOMO_SIGNING_KEY: pair.privateKey.export({ type: "pkcs8", format: "der" }).toString("base64"),
    NOMO_VERIFY_KEY: publicKey.toString("base64"),
  });
  const session = await f.app.start("Review a synthetic calendar", "fixture");
  await f.app.settled();
  await f.app.editDocument(session.id, {
    path: "calendar.md", content: "Synthetic calendar", expectedRevision: null,
  });
  const created = await f.app.refineHarness(session.id, proposal("Calendar labels"));
  const digest = created.proposalDigest!;
  assert.match(digest, /^[a-f0-9]{64}$/);

  const token = randomBytes(32).toString("hex");
  const open = () => listenControlPlane({
    env: { NOMO_DATA_DIR: f.root, NOMO_CONTROL_TOKEN: token, NOMO_VERIFY_KEY: publicKey.toString("base64") },
    workbench: f.app,
  });
  let server = await open();
  const request = async (path: string, method = "GET") => {
    const response = await fetch("http://127.0.0.1:" + server.port + path, {
      method, headers: { authorization: "Bearer " + token },
    });
    assert.equal(response.status, 200, method + " " + path);
    return response.json();
  };
  const harness = "/api/sessions/" + session.id + "/harness";
  const global = "/api/harness/global";
  const workspace = "nomo-operator-harness";
  const history = "/api/ledger/export?workspace=" + workspace;
  let active: { entries: { scope: string; title: string; content: string }[] };
  let activationSeq: number;
  try {
    await request(harness + "/proposals/" + digest + "/approve", "POST");
    activationSeq = (await f.app.ledger(session.workspace))!.entries.at(-1)!.seq;
    await request(harness + "/promotions/" + digest + "/promote", "POST");
    active = await request(global) as typeof active;
    assert.equal(active.entries.length, 1);
    assert.equal(active.entries[0]!.scope, "operator");
    assert.equal(active.entries[0]!.title, "Calendar labels");
    assert.equal(active.entries[0]!.content, "The operator repeatedly approved the same action.");

    await request(harness + "/proposals/" + digest + "/rollback", "POST");
    assert.deepEqual(await request(harness + "/entries"), { entries: [] });
    assert.deepEqual(await request(global), active, "rollback only affects the source workspace");
    await request(harness + "/promotions/" + digest + "/demote", "POST");
    assert.deepEqual(await request(global), { entries: [] });
  } finally {
    await server.close();
  }

  // Closing the server also closes its Workbench. Reopen the same temporary
  // store rather than asking the original process for its in-memory view.
  f.restart({ keepOpen: true });
  server = await open();
  try {
    assert.deepEqual(await request(global), { entries: [] });
    assert.deepEqual(await request(harness + "/entries"), { entries: [] });
    const anonymous = await fetch("http://127.0.0.1:" + server.port + history);
    assert.equal(anonymous.status, 403);
    await anonymous.body?.cancel();

    const bundle = await request(history) as { entries: JsonlEntry[]; head: string };
    const proof = await verifyChain(bundle.entries, { publicKey });
    assert.ok(proof.ok, proof.reason);
    assert.equal(proof.head, bundle.head);
    assert.equal(proof.checked, 2);
    const records = bundle.entries.map((entry) => {
      assert.equal(entry.workspace, workspace);
      const body = entry.body as Record<string, unknown>;
      assert.equal(body.workspace, workspace);
      assert.equal(body.tool, "harness.promotion");
      return { decision: body.decision, promotion: body.harnessPromotion };
    });
    assert.deepEqual(records, [
      {
        decision: "promotion:activated",
        promotion: {
          digest, sourceDigest: digest, sourceWorkspace: session.workspace,
          activationSeq, entries: active.entries,
        },
      },
      { decision: "promotion:demoted", promotion: { digest } },
    ]);
  } finally {
    await server.close();
  }
});
