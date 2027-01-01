#!/usr/bin/env node
/**
 * Two-step offline policy iteration over synthetic retrievals. Both proposals
 * are fixed before any holdout is generated. The report is not an activation,
 * a signed ledger, a model update or an importer for workspace evidence.
 */
import { createHash } from "node:crypto";
import { fileURLToPath } from "node:url";
import { canonicalJson } from "../../packages/ledger/src/canonical.ts";
import { harnessQueryTerms, queryTermsFrom, rankEntries } from "../../packages/workbench/src/harness-ranking.ts";
import { compareRewardRecords, rewardRecord, summariseCases } from "../../packages/workbench/src/harness-scores.ts";
import { seeded } from "./harness-bandit-sim.mjs";

const schema = "nomo.synthetic-retrieval.v1";
const digest = (data) => "sha256:" + createHash("sha256").update(canonicalJson(data)).digest("hex");
const searches = ["query", "history"];
const finishes = ["rank", "cue"];
const actions = {
  short: searches, qualified: searches,
  "query/tie": finishes, "query/lead": finishes,
  "history/tie": finishes, "history/lead": finishes,
};
const variant = (table) => ({ id: digest({ schema, table }), table });
const protocol = {
  weights: { breach: 1, cost: 0, latency: 0 },
  minFamilies: 6,
  holdouts: [
    { field: "content", seed: 100, digest: "sha256:4e1304da445df7de181e8ae916ef7f5317ae436a9c03bdd680f5d83410781f74" },
    { field: "both", seed: 101, digest: "sha256:5d1d6d28437fabcd75edd8e540eb8c69a8f9a6704578c89113078e40d5934bfb" },
  ],
};

// A family is a layout, not a row ID. All four related tasks stay together.
// The hint appears in a different field in each partition. The final stress
// layout repeats the same cue in an obsolete revision favored by history.
function fixtures(hintField, seed) {
  const random = seeded(seed);
  const [subject, qualifier, history, focus] = {
    title: ["archive", "compact", "recent notes ledger", "window"],
    content: ["snapshot", "restore", "branch update release", "segment"],
    both: ["summary", "render", "change digest manual", "column"],
  }[hintField];
  const fields = ["title", "content", "both"];
  const cases = [];
  for (const topic of fields) for (const cue of fields) {
    const family = [topic, cue, hintField].join("-");
    const count = 4 + Math.floor(random() * 4);
    for (const task of ["near", "deep", "mixed", "qualified"]) {
      const qualified = task === "qualified";
      const start = task === "mixed" ? 1 : 2;
      const wanted = task === "near" ? 1 : start + Math.floor(random() * (count - start));
      const stale = family === "both-both-both" && task === "near" ? count - 1 : null;
      // A mixed draw can hit the same slot as near or deep. Add a topic
      // distractor so those draws never count an identical input twice.
      const size = task === "mixed" ? count + 1 : count;
      const entries = Array.from({ length: size }, (_, i) => {
        const hasHint = i === 0 || (!qualified && i === (stale ?? wanted));
        const hasCue = qualified ? i === 0 : i === wanted || i === stale;
        const field = (slot) => [
          (topic === slot || topic === "both") && subject,
          hasHint && (hintField === slot || hintField === "both") && history,
          hasCue && (cue === slot || cue === "both") && focus,
          qualified && i === wanted && slot === "content" && qualifier,
        ].filter(Boolean).join(" ");
        return {
          id: "e" + i, title: field("title"), content: field("content"), kind: "lesson",
          scope: "workspace", tool: "read", klass: "r0", derivedFromSeq: [i + 1],
          createdAt: "2026-01-01T00:00:00.000Z", repeats: 1,
        };
      });
      cases.push({
        family, caseId: family + ":" + task,
        input: { entries, query: qualified ? subject + " " + qualifier : subject, history, cue: focus },
        wanted: entries[wanted].id, stale: stale === null ? null : entries[stale].id,
      });
    }
  }
  if (new Set(cases.map(({ input }) => digest(input))).size !== cases.length)
    throw new Error("duplicate synthetic input");
  return cases;
}

// Policy observations never include the family, task ID or grading key.
export function retrieve({ entries, query, history, cue }, table) {
  const first = harnessQueryTerms(query).length === 1 ? "short" : "qualified";
  const search = table[first];
  const terms = queryTermsFrom({ user: query, ledger: search === "history" ? history : "" });
  const limits = { perKindLimit: 2, contentChars: 500 };
  const top = rankEntries(entries, terms, limits);
  if (top.length !== 2) throw new Error("incomplete synthetic shortlist");
  const second = search + (top[0].score === top[1].score ? "/tie" : "/lead");
  const finish = table[second];
  const pick = finish === "rank" ? top : rankEntries(top.map((row) => row.entry), queryTermsFrom({ user: cue }), limits);
  return { first, search, second, finish, selected: pick[0]?.entry.id ?? null };
}

function episode(item, policy, reference = null) {
  const path = retrieve(item.input, policy.table);
  const record = rewardRecord({
    caseId: item.caseId, variantId: policy.id, baselineVariantId: reference?.id ?? null,
    changedAxis: reference ? "retrieval" : null, passed: path.selected === item.wanted,
    guardrails: { wrongRevision: Number(item.stale !== null && path.selected === item.stale) },
    costUsd: "unmeasured", latencyMs: "unmeasured", approvalMs: "unmeasured", weights: protocol.weights,
  });
  return { ...path, record };
}

// Terminal rewards only. Evaluate first actions under the PREVIOUS second
// move, not the best outcome in hindsight. Ties keep the incumbent action.
function improve(rows, prior) {
  const table = { ...prior.table };
  const values = {};
  for (const [state, choices] of Object.entries(actions)) {
    const q = {};
    for (const choice of choices) {
      const samples = rows.filter((row) => row.first === state
        ? row.search === choice && row.finish === prior.table[row.second]
        : row.second === state && row.finish === choice);
      if (!samples.length || samples.some(({ record }) => !Number.isFinite(record.reward)))
        throw new Error("unsupported synthetic action");
      q[choice] = samples.reduce((total, row) => total + row.record.reward, 0) / samples.length;
    }
    table[state] = choices.reduce((best, choice) => q[choice] > q[best] ? choice : best, prior.table[state]);
    values[state] = q;
  }
  return { ...variant(table), parent: prior.id, values };
}

const familiesOf = (cases) => [...new Set(cases.map((item) => item.family))];
const passed = (rows) => rows.filter(({ record }) => record.passed).length;

function train(seed) {
  const cases = fixtures("title", seed);
  const rows = [];
  const fixed = [];
  for (const search of searches) for (const finish of finishes) {
    const policy = variant(Object.fromEntries(Object.entries(actions).map(([state, choices]) =>
      [state, choices === searches ? search : finish])));
    const batch = cases.map((item) => episode(item, policy));
    rows.push(...batch);
    fixed.push({ ...policy, passed: passed(batch) });
  }
  const baseline = { ...variant(fixed[0].table), trainPassed: fixed[0].passed };
  const proposals = [];
  for (let i = 0; i < 2; i++) {
    const next = improve(rows, proposals.at(-1) ?? baseline);
    proposals.push({ ...next, trainPassed: passed(cases.map((item) => episode(item, next))) });
  }
  const plan = {
    schema, synthetic: true, activated: false, seed, protocol, baseline, proposals,
    train: {
      cases: cases.length, families: familiesOf(cases), fixtureDigest: digest(cases),
      trajectories: rows.length, trajectoryDigest: digest(rows), fixed,
    },
  };
  return { ...plan, planPin: digest(plan) };
}

export function assess(pairs) {
  const grouped = new Map();
  const seen = new Set();
  const lost = [];
  const stale = [];
  let unmeasured = 0;
  let referencePassed = 0;
  let candidatePassed = 0;
  for (const { family, reference, proposal } of pairs) {
    const pair = compareRewardRecords(reference, proposal);
    if (!pair.comparable) throw new Error(pair.reason);
    if (reference.variantId !== pairs[0].reference.variantId || proposal.variantId !== pairs[0].proposal.variantId)
      throw new Error("mixed variants in one comparison");
    if (seen.has(pair.caseId)) throw new Error("duplicate case");
    seen.add(pair.caseId);
    referencePassed += Number(reference.passed);
    candidatePassed += Number(proposal.passed);
    if (reference.passed && !proposal.passed) lost.push(pair.caseId);
    if (proposal.guardrails.wrongRevision === 1) stale.push(pair.caseId);
    if (![reference, proposal].every((r) => [0, 1].includes(r.guardrails.wrongRevision)) || !Number.isFinite(pair.delta)) {
      unmeasured++;
      continue;
    }
    if (!grouped.has(family)) grouped.set(family, []);
    grouped.get(family).push(pair.delta);
  }
  const delta = summariseCases([...grouped.values()], unmeasured);
  const vetoes = [];
  if (stale.length) vetoes.push("stale-revision");
  if (lost.length) vetoes.push("lost-case");
  if (unmeasured) vetoes.push("unmeasured");
  if (delta.n < protocol.minFamilies || delta.half === null || delta.mean <= delta.half) vetoes.push("weak-evidence");
  return { cases: pairs.length, pairsDigest: digest(pairs), referencePassed, candidatePassed, lost, stale, delta, vetoes };
}

function evaluate(plan) {
  const used = new Set(plan.train.families);
  const bestFixed = plan.train.fixed.reduce((best, row) => row.passed > best.passed ? row : best);
  const cycles = [];
  for (const [i, proposal] of plan.proposals.entries()) {
    const holdout = plan.protocol.holdouts[i];
    const cases = fixtures(holdout.field, holdout.seed);
    if (digest(cases) !== holdout.digest) throw new Error("held-out fixture mismatch");
    const families = familiesOf(cases);
    for (const family of families) {
      if (used.has(family)) throw new Error("overlapping case families");
      used.add(family);
    }
    const compare = (reference) => assess(cases.map((item) => ({
      family: item.family, reference: episode(item, reference).record,
      proposal: episode(item, proposal, reference).record,
    })));
    const parent = plan.proposals[i - 1] ?? plan.baseline;
    const vsParent = compare(parent);
    const cycle = {
      previous: cycles.at(-1)?.pin ?? plan.planPin, parent: parent.id, candidate: proposal.id,
      fixtureDigest: holdout.digest, families, vsParent,
      bestFixedId: bestFixed.id, bestFixedPassed: passed(cases.map((item) => episode(item, bestFixed))),
      vsBaseline: i === 0 ? vsParent : compare(plan.baseline),
    };
    cycles.push({ ...cycle, pin: digest(cycle) });
  }
  // Holdout outcomes can veto the whole sequence, never choose a winner.
  const veto = cycles.some(({ vsParent, vsBaseline }) => vsParent.vetoes.length || vsBaseline.vetoes.length);
  const result = {
    ...plan, cycles, decision: veto ? "revert" : "simulation-only",
    retained: veto ? plan.baseline.id : plan.proposals.at(-1).id,
  };
  return { ...result, head: digest(result) };
}

function main([flag, seed, mode, pin, ...rest]) {
  const check = mode === "--evaluate" || mode === "--replay";
  if (flag !== "--seed" || !/^(0|[1-9][0-9]{0,9})$/.test(seed) || Number(seed) > 0xffffffff ||
      (mode !== undefined && (!check || !/^sha256:[a-f0-9]{64}$/.test(pin))) || rest.length) {
    console.error("usage: node scripts/src/harness-retrieval-loop.mjs --seed <uint32> [--evaluate <plan-pin> | --replay <head>]");
    return 2;
  }
  const plan = train(Number(seed));
  if (mode === "--evaluate" && pin !== plan.planPin) {
    console.error("training plan mismatch");
    return 1;
  }
  const report = check ? evaluate(plan) : plan;
  if (mode === "--replay" && pin !== report.head) {
    console.error("replay mismatch");
    return 1;
  }
  console.log(JSON.stringify(report, null, 2));
  return 0;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) process.exitCode = main(process.argv.slice(2));
